use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use molian_crypto::{IdentityKeypair, ReplayWindow, SessionCipher};
use molian_nat::{detect_nat_type, send_udp_punch_burst};
use molian_proto::{
    ClientSignal, FrameHeader, MessageType, NatType, PacketFrame, PeerEndpointInfo, ServerSignal,
    TransportKind, TunnelPreference,
};
use tokio::net::{lookup_host, UdpSocket};
use tokio::sync::{mpsc, RwLock};
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::{debug, warn};

use crate::{PeerView, RuntimeState};

struct PeerDataSession {
    device_id: String,
    short_id: u64,
    virtual_ip: Ipv4Addr,
    subnet_routes: Vec<(Ipv4Addr, u8)>,
    cipher: Arc<SessionCipher>,
    replay: ReplayWindow,
    candidates: Vec<SocketAddr>,
    direct_addr: Option<SocketAddr>,
}

fn parse_cidr_v4(cidr: &str) -> Option<(Ipv4Addr, u8)> {
    let mut parts = cidr.trim().split('/');
    let ip: Ipv4Addr = parts.next()?.parse().ok()?;
    let prefix: u8 = parts.next().unwrap_or("32").parse().ok()?;
    if prefix > 32 {
        return None;
    }
    Some((ip, prefix))
}

fn ip_in_cidr(ip: Ipv4Addr, net: Ipv4Addr, prefix: u8) -> bool {
    if prefix == 0 {
        return true;
    }
    let mask = !0u32 << (32 - prefix);
    (u32::from(ip) & mask) == (u32::from(net) & mask)
}

fn build_session(
    local_kp: &IdentityKeypair,
    local_short_id: u64,
    peer: &PeerEndpointInfo,
) -> Option<PeerDataSession> {
    let peer_pub = IdentityKeypair::decode_public_b64(&peer.public_key).ok()?;
    let vip: Ipv4Addr = peer.virtual_ip.trim().parse().ok()?;
    // 确定性方向角色，保证两端派生出互补的 TX/RX 会话密钥
    let is_initiator = local_short_id < peer.short_id;
    let cipher = Arc::new(SessionCipher::from_keypairs(local_kp, &peer_pub, is_initiator));
    let mut candidates: Vec<SocketAddr> = Vec::new();
    for s in peer
        .ipv6_addrs
        .iter()
        .chain(peer.lan_addrs.iter())
        .chain(peer.public_addrs.iter())
    {
        if let Ok(sa) = s.parse::<SocketAddr>() {
            if !candidates.contains(&sa) {
                candidates.push(sa);
            }
        }
    }
    let subnet_routes = peer
        .subnet_routes
        .iter()
        .filter_map(|c| parse_cidr_v4(c))
        .collect();
    Some(PeerDataSession {
        device_id: peer.device_id.clone(),
        short_id: peer.short_id,
        virtual_ip: vip,
        subnet_routes,
        cipher,
        replay: ReplayWindow::default(),
        candidates,
        direct_addr: None,
    })
}

pub fn build_ws_url(server_url: &str) -> String {
    let base = server_url.trim().trim_end_matches('/');
    let ws_base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{}", rest)
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{}", rest)
    } else if base.starts_with("ws://") || base.starts_with("wss://") {
        base.to_string()
    } else {
        format!("wss://{}", base)
    };
    format!("{}/ws/signaling", ws_base)
}

pub fn resolve_stun_target(stun_override: &str, server_url: &str) -> Option<String> {
    let s = stun_override.trim();
    if !s.is_empty() {
        return if s.contains(':') {
            Some(s.to_string())
        } else {
            Some(format!("{}:3478", s))
        };
    }
    let stripped = server_url
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("wss://")
        .trim_start_matches("ws://");
    let host_port = stripped.split('/').next()?;
    let host = host_port.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(format!("{}:3478", host))
    }
}

pub async fn run_signaling_loop(rt: Arc<RwLock<RuntimeState>>) {
    let mut backoff_secs = 2u64;

    loop {
        let (server_url, stun_addr_cfg, token, device_id, network_id, public_key, preference, local_kp) = {
            let guard = rt.read().await;
            if !guard.connected {
                break;
            }
            (
                guard.config.server_url.clone(),
                guard.config.stun_addr.clone(),
                guard.config.token.clone(),
                guard.config.device_id.clone(),
                guard.config.network_id.clone(),
                guard.public_key.clone(),
                guard.config.preference,
                Arc::new(guard.persisted.keypair()),
            )
        };

        // 1. 绑定同一个 UDP Socket 用于 STUN 探测、打洞与 P2P 加密数据收发
        let udp_sock = match UdpSocket::bind("0.0.0.0:0").await {
            Ok(s) => Arc::new(s),
            Err(e) => {
                rt.write().await.log(format!("绑定本地 UDP 端口失败: {}", e));
                tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                continue;
            }
        };

        let mut nat_type = NatType::Unknown;
        let mut public_addrs = Vec::new();
        if let Some(stun_target) = resolve_stun_target(&stun_addr_cfg, &server_url) {
            if let Ok(mut addrs) = lookup_host(&stun_target).await {
                if let Some(stun_sa) = addrs.next() {
                    match detect_nat_type(&udp_sock, stun_sa, None).await {
                        Ok(res) => {
                            nat_type = res.nat_type;
                            public_addrs.push(res.public_addr.to_string());
                            let mut guard = rt.write().await;
                            guard.nat_type = nat_type;
                            guard.log(format!(
                                "STUN 探测成功 ({}) -> 公网端点 {} ({:?})",
                                stun_target, res.public_addr, nat_type
                            ));
                        }
                        Err(e) => {
                            rt.write().await.log(format!(
                                "STUN 探测失败 ({}): {}，将继续连接信令",
                                stun_target, e
                            ));
                        }
                    }
                }
            }
        }

        let ws_url = build_ws_url(&server_url);
        rt.write().await.log(format!("正在连接信令通道: {}", ws_url));

        let ws_stream = match connect_async(&ws_url).await {
            Ok((stream, _)) => stream,
            Err(e) => {
                rt.write()
                    .await
                    .log(format!("信令连接失败: {}，{}s 后重试", e, backoff_secs));
                rt.write().await.status_text = format!("信令重连中 ({}s)...", backoff_secs);
                tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                backoff_secs = (backoff_secs * 2).min(30);
                continue;
            }
        };

        backoff_secs = 2;
        let (mut ws_write, mut ws_read) = ws_stream.split();

        // WS 异步发送通道（供 TUN 线程中转与打洞协调复用）
        let (ws_tx, mut ws_rx) = mpsc::unbounded_channel::<String>();
        let ws_writer_task = tokio::spawn(async move {
            while let Some(txt) = ws_rx.recv().await {
                if ws_write.send(Message::Text(txt.into())).await.is_err() {
                    break;
                }
            }
        });

        // UDP 异步发送通道
        let (udp_tx, mut udp_rx) = mpsc::unbounded_channel::<(Bytes, SocketAddr)>();
        let udp_send_sock = Arc::clone(&udp_sock);
        let udp_writer_task = tokio::spawn(async move {
            while let Some((pkt, addr)) = udp_rx.recv().await {
                let _ = udp_send_sock.send_to(&pkt, addr).await;
            }
        });

        // 共享的对端加密会话表
        let sessions: Arc<RwLock<HashMap<String, PeerDataSession>>> =
            Arc::new(RwLock::new(HashMap::new()));
        let local_short_id = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let relay_enabled_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let tun_tx_started = Arc::new(std::sync::atomic::AtomicBool::new(false));

        // 启动 UDP 收包循环：处理 PunchPing / PunchPong / 加密 Data 包
        let udp_recv_sock = Arc::clone(&udp_sock);
        let udp_sessions = Arc::clone(&sessions);
        let udp_rt = Arc::clone(&rt);
        let udp_reply_tx = udp_tx.clone();
        let udp_local_sid = Arc::clone(&local_short_id);
        let udp_reader_task = tokio::spawn(async move {
            let mut buf = vec![0u8; 4096];
            loop {
                let (len, src) = match udp_recv_sock.recv_from(&mut buf).await {
                    Ok(v) => v,
                    Err(_) => break,
                };
                let Ok(frame) = PacketFrame::decode(&buf[..len]) else {
                    continue;
                };
                let sender_sid = frame.header.sender_id;
                if sender_sid == 0 {
                    continue;
                }
                match frame.header.msg_type {
                    MessageType::PunchPing => {
                        let mut found_dev: Option<String> = None;
                        {
                            let mut map = udp_sessions.write().await;
                            for s in map.values_mut() {
                                if s.short_id == sender_sid {
                                    s.direct_addr = Some(src);
                                    found_dev = Some(s.device_id.clone());
                                    break;
                                }
                            }
                        }
                        if let Some(dev_id) = found_dev {
                            let my_sid = udp_local_sid.load(std::sync::atomic::Ordering::Relaxed);
                            let pong = PacketFrame::new(
                                FrameHeader::new(MessageType::PunchPong, my_sid, frame.header.nonce),
                                Bytes::new(),
                            );
                            if let Ok(enc) = pong.encode() {
                                let _ = udp_reply_tx.send((enc, src));
                            }
                            let mut guard = udp_rt.write().await;
                            if let Some(p) = guard.peers.iter_mut().find(|p| p.device_id == dev_id) {
                                if p.transport != TransportKind::UdpDirect {
                                    p.transport = TransportKind::UdpDirect;
                                    let name = p.name.clone();
                                    guard.log(format!("P2P UDP 直连建立: {} ({})", name, src));
                                }
                            }
                        }
                    }
                    MessageType::PunchPong => {
                        let mut found_dev: Option<String> = None;
                        {
                            let mut map = udp_sessions.write().await;
                            for s in map.values_mut() {
                                if s.short_id == sender_sid {
                                    s.direct_addr = Some(src);
                                    found_dev = Some(s.device_id.clone());
                                    break;
                                }
                            }
                        }
                        if let Some(dev_id) = found_dev {
                            let mut guard = udp_rt.write().await;
                            if let Some(p) = guard.peers.iter_mut().find(|p| p.device_id == dev_id) {
                                if p.transport != TransportKind::UdpDirect {
                                    p.transport = TransportKind::UdpDirect;
                                    let name = p.name.clone();
                                    guard.log(format!("P2P UDP 直连成功: {} ({})", name, src));
                                }
                            }
                        }
                    }
                    MessageType::Data => {
                        let decrypted = {
                            let mut map = udp_sessions.write().await;
                            let mut result = None;
                            for s in map.values_mut() {
                                if s.short_id == sender_sid {
                                    s.direct_addr = Some(src);
                                    match s.cipher.decrypt(
                                        frame.header.nonce,
                                        &frame.payload,
                                        &mut s.replay,
                                    ) {
                                        Ok(pt) => result = Some(pt),
                                        Err(e) => debug!("UDP decrypt failed: {}", e),
                                    }
                                    break;
                                }
                            }
                            result
                        };
                        if let Some(pkt) = decrypted {
                            if let Some(dev) = udp_rt
                                .read()
                                .await
                                .nic
                                .as_ref()
                                .and_then(|n| n.device_handle())
                            {
                                let _ = dev.send(&pkt);
                            }
                        }
                    }
                    _ => {}
                }
            }
        });

        let hello = ClientSignal::Hello {
            token,
            device_id,
            network_id,
            public_key,
            nat_type,
            public_addrs: public_addrs.clone(),
            lan_addrs: Vec::new(),
            ipv6_addrs: Vec::new(),
            preference,
        };
        if let Ok(text) = serde_json::to_string(&hello) {
            let _ = ws_tx.send(text);
        }

        let mut hb_interval = tokio::time::interval(Duration::from_secs(25));
        hb_interval.tick().await;

        let mut punch_interval = tokio::time::interval(Duration::from_secs(8));
        punch_interval.tick().await;

        loop {
            if !rt.read().await.connected {
                break;
            }

            // 按需启动 TUN 读线程（当虚拟网卡已激活且尚未启动读线程时）
            if !tun_tx_started.load(std::sync::atomic::Ordering::Relaxed) {
                let maybe_dev = rt
                    .read()
                    .await
                    .nic
                    .as_ref()
                    .and_then(|n| n.device_handle());
                if let Some(dev) = maybe_dev {
                    tun_tx_started.store(true, std::sync::atomic::Ordering::Relaxed);
                    let rt_tun = Arc::clone(&rt);
                    let sessions_tun = Arc::clone(&sessions);
                    let udp_tx_tun = udp_tx.clone();
                    let ws_tx_tun = ws_tx.clone();
                    let sid_tun = Arc::clone(&local_short_id);
                    let relay_flag = Arc::clone(&relay_enabled_flag);
                    let handle = tokio::runtime::Handle::current();

                    std::thread::spawn(move || {
                        let mut buf = vec![0u8; 4096];
                        loop {
                            let n = match dev.recv(&mut buf) {
                                Ok(v) if v >= 20 => v,
                                Ok(_) => continue,
                                Err(_) => break,
                            };
                            // 仅处理 IPv4
                            if (buf[0] >> 4) != 4 {
                                continue;
                            }
                            let dst = Ipv4Addr::new(buf[16], buf[17], buf[18], buf[19]);
                            let pkt = &buf[..n];

                            let connected = handle.block_on(async { rt_tun.read().await.connected });
                            if !connected {
                                break;
                            }

                            let target = handle.block_on(async {
                                let map = sessions_tun.read().await;
                                // 优先精确匹配虚拟 IP，其次匹配子网路由 CIDR
                                let found = map
                                    .values()
                                    .find(|s| s.virtual_ip == dst)
                                    .or_else(|| {
                                        map.values().find(|s| {
                                            s.subnet_routes
                                                .iter()
                                                .any(|(net, pfx)| ip_in_cidr(dst, *net, *pfx))
                                        })
                                    });
                                found.map(|s| {
                                    (
                                        s.device_id.clone(),
                                        Arc::clone(&s.cipher),
                                        s.direct_addr,
                                    )
                                })
                            });

                            let Some((target_dev_id, cipher, direct_addr)) = target else {
                                continue;
                            };
                            let Ok((nonce, ct)) = cipher.encrypt(pkt) else {
                                continue;
                            };
                            let my_sid = sid_tun.load(std::sync::atomic::Ordering::Relaxed);
                            let frame = PacketFrame::new(
                                FrameHeader::new(MessageType::Data, my_sid, nonce),
                                Bytes::from(ct),
                            );
                            let Ok(encoded) = frame.encode() else {
                                continue;
                            };

                            if let Some(addr) = direct_addr {
                                let _ = udp_tx_tun.send((encoded, addr));
                            } else if relay_flag.load(std::sync::atomic::Ordering::Relaxed) {
                                let msg = ClientSignal::RelayPacket {
                                    target_device_id: target_dev_id,
                                    payload_b64: B64.encode(&encoded),
                                };
                                if let Ok(txt) = serde_json::to_string(&msg) {
                                    let _ = ws_tx_tun.send(txt);
                                }
                            }
                        }
                    });
                    rt.write().await.log("TUN 数据面转发线程已启动（E2EE UDP P2P / 可选中转）");
                }
            }

            tokio::select! {
                _ = hb_interval.tick() => {
                    let hb = ClientSignal::Heartbeat {
                        nat_type,
                        public_addrs: public_addrs.clone(),
                        lan_addrs: Vec::new(),
                        ipv6_addrs: Vec::new(),
                    };
                    if let Ok(text) = serde_json::to_string(&hb) {
                        let _ = ws_tx.send(text);
                    }
                }
                _ = punch_interval.tick() => {
                    // 对尚未建立直连的节点持续重试打洞
                    let my_sid = local_short_id.load(std::sync::atomic::Ordering::Relaxed);
                    if my_sid == 0 {
                        continue;
                    }
                    let pending: Vec<(String, Vec<SocketAddr>)> = {
                        let map = sessions.read().await;
                        map.values()
                            .filter(|s| s.direct_addr.is_none() && !s.candidates.is_empty())
                            .map(|s| (s.device_id.clone(), s.candidates.clone()))
                            .collect()
                    };
                    for (target_id, cands) in pending {
                        let nonce: u64 = rand::random();
                        let sock = Arc::clone(&udp_sock);
                        let cands_clone = cands.clone();
                        tokio::spawn(async move {
                            let _ = send_udp_punch_burst(&sock, &cands_clone, my_sid, nonce, 2).await;
                        });
                        let req = ClientSignal::PunchRequest {
                            target_device_id: target_id,
                            nonce,
                            candidate_addrs: public_addrs.clone(),
                            preference: TunnelPreference::Auto,
                        };
                        if let Ok(txt) = serde_json::to_string(&req) {
                            let _ = ws_tx.send(txt);
                        }
                    }
                }
                msg = ws_read.next() => {
                    let Some(Ok(Message::Text(text))) = msg else {
                        break;
                    };
                    let Ok(signal) = serde_json::from_str::<ServerSignal>(&text) else {
                        continue;
                    };
                    match signal {
                        ServerSignal::Welcome { short_id, virtual_ip, relay_enabled, peers, server_mode, .. } => {
                            local_short_id.store(short_id, std::sync::atomic::Ordering::Relaxed);
                            relay_enabled_flag.store(relay_enabled, std::sync::atomic::Ordering::Relaxed);

                            let mut sess_map = sessions.write().await;
                            sess_map.clear();
                            for p in &peers {
                                if let Some(s) = build_session(&local_kp, short_id, p) {
                                    let cands = s.candidates.clone();
                                    let tid = s.device_id.clone();
                                    sess_map.insert(tid.clone(), s);
                                    if !cands.is_empty() {
                                        let sock = Arc::clone(&udp_sock);
                                        let nonce: u64 = rand::random();
                                        tokio::spawn(async move {
                                            let _ = send_udp_punch_burst(&sock, &cands, short_id, nonce, 3).await;
                                        });
                                        let req = ClientSignal::PunchRequest {
                                            target_device_id: tid,
                                            nonce,
                                            candidate_addrs: public_addrs.clone(),
                                            preference: TunnelPreference::Auto,
                                        };
                                        if let Ok(txt) = serde_json::to_string(&req) {
                                            let _ = ws_tx.send(txt);
                                        }
                                    }
                                }
                            }
                            drop(sess_map);

                            let mut guard = rt.write().await;
                            guard.virtual_ip = virtual_ip.clone();
                            guard.relay_available = relay_enabled;
                            guard.status_text = format!("已接入 ({})", server_mode);
                            guard.peers = peers.into_iter().map(|p| PeerView {
                                device_id: p.device_id,
                                name: p.name,
                                virtual_ip: p.virtual_ip,
                                nat_type: p.nat_type,
                                transport: if relay_enabled {
                                    TransportKind::Relay
                                } else {
                                    TransportKind::Offline
                                },
                                rtt_ms: None,
                                tx_kbps: 0.0,
                                rx_kbps: 0.0,
                                subnet_routes: p.subnet_routes,
                            }).collect();
                            let has_remote_routes = guard.peers.iter().any(|p| !p.subnet_routes.is_empty());
                            let count = guard.peers.len();
                            guard.log(format!(
                                "信令握手成功 | 虚拟IP={} | 在线对端={} 台 | 中转={}",
                                virtual_ip,
                                count,
                                if relay_enabled { "开启" } else { "禁用" }
                            ));
                            let need_tun = guard.room_mode == "subnet" || has_remote_routes;
                            drop(guard);
                            if need_tun {
                                crate::ensure_tun_open(&rt).await;
                            }
                        }
                        ServerSignal::PeerUpdated { peer } => {
                            let my_sid = local_short_id.load(std::sync::atomic::Ordering::Relaxed);
                            let peer_has_routes = !peer.subnet_routes.is_empty();
                            if my_sid != 0 {
                                if let Some(s) = build_session(&local_kp, my_sid, &peer) {
                                    let cands = s.candidates.clone();
                                    let tid = s.device_id.clone();
                                    sessions.write().await.insert(tid, s);
                                    if !cands.is_empty() {
                                        let sock = Arc::clone(&udp_sock);
                                        let nonce: u64 = rand::random();
                                        tokio::spawn(async move {
                                            let _ = send_udp_punch_burst(&sock, &cands, my_sid, nonce, 3).await;
                                        });
                                    }
                                }
                            }
                            let relay_on = relay_enabled_flag.load(std::sync::atomic::Ordering::Relaxed);
                            let mut guard = rt.write().await;
                            let pv = PeerView {
                                device_id: peer.device_id.clone(),
                                name: peer.name,
                                virtual_ip: peer.virtual_ip,
                                nat_type: peer.nat_type,
                                transport: if relay_on {
                                    TransportKind::Relay
                                } else {
                                    TransportKind::Offline
                                },
                                rtt_ms: None,
                                tx_kbps: 0.0,
                                rx_kbps: 0.0,
                                subnet_routes: peer.subnet_routes,
                            };
                            if let Some(existing) = guard.peers.iter_mut().find(|p| p.device_id == peer.device_id) {
                                if existing.transport == TransportKind::UdpDirect {
                                    // 保持直连徽章
                                } else {
                                    *existing = pv;
                                }
                            } else {
                                guard.peers.push(pv);
                            }
                            let need_tun = guard.room_mode == "subnet" || peer_has_routes;
                            drop(guard);
                            if need_tun {
                                crate::ensure_tun_open(&rt).await;
                            }
                        }
                        ServerSignal::PeerOffline { device_id } => {
                            sessions.write().await.remove(&device_id);
                            let mut guard = rt.write().await;
                            guard.peers.retain(|p| p.device_id != device_id);
                        }
                        ServerSignal::PunchOffer { from_device_id, nonce, candidate_addrs, .. } => {
                            let my_sid = local_short_id.load(std::sync::atomic::Ordering::Relaxed);
                            let addrs: Vec<SocketAddr> = candidate_addrs
                                .iter()
                                .filter_map(|s| s.parse().ok())
                                .collect();
                            if !addrs.is_empty() && my_sid != 0 {
                                let sock = Arc::clone(&udp_sock);
                                let addrs_c = addrs.clone();
                                tokio::spawn(async move {
                                    let _ = send_udp_punch_burst(&sock, &addrs_c, my_sid, nonce, 3).await;
                                });
                            }
                            let ans = ClientSignal::PunchAnswer {
                                target_device_id: from_device_id,
                                nonce,
                                candidate_addrs: public_addrs.clone(),
                            };
                            if let Ok(txt) = serde_json::to_string(&ans) {
                                let _ = ws_tx.send(txt);
                            }
                        }
                        ServerSignal::PunchResponse { candidate_addrs, nonce, .. } => {
                            let my_sid = local_short_id.load(std::sync::atomic::Ordering::Relaxed);
                            let addrs: Vec<SocketAddr> = candidate_addrs
                                .iter()
                                .filter_map(|s| s.parse().ok())
                                .collect();
                            if !addrs.is_empty() && my_sid != 0 {
                                let sock = Arc::clone(&udp_sock);
                                tokio::spawn(async move {
                                    let _ = send_udp_punch_burst(&sock, &addrs, my_sid, nonce, 3).await;
                                });
                            }
                        }
                        ServerSignal::RelayPacket { from_device_id, payload_b64 } => {
                            let Ok(raw) = B64.decode(payload_b64.trim()) else {
                                continue;
                            };
                            let Ok(frame) = PacketFrame::decode(&raw) else {
                                continue;
                            };
                            let decrypted = {
                                let mut map = sessions.write().await;
                                if let Some(s) = map.get_mut(&from_device_id) {
                                    match s.cipher.decrypt(
                                        frame.header.nonce,
                                        &frame.payload,
                                        &mut s.replay,
                                    ) {
                                        Ok(pt) => Some(pt),
                                        Err(e) => {
                                            warn!("Relay decrypt failed from {}: {}", from_device_id, e);
                                            None
                                        }
                                    }
                                } else {
                                    None
                                }
                            };
                            if let Some(pkt) = decrypted {
                                if let Some(dev) = rt
                                    .read()
                                    .await
                                    .nic
                                    .as_ref()
                                    .and_then(|n| n.device_handle())
                                {
                                    let _ = dev.send(&pkt);
                                }
                            }
                        }
                        ServerSignal::Error { code, message } => {
                            rt.write().await.log(format!("服务端错误 [{}]: {}", code, message));
                        }
                    }
                }
            }
        }

        ws_writer_task.abort();
        udp_writer_task.abort();
        udp_reader_task.abort();

        if rt.read().await.connected {
            rt.write().await.status_text = format!("连接断开，{}s 后重连", backoff_secs);
            tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
            backoff_secs = (backoff_secs * 2).min(30);
        }
    }
}
