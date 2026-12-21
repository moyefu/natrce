use bytes::{Buf, BufMut, Bytes, BytesMut};
use thiserror::Error;

pub const PROTOCOL_VERSION: u8 = 1;
/// [version: 1B][msg_type: 1B][flags: 2B][sender_id: 8B][nonce: 8B] = 20 bytes
pub const FRAME_HEADER_LEN: usize = 20;
pub const MAX_FRAME_PAYLOAD: usize = 65535;

#[derive(Debug, Error)]
pub enum FrameError {
    #[error("buffer too short: expected at least {expected} bytes, got {actual}")]
    TooShort { expected: usize, actual: usize },
    #[error("unsupported protocol version: {0}")]
    UnsupportedVersion(u8),
    #[error("unknown message type: {0}")]
    UnknownMessageType(u8),
    #[error("payload exceeds maximum size: {0}")]
    PayloadTooLarge(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MessageType {
    /// 加密的 IP/TUN 数据包
    Data = 1,
    /// 打洞探测包 (SYN)
    PunchPing = 2,
    /// 打洞响应包 (ACK)
    PunchPong = 3,
    /// 心跳保活
    Keepalive = 4,
    /// 通过自建服务端中转的 E2EE 数据包
    Relay = 5,
    /// STUN 探测请求
    StunRequest = 6,
    /// STUN 探测响应
    StunResponse = 7,
    /// 会话密钥轮换通知
    Rekey = 8,
    /// P2P TCP 端口映射：打开流（payload: JSON { stream_id, target }）
    TcpOpen = 9,
    /// P2P TCP 端口映射：打开确认（payload: JSON { stream_id, ok, error }）
    TcpOpenAck = 10,
    /// P2P TCP 端口映射：数据帧（payload: [stream_id: 4B BE][data...]）
    TcpData = 11,
    /// P2P TCP 端口映射：关闭流（payload: [stream_id: 4B BE]）
    TcpClose = 12,
}

impl TryFrom<u8> for MessageType {
    type Error = FrameError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(MessageType::Data),
            2 => Ok(MessageType::PunchPing),
            3 => Ok(MessageType::PunchPong),
            4 => Ok(MessageType::Keepalive),
            5 => Ok(MessageType::Relay),
            6 => Ok(MessageType::StunRequest),
            7 => Ok(MessageType::StunResponse),
            8 => Ok(MessageType::Rekey),
            9 => Ok(MessageType::TcpOpen),
            10 => Ok(MessageType::TcpOpenAck),
            11 => Ok(MessageType::TcpData),
            12 => Ok(MessageType::TcpClose),
            other => Err(FrameError::UnknownMessageType(other)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub version: u8,
    pub msg_type: MessageType,
    pub flags: u16,
    pub sender_id: u64,
    pub nonce: u64,
}

impl FrameHeader {
    pub fn new(msg_type: MessageType, sender_id: u64, nonce: u64) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            msg_type,
            flags: 0,
            sender_id,
            nonce,
        }
    }

    pub fn encode(&self, out: &mut BytesMut) {
        out.put_u8(self.version);
        out.put_u8(self.msg_type as u8);
        out.put_u16(self.flags);
        out.put_u64(self.sender_id);
        out.put_u64(self.nonce);
    }

    pub fn decode(mut buf: &[u8]) -> Result<Self, FrameError> {
        if buf.len() < FRAME_HEADER_LEN {
            return Err(FrameError::TooShort {
                expected: FRAME_HEADER_LEN,
                actual: buf.len(),
            });
        }
        let version = buf.get_u8();
        if version != PROTOCOL_VERSION {
            return Err(FrameError::UnsupportedVersion(version));
        }
        let msg_type = MessageType::try_from(buf.get_u8())?;
        let flags = buf.get_u16();
        let sender_id = buf.get_u64();
        let nonce = buf.get_u64();
        Ok(Self {
            version,
            msg_type,
            flags,
            sender_id,
            nonce,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PacketFrame {
    pub header: FrameHeader,
    pub payload: Bytes,
}

impl PacketFrame {
    pub fn new(header: FrameHeader, payload: Bytes) -> Self {
        Self { header, payload }
    }

    pub fn encode(&self) -> Result<Bytes, FrameError> {
        if self.payload.len() > MAX_FRAME_PAYLOAD {
            return Err(FrameError::PayloadTooLarge(self.payload.len()));
        }
        let mut buf = BytesMut::with_capacity(FRAME_HEADER_LEN + self.payload.len());
        self.header.encode(&mut buf);
        buf.extend_from_slice(&self.payload);
        Ok(buf.freeze())
    }

    pub fn decode(buf: &[u8]) -> Result<Self, FrameError> {
        let header = FrameHeader::decode(buf)?;
        let payload = Bytes::copy_from_slice(&buf[FRAME_HEADER_LEN..]);
        Ok(Self { header, payload })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_packet_frame() {
        let header = FrameHeader::new(MessageType::Data, 0x1122_3344_5566_7788, 42);
        let frame = PacketFrame::new(header, Bytes::from_static(b"hello molian"));
        let encoded = frame.encode().expect("encode failed");
        assert_eq!(encoded.len(), FRAME_HEADER_LEN + 12);

        let decoded = PacketFrame::decode(&encoded).expect("decode failed");
        assert_eq!(decoded, frame);
    }
}
