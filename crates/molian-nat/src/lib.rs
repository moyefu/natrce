use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use bytes::Bytes;
use molian_proto::{FrameHeader, MessageType, NatType, PacketFrame};
use rand::Rng;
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

/// 探测 NAT 类型（基于双 STUN 端口对比；单服务器默认区分 Open / Cone / Symmetric）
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

/// 根据多次采样端口估算对称型 NAT 的端口分配步长（默认回退 1）
pub fn estimate_port_step(samples: &[u16]) -> i32 {
    if samples.len() < 2 {
        return 1;
    }
    let mut diffs = Vec::new();
    for pair in samples.windows(2) {
        let diff = pair[1] as i32 - pair[0] as i32;
        if diff != 0 && diff.abs() <= 64 {
            diffs.push(diff);
        }
    }
    if diffs.is_empty() {
        return 1;
    }
    let sum: i32 = diffs.iter().sum();
    let avg = (sum as f32 / diffs.len() as f32).round() as i32;
    if avg == 0 { 1 } else { avg }
}

/// 按步长预测对称型 NAT 连续分配的端口候选
pub fn predict_symmetric_ports_with_step(
    observed: SocketAddr,
    step: i32,
    span: u16,
) -> Vec<SocketAddr> {
    let effective_step = if step == 0 { 1 } else { step };
    let mut out = Vec::with_capacity(span as usize);
    let base = observed.port() as i32;
    for i in 1..=span as i32 {
        let p = base + effective_step * i;
        if (1024..=65535).contains(&p) {
            out.push(SocketAddr::new(observed.ip(), p as u16));
        }
    }
    out
}

/// 生成受控数量的随机生日攻击候选端口（避免触发家用路由器连接数上限）
pub fn build_birthday_candidates(target_ip: IpAddr, count: usize) -> Vec<SocketAddr> {
    let mut rng = rand::thread_rng();
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let port = rng.gen_range(1024..=65535);
        out.push(SocketAddr::new(target_ip, port));
    }
    out
}

pub fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symmetric_step_estimation_and_prediction() {
        assert_eq!(estimate_port_step(&[40000, 40002, 40004]), 2);
        assert_eq!(estimate_port_step(&[50000]), 1);
        let obs: SocketAddr = "203.0.113.10:40004".parse().unwrap();
        let preds = predict_symmetric_ports_with_step(obs, 2, 3);
        assert_eq!(preds.len(), 3);
        assert_eq!(preds[0].port(), 40006);
        assert_eq!(preds[2].port(), 40010);
    }

    #[test]
    fn birthday_candidates_respect_bounds() {
        let ip: IpAddr = "203.0.113.10".parse().unwrap();
        let cands = build_birthday_candidates(ip, 32);
        assert_eq!(cands.len(), 32);
        assert!(cands.iter().all(|c| c.port() >= 1024));
    }
}
