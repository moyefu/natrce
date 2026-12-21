use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

static NEXT_CONN_ID: AtomicU64 = AtomicU64::new(1);

use axum::extract::ws::{Message, WebSocket};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use molian_proto::{ClientSignal, NatType, PeerEndpointInfo, ServerSignal};
use sqlx::SqlitePool;
use tokio::sync::{mpsc, RwLock};
use tracing::{debug, info};

use crate::auth::verify_jwt;
use molian_proto::ServerMode;

#[derive(Clone)]
pub struct OnlinePeer {
    pub conn_id: u64,
    pub info: PeerEndpointInfo,
    pub network_id: String,
    pub tx: mpsc::UnboundedSender<String>,
}

#[derive(Default)]
pub struct SignalingHub {
    /// device_id -> OnlinePeer
    peers: RwLock<HashMap<String, OnlinePeer>>,
    /// network_id -> 30s host disconnect grace timer task
    grace_tasks: RwLock<HashMap<String, tokio::task::JoinHandle<()>>>,
}

impl SignalingHub {
    pub async fn cancel_host_grace(&self, network_id: &str) {
        if let Some(handle) = self.grace_tasks.write().await.remove(network_id) {
            handle.abort();
        }
    }

    pub async fn set_host_grace(&self, network_id: String, handle: tokio::task::JoinHandle<()>) {
        if let Some(prev) = self.grace_tasks.write().await.insert(network_id, handle) {
            prev.abort();
        }
    }

    /// 向指定单个在线设备下发断开通知
    pub async fn kick_device(&self, device_id: &str, reason: &str, message: &str) {
        let msg = serde_json::to_string(&ServerSignal::RoomClosed {
            reason: reason.to_string(),
            message: message.to_string(),
        })
        .unwrap_or_default();
        let _ = self.send_to(device_id, &msg).await;
    }

    /// 向房间内所有在线房客（排除房主设备）下发 RoomClosed 通知
    pub async fn kick_network_guests(
        &self,
        network_id: &str,
        exclude_host_device_id: Option<&str>,
        reason: &str,
        message: &str,
    ) {
        let msg = serde_json::to_string(&ServerSignal::RoomClosed {
            reason: reason.to_string(),
            message: message.to_string(),
        })
        .unwrap_or_default();
        self.broadcast_network(network_id, exclude_host_device_id, &msg)
            .await;
    }
    pub async fn online_count(&self) -> usize {
        self.peers.read().await.len()
    }

    pub async fn is_online(&self, device_id: &str) -> bool {
        self.peers.read().await.contains_key(device_id)
    }

    pub async fn online_nat_distribution(&self) -> HashMap<String, usize> {
        let map = self.peers.read().await;
        let mut counts = HashMap::new();
        for peer in map.values() {
            *counts
                .entry(peer.info.nat_type.as_str().to_string())
                .or_insert(0) += 1;
        }
        counts
    }

    pub async fn register(&self, peer: OnlinePeer) {
        let network_id = peer.network_id.clone();
        let peer_info = peer.info.clone();
        let device_id = peer_info.device_id.clone();
        self.peers.write().await.insert(device_id.clone(), peer);

        let msg = serde_json::to_string(&ServerSignal::PeerUpdated { peer: peer_info })
            .unwrap_or_default();
        self.broadcast_network(&network_id, Some(&device_id), &msg)
            .await;
    }

    pub async fn unregister(&self, device_id: &str) {
        let removed = self.peers.write().await.remove(device_id);
        if let Some(peer) = removed {
            let msg = serde_json::to_string(&ServerSignal::PeerOffline {
                device_id: device_id.to_string(),
            })
            .unwrap_or_default();
            self.broadcast_network(&peer.network_id, Some(device_id), &msg)
                .await;
        }
    }

    /// 仅当当前注册的连接 ID 与断线连接匹配时才移除，防止旧半开连接误踢新重连会话
    pub async fn unregister_conn(&self, device_id: &str, conn_id: u64) -> bool {
        let removed = {
            let mut map = self.peers.write().await;
            if map.get(device_id).map(|p| p.conn_id == conn_id).unwrap_or(false) {
                map.remove(device_id)
            } else {
                None
            }
        };
        if let Some(peer) = removed {
            let msg = serde_json::to_string(&ServerSignal::PeerOffline {
                device_id: device_id.to_string(),
            })
            .unwrap_or_default();
            self.broadcast_network(&peer.network_id, Some(device_id), &msg)
                .await;
            true
        } else {
            false
        }
    }

    pub async fn peers_in_network(&self, network_id: &str, exclude_id: &str) -> Vec<PeerEndpointInfo> {
        let map = self.peers.read().await;
        map.values()
            .filter(|p| p.network_id == network_id && p.info.device_id != exclude_id)
            .map(|p| p.info.clone())
            .collect()
    }

    pub async fn send_to(&self, device_id: &str, payload: &str) -> bool {
        let map = self.peers.read().await;
        if let Some(peer) = map.get(device_id) {
            return peer.tx.send(payload.to_string()).is_ok();
        }
        false
    }

    pub async fn broadcast_network(
        &self,
        network_id: &str,
        exclude_device_id: Option<&str>,
        payload: &str,
    ) {
        let map = self.peers.read().await;
        for (id, peer) in map.iter() {
            if peer.network_id == network_id && exclude_device_id != Some(id.as_str()) {
                let _ = peer.tx.send(payload.to_string());
            }
        }
    }

    pub async fn update_heartbeat(
        &self,
        device_id: &str,
        nat_type: NatType,
        public_addrs: Vec<String>,
        lan_addrs: Vec<String>,
        ipv6_addrs: Vec<String>,
    ) {
        let updated = {
            let mut map = self.peers.write().await;
            if let Some(peer) = map.get_mut(device_id) {
                peer.info.nat_type = nat_type;
                peer.info.public_addrs = public_addrs;
                peer.info.lan_addrs = lan_addrs;
                peer.info.ipv6_addrs = ipv6_addrs;
                Some((peer.network_id.clone(), peer.info.clone()))
            } else {
                None
            }
        };

        if let Some((net_id, info)) = updated {
            let msg = serde_json::to_string(&ServerSignal::PeerUpdated { peer: info })
                .unwrap_or_default();
            self.broadcast_network(&net_id, Some(device_id), &msg).await;
        }
    }

    pub async fn update_peer_routes(&self, device_id: &str, routes: Vec<String>) {
        let updated = {
            let mut map = self.peers.write().await;
            if let Some(peer) = map.get_mut(device_id) {
                peer.info.subnet_routes = routes;
                Some((peer.network_id.clone(), peer.info.clone()))
            } else {
                None
            }
        };
        if let Some((net_id, info)) = updated {
            let msg = serde_json::to_string(&ServerSignal::PeerUpdated { peer: info })
                .unwrap_or_default();
            self.broadcast_network(&net_id, Some(device_id), &msg).await;
        }
    }
}

pub async fn handle_signaling_socket(
    socket: WebSocket,
    hub: Arc<SignalingHub>,
    pool: SqlitePool,
    jwt_secret: String,
    forced_mode: ServerMode,
) {
    let conn_id = NEXT_CONN_ID.fetch_add(1, Ordering::Relaxed);
    let (mut sender, mut receiver) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    let writer_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if sender.send(Message::Text(msg.into())).await.is_err() {
                break;
            }
        }
    });

    let mut authed_device_id: Option<String> = None;
    let mut authed_short_id: u64 = 0;
    let mut authed_network_id: Option<String> = None;
    let mut close_reason = "client_closed";

    while let Some(Ok(frame)) = receiver.next().await {
        let Message::Text(text) = frame else {
            continue;
        };
        let signal: ClientSignal = match serde_json::from_str(&text) {
            Ok(s) => s,
            Err(e) => {
                let err = serde_json::to_string(&ServerSignal::Error {
                    code: "bad_signal".to_string(),
                    message: format!("invalid signal json: {}", e),
                })
                .unwrap_or_default();
                let _ = tx.send(err);
                continue;
            }
        };

        match signal {
            ClientSignal::Hello {
                token,
                device_id,
                network_id,
                public_key,
                nat_type,
                public_addrs,
                lan_addrs,
                ipv6_addrs,
                room_version,
                ..
            } => {
                let claims = match verify_jwt(&jwt_secret, &token) {
                    Ok(c) => c,
                    Err(_) => {
                        close_reason = "unauthorized";
                        let _ = tx.send(
                            serde_json::to_string(&ServerSignal::Error {
                                code: "unauthorized".to_string(),
                                message: "登录凭证无效或已过期".to_string(),
                            })
                            .unwrap_or_default(),
                        );
                        break;
                    }
                };

                let row: Option<(String, i64, String, String, String, String, String, i64, Option<String>, String)> =
                    sqlx::query_as(
                        "SELECT d.id, d.short_id, d.name, d.virtual_ip, d.approval_status, n.cidr, d.user_id, n.room_version, n.host_device_id, d.machine_id
                         FROM devices d JOIN networks n ON n.id = d.network_id
                         WHERE d.id = ? AND d.network_id = ?",
                    )
                    .bind(&device_id)
                    .bind(&network_id)
                    .fetch_optional(&pool)
                    .await
                    .unwrap_or(None);

                let Some((dev_id, short_id_i64, dev_name, vip, status, net_cidr, owner_id, db_room_version_i64, host_device_id, machine_id)) = row
                else {
                    let _ = tx.send(
                        serde_json::to_string(&ServerSignal::Error {
                            code: "device_not_found".to_string(),
                            message: "设备未注册或网络不匹配".to_string(),
                        })
                        .unwrap_or_default(),
                    );
                    break;
                };

                if owner_id != claims.sub && claims.role != "admin" {
                    let _ = tx.send(
                        serde_json::to_string(&ServerSignal::Error {
                            code: "forbidden".to_string(),
                            message: "无权接入该设备".to_string(),
                        })
                        .unwrap_or_default(),
                    );
                    break;
                }

                if status != "approved" {
                    let _ = tx.send(
                        serde_json::to_string(&ServerSignal::Error {
                            code: "device_not_approved".to_string(),
                            message: format!("设备当前状态为 {}，请先在控制台审批通过", status),
                        })
                        .unwrap_or_default(),
                    );
                    break;
                }

                let db_room_version = db_room_version_i64.max(1) as u64;
                let is_host_device = host_device_id.as_deref() == Some(dev_id.as_str());
                if !is_host_device {
                    if let Some(client_ver) = room_version {
                        if client_ver != 0 && client_ver != db_room_version {
                            close_reason = "room_config_changed";
                            let _ = tx.send(
                                serde_json::to_string(&ServerSignal::RoomClosed {
                                    reason: "room_config_changed".to_string(),
                                    message: "房主已变更房间类型或密码，请重新校验加入".to_string(),
                                })
                                .unwrap_or_default(),
                            );
                            break;
                        }
                    }
                } else {
                    hub.cancel_host_grace(&network_id).await;
                    let _ = sqlx::query("UPDATE networks SET host_last_reason = 'online' WHERE id = ?")
                        .bind(&network_id)
                        .execute(&pool)
                        .await;
                }

                // 封禁校验：机器码黑名单 & 公网 IP 黑名单
                let first_pub_ip = public_addrs
                    .first()
                    .map(|s| s.split(':').next().unwrap_or(s).to_string())
                    .unwrap_or_default();
                if !machine_id.is_empty() {
                    let mb: Option<(String,)> =
                        sqlx::query_as("SELECT machine_id FROM banned_machines WHERE machine_id = ? LIMIT 1")
                            .bind(&machine_id)
                            .fetch_optional(&pool)
                            .await
                            .unwrap_or(None);
                    if mb.is_some() {
                        close_reason = "machine_banned";
                        let _ = tx.send(
                            serde_json::to_string(&ServerSignal::RoomClosed {
                                reason: "machine_banned".to_string(),
                                message: "该机器码已被管理员封禁".to_string(),
                            })
                            .unwrap_or_default(),
                        );
                        break;
                    }
                }
                if !first_pub_ip.is_empty() {
                    let ib: Option<(String,)> =
                        sqlx::query_as("SELECT ip FROM banned_ips WHERE ip = ? LIMIT 1")
                            .bind(&first_pub_ip)
                            .fetch_optional(&pool)
                            .await
                            .unwrap_or(None);
                    if ib.is_some() {
                        close_reason = "ip_banned";
                        let _ = tx.send(
                            serde_json::to_string(&ServerSignal::RoomClosed {
                                reason: "ip_banned".to_string(),
                                message: format!("当前 IP {} 已被管理员封禁", first_pub_ip),
                            })
                            .unwrap_or_default(),
                        );
                        break;
                    }
                }
                // 防多开策略：若该机器开启了 block_multi_connect，则踢掉同机器码的其他在线连接
                if !machine_id.is_empty() {
                    let pol: Option<(i64,)> = sqlx::query_as(
                        "SELECT block_multi_connect FROM machine_policies WHERE machine_id = ? LIMIT 1",
                    )
                    .bind(&machine_id)
                    .fetch_optional(&pool)
                    .await
                    .unwrap_or(None);
                    if pol.map(|p| p.0 != 0).unwrap_or(false) {
                        let others: Vec<(String,)> = sqlx::query_as(
                            "SELECT id FROM devices WHERE machine_id = ? AND id != ?",
                        )
                        .bind(&machine_id)
                        .bind(&dev_id)
                        .fetch_all(&pool)
                        .await
                        .unwrap_or_default();
                        for (oid,) in others {
                            if hub.is_online(&oid).await {
                                hub.kick_device(
                                    &oid,
                                    "multi_connect_blocked",
                                    "管理员已禁止该机器多开，旧连接已下线",
                                )
                                .await;
                                hub.unregister(&oid).await;
                            }
                        }
                    }
                }

                let now = Utc::now().to_rfc3339();
                let _ = sqlx::query(
                    "UPDATE devices SET public_key = ?, last_nat_type = ?, last_seen_at = ?, last_public_ip = CASE WHEN ? != '' THEN ? ELSE last_public_ip END WHERE id = ?",
                )
                .bind(&public_key)
                .bind(nat_type.as_str())
                .bind(&now)
                .bind(&first_pub_ip)
                .bind(&first_pub_ip)
                .bind(&dev_id)
                .execute(&pool)
                .await;

                let routes: Vec<(String,)> = sqlx::query_as(
                    "SELECT cidr FROM subnet_routes WHERE device_id = ? AND enabled = 1 AND approved = 1",
                )
                .bind(&dev_id)
                .fetch_all(&pool)
                .await
                .unwrap_or_default();

                let short_id = short_id_i64 as u64;
                let info = PeerEndpointInfo {
                    device_id: dev_id.clone(),
                    short_id,
                    name: dev_name,
                    virtual_ip: vip.clone(),
                    public_key,
                    nat_type,
                    public_addrs,
                    lan_addrs,
                    ipv6_addrs,
                    subnet_routes: routes.into_iter().map(|r| r.0).collect(),
                    online: true,
                };

                let peers = hub.peers_in_network(&network_id, &dev_id).await;
                let net_relay: Option<(i64,)> =
                    sqlx::query_as("SELECT allow_relay FROM networks WHERE id = ?")
                        .bind(&network_id)
                        .fetch_optional(&pool)
                        .await
                        .unwrap_or(None);
                // 中转权限由房间级 allow_relay 决定：public 模式新房默认 0，管理员可按房间单独开启白名单中转
                let relay_enabled = net_relay.map(|r| r.0 != 0).unwrap_or(false);

                let welcome = serde_json::to_string(&ServerSignal::Welcome {
                    device_id: dev_id.clone(),
                    short_id,
                    virtual_ip: vip,
                    network_cidr: net_cidr,
                    server_mode: forced_mode.as_str().to_string(),
                    relay_enabled,
                    room_version: db_room_version,
                    peers,
                })
                .unwrap_or_default();
                let _ = tx.send(welcome);

                hub.register(OnlinePeer {
                    conn_id,
                    info,
                    network_id: network_id.clone(),
                    tx: tx.clone(),
                })
                .await;

                authed_device_id = Some(dev_id.clone());
                authed_short_id = short_id;
                authed_network_id = Some(network_id);
                info!("signaling peer online: {}", dev_id);
            }
            ClientSignal::Heartbeat {
                nat_type,
                public_addrs,
                lan_addrs,
                ipv6_addrs,
            } => {
                let Some(ref dev_id) = authed_device_id else {
                    continue;
                };
                let now = Utc::now().to_rfc3339();
                let _ = sqlx::query(
                    "UPDATE devices SET last_nat_type = ?, last_seen_at = ? WHERE id = ?",
                )
                .bind(nat_type.as_str())
                .bind(&now)
                .bind(dev_id)
                .execute(&pool)
                .await;
                hub.update_heartbeat(dev_id, nat_type, public_addrs, lan_addrs, ipv6_addrs)
                    .await;
            }
            ClientSignal::PunchRequest {
                target_device_id,
                nonce,
                candidate_addrs,
                preference,
            } => {
                let Some(ref from_id) = authed_device_id else {
                    continue;
                };
                let start_at_ms = Utc::now().timestamp_millis() + 200;
                let offer = serde_json::to_string(&ServerSignal::PunchOffer {
                    from_device_id: from_id.clone(),
                    from_short_id: authed_short_id,
                    nonce,
                    candidate_addrs,
                    preference,
                    start_at_ms,
                })
                .unwrap_or_default();
                let _ = hub.send_to(&target_device_id, &offer).await;
            }
            ClientSignal::PunchAnswer {
                target_device_id,
                nonce,
                candidate_addrs,
            } => {
                let Some(ref from_id) = authed_device_id else {
                    continue;
                };
                let start_at_ms = Utc::now().timestamp_millis() + 150;
                let resp = serde_json::to_string(&ServerSignal::PunchResponse {
                    from_device_id: from_id.clone(),
                    nonce,
                    candidate_addrs,
                    start_at_ms,
                })
                .unwrap_or_default();
                let _ = hub.send_to(&target_device_id, &resp).await;
            }
            ClientSignal::RelayPacket {
                target_device_id,
                payload_b64,
            } => {
                let (Some(ref from_id), Some(ref net_id)) = (&authed_device_id, &authed_network_id)
                else {
                    continue;
                };
                let net_relay: Option<(i64,)> =
                    sqlx::query_as("SELECT allow_relay FROM networks WHERE id = ?")
                        .bind(net_id)
                        .fetch_optional(&pool)
                        .await
                        .unwrap_or(None);
                let allowed = net_relay.map(|r| r.0 != 0).unwrap_or(false);

                if !allowed {
                    let msg = serde_json::to_string(&ServerSignal::Error {
                        code: "relay_disabled".to_string(),
                        message: "当前房间未开启辅助中转，仅支持 P2P 直连".to_string(),
                    })
                    .unwrap_or_default();
                    let _ = tx.send(msg);
                    continue;
                }

                let byte_len = payload_b64.len() as i64;
                let hour = Utc::now().format("%Y-%m-%dT%H").to_string();
                let _ = sqlx::query(
                    "INSERT INTO relay_stats (id, network_id, device_id, bytes_tx, bytes_rx, period_hour)
                     VALUES (?, ?, ?, ?, 0, ?)
                     ON CONFLICT(network_id, device_id, period_hour)
                     DO UPDATE SET bytes_tx = bytes_tx + excluded.bytes_tx",
                )
                .bind(uuid::Uuid::new_v4().to_string())
                .bind(net_id)
                .bind(from_id)
                .bind(byte_len)
                .bind(&hour)
                .execute(&pool)
                .await;

                let fwd = serde_json::to_string(&ServerSignal::RelayPacket {
                    from_device_id: from_id.clone(),
                    payload_b64,
                })
                .unwrap_or_default();
                if !hub.send_to(&target_device_id, &fwd).await {
                    debug!("relay target offline: {}", target_device_id);
                }
            }
        }
    }

    if let Some(dev_id) = authed_device_id {
        let removed = hub.unregister_conn(&dev_id, conn_id).await;
        if removed {
            if let Some(net_id) = authed_network_id {
                let host_row: Option<(Option<String>, String)> =
                    sqlx::query_as("SELECT host_device_id, host_last_reason FROM networks WHERE id = ?")
                        .bind(&net_id)
                        .fetch_optional(&pool)
                        .await
                        .unwrap_or(None);
                if let Some((Some(hdev), last_reason)) = host_row {
                    if hdev == dev_id && last_reason != "closed" && last_reason != "config_changed" {
                        let _ = sqlx::query("UPDATE networks SET host_last_reason = 'offline' WHERE id = ?")
                            .bind(&net_id)
                            .execute(&pool)
                            .await;
                        let hub_grace = Arc::clone(&hub);
                        let net_grace = net_id.clone();
                        let hdev_grace = dev_id.clone();
                        let handle = tokio::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                            if !hub_grace.is_online(&hdev_grace).await {
                                hub_grace
                                    .kick_network_guests(
                                        &net_grace,
                                        Some(&hdev_grace),
                                        "host_offline_timeout",
                                        "房主离线超时（30秒），房间已自动断开",
                                    )
                                    .await;
                            }
                        });
                        hub.set_host_grace(net_id, handle).await;
                    }
                }
            }
            info!("signaling socket closed: device={} reason={}", dev_id, close_reason);
        } else {
            info!("stale signaling socket closed (kept newer conn): device={} conn_id={} reason={}", dev_id, conn_id, close_reason);
        }
    } else {
        info!("signaling socket closed before auth: reason={}", close_reason);
    }
    writer_task.abort();
}
