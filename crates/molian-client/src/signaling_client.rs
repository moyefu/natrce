use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use molian_nat::detect_nat_type;
use molian_proto::{ClientSignal, NatType, ServerSignal, TransportKind};
use tokio::net::{lookup_host, UdpSocket};
use tokio::sync::RwLock;
use tokio_tungstenite::{connect_async, tungstenite::Message};

use crate::{PeerView, RuntimeState};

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
        let (server_url, stun_addr_cfg, token, device_id, network_id, public_key, preference) = {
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
            )
        };

        // 1. UDP STUN 探测公网地址与 NAT 类型
        let mut nat_type = NatType::Unknown;
        let mut public_addrs = Vec::new();
        if let Some(stun_target) = resolve_stun_target(&stun_addr_cfg, &server_url) {
            if let Ok(mut addrs) = lookup_host(&stun_target).await {
                if let Some(stun_sa) = addrs.next() {
                    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await {
                        match detect_nat_type(&sock, stun_sa, None).await {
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
        }

        let ws_url = build_ws_url(&server_url);
        rt.write().await.log(format!("正在连接信令通道: {}", ws_url));

        let ws_stream = match connect_async(&ws_url).await {
            Ok((stream, _)) => stream,
            Err(e) => {
                rt.write().await.log(format!(
                    "信令连接失败: {}，{}s 后重试",
                    e, backoff_secs
                ));
                rt.write().await.status_text = format!("信令重连中 ({}s)...", backoff_secs);
                tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                backoff_secs = (backoff_secs * 2).min(30);
                continue;
            }
        };

        backoff_secs = 2;
        let (mut write, mut read) = ws_stream.split();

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
            if write.send(Message::Text(text.into())).await.is_err() {
                continue;
            }
        }

        let mut hb_interval = tokio::time::interval(Duration::from_secs(25));
        hb_interval.tick().await; // skip immediate first tick

        loop {
            if !rt.read().await.connected {
                let _ = write.close().await;
                return;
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
                        if write.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                }
                msg = read.next() => {
                    let Some(Ok(Message::Text(text))) = msg else {
                        break;
                    };
                    let Ok(signal) = serde_json::from_str::<ServerSignal>(&text) else {
                        continue;
                    };
                    match signal {
                        ServerSignal::Welcome { virtual_ip, relay_enabled, peers, server_mode, .. } => {
                            let mut guard = rt.write().await;
                            guard.virtual_ip = virtual_ip.clone();
                            guard.relay_available = relay_enabled;
                            guard.status_text = format!("已接入 ({})", server_mode);
                            guard.peers = peers.into_iter().map(|p| PeerView {
                                device_id: p.device_id,
                                name: p.name,
                                virtual_ip: p.virtual_ip,
                                nat_type: p.nat_type,
                                transport: if !p.ipv6_addrs.is_empty() {
                                    TransportKind::Ipv6Direct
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
                            guard.log(format!("信令握手成功 | 虚拟IP={} | 在线对端={} 台 | 中转={}", virtual_ip, count, if relay_enabled { "开启" } else { "禁用" }));
                            let need_tun = guard.room_mode == "subnet" || has_remote_routes;
                            drop(guard);
                            if need_tun {
                                crate::ensure_tun_open(&rt).await;
                            }
                        }
                        ServerSignal::PeerUpdated { peer } => {
                            let peer_has_routes = !peer.subnet_routes.is_empty();
                            let mut guard = rt.write().await;
                            let pv = PeerView {
                                device_id: peer.device_id.clone(),
                                name: peer.name,
                                virtual_ip: peer.virtual_ip,
                                nat_type: peer.nat_type,
                                transport: if !peer.ipv6_addrs.is_empty() {
                                    TransportKind::Ipv6Direct
                                } else {
                                    TransportKind::UdpDirect
                                },
                                rtt_ms: None,
                                tx_kbps: 0.0,
                                rx_kbps: 0.0,
                                subnet_routes: peer.subnet_routes,
                            };
                            if let Some(existing) = guard.peers.iter_mut().find(|p| p.device_id == peer.device_id) {
                                *existing = pv;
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
                            let mut guard = rt.write().await;
                            guard.peers.retain(|p| p.device_id != device_id);
                        }
                        ServerSignal::PunchOffer { from_device_id, candidate_addrs, .. } => {
                            let addrs: Vec<SocketAddr> = candidate_addrs.iter().filter_map(|s| s.parse().ok()).collect();
                            rt.write().await.log(format!("收到打洞协调请求来自 {} ({} 个候选端点)", from_device_id, addrs.len()));
                        }
                        ServerSignal::Error { code, message } => {
                            rt.write().await.log(format!("服务端错误 [{}]: {}", code, message));
                        }
                        _ => {}
                    }
                }
            }
        }

        if rt.read().await.connected {
            rt.write().await.status_text = format!("连接断开，{}s 后重连", backoff_secs);
            tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
            backoff_secs = (backoff_secs * 2).min(30);
        }
    }
}
