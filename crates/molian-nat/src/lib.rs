use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use bytes::Bytes;
use molian_proto::{FrameHeader, MessageType, NatType, PacketFrame};
use thiserror::Error;
use tokio::net::UdpSocket;
use tokio::time::timeout;

#[derive(Debug, Error)]
pub enum NatError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("stun probe timeout")]
    Timeout,
    #[error("invalid stun response")]
    InvalidResponse,
}

#[derive(Debug, Clone)]
pub struct StunProbeResult {
    pub public_addr: SocketAddr,
    pub nat_type: NatType,
}

/// 向墨连服务端 UDP STUN 端口发送探测包，获取本机公网映射地址
pub async fn probe_public_addr(
    socket: &UdpSocket,
    stun_server: SocketAddr,
) -> Result<SocketAddr, NatError> {
    let nonce: u64 = rand::random();
    let req = PacketFrame::new(
        FrameHeader::new(MessageType::StunRequest, 0, nonce),
        Bytes::new(),
    );
    let encoded = req.encode().map_err(|_| NatError::InvalidResponse)?;
    socket.send_to(&encoded, stun_server).await?;

    let mut buf = [0u8; 512];
    let (len, _) = timeout(Duration::from_secs(3), socket.recv_from(&mut buf))
        .await
        .map_err(|_| NatError::Timeout)??;
    let resp = PacketFrame::decode(&buf[..len]).map_err(|_| NatError::InvalidResponse)?;
    if resp.header.msg_type != MessageType::StunResponse || resp.header.nonce != nonce {
        return Err(NatError::InvalidResponse);
    }
    let addr_str = std::str::from_utf8(&resp.payload).map_err(|_| NatError::InvalidResponse)?;
    addr_str
        .trim()
        .parse::<SocketAddr>()
        .map_err(|_| NatError::InvalidResponse)
}

/// 探测 NAT 类型（基于双 STUN 端口或多次映射对比；单服务器默认区分 Open / Cone / Symmetric）
pub async fn detect_nat_type(
    socket: &UdpSocket,
    primary_stun: SocketAddr,
    secondary_stun: Option<SocketAddr>,
) -> Result<StunProbeResult, NatError> {
    let addr1 = probe_public_addr(socket, primary_stun).await?;
    let local_addr = socket.local_addr()?;

    if addr1.ip() == local_addr.ip() && !is_private_ip(addr1.ip()) {
        return Ok(StunProbeResult {
            public_addr: addr1,
            nat_type: NatType::Open,
        });
    }

    let nat_type = if let Some(sec) = secondary_stun {
        match probe_public_addr(socket, sec).await {
            Ok(addr2) if addr2.port() != addr1.port() => NatType::Symmetric,
            Ok(_) => NatType::PortRestrictedCone,
            Err(_) => NatType::RestrictedCone,
        }
    } else {
        NatType::PortRestrictedCone
    };

    Ok(StunProbeResult {
        public_addr: addr1,
        nat_type,
    })
}

/// 对目标候选端点列表并发发送 UDP PunchPing 打洞包
pub async fn send_udp_punch_burst(
    socket: &UdpSocket,
    candidates: &[SocketAddr],
    short_id: u64,
    nonce: u64,
    rounds: usize,
) -> Result<(), NatError> {
    let frame = PacketFrame::new(
        FrameHeader::new(MessageType::PunchPing, short_id, nonce),
        Bytes::new(),
    );
    let encoded = frame.encode().map_err(|_| NatError::InvalidResponse)?;

    for _ in 0..rounds {
        for addr in candidates {
            let _ = socket.send_to(&encoded, *addr).await;
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    Ok(())
}

/// 预测对称型 NAT 连续分配的端口候选（Phase 2 可叠加步长估计与受控生日喷射）
pub fn predict_symmetric_ports(observed: SocketAddr, span: u16) -> Vec<SocketAddr> {
    let mut out = Vec::with_capacity(span as usize);
    let base = observed.port();
    for offset in 1..=span {
        if let Some(p) = base.checked_add(offset) {
            if p >= 1024 {
                out.push(SocketAddr::new(observed.ip(), p));
            }
        }
    }
    out
}

pub fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
    }
}
