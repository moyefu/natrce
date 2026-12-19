use anyhow::Result;
use bytes::Bytes;
use molian_proto::{FrameHeader, MessageType, PacketFrame};
use std::net::SocketAddr;
use tokio::net::UdpSocket;
use tracing::{info, warn};

/// 轻量级 UDP STUN / 打洞探测反射服务
/// 客户端发送 StunRequest 帧，服务端立即返回观测到的客户端公网 SocketAddr (UTF-8)。
pub async fn run_stun_server(bind_addr: SocketAddr) -> Result<()> {
    let socket = UdpSocket::bind(bind_addr).await?;
    info!("STUN/Punch UDP server listening on {}", bind_addr);

    let mut buf = vec![0u8; 2048];
    loop {
        let (len, peer_addr) = match socket.recv_from(&mut buf).await {
            Ok(v) => v,
            Err(e) => {
                warn!("STUN recv error: {}", e);
                continue;
            }
        };

        let Ok(frame) = PacketFrame::decode(&buf[..len]) else {
            continue;
        };

        if frame.header.msg_type == MessageType::StunRequest {
            let resp_header = FrameHeader::new(MessageType::StunResponse, 0, frame.header.nonce);
            let resp_payload = Bytes::from(peer_addr.to_string().into_bytes());
            let resp_frame = PacketFrame::new(resp_header, resp_payload);
            if let Ok(encoded) = resp_frame.encode() {
                let _ = socket.send_to(&encoded, peer_addr).await;
            }
        }
    }
}
