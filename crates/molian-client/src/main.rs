mod config_store;
mod service;
mod signaling_client;
mod ui;

use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use axum::{
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
    Json, Router,
};
use chrono::Utc;
use clap::{Parser, Subcommand};
use molian_proto::{NatType, TransportKind, TunnelPreference};
use molian_tun::{TunConfig, VirtualNic};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, RwLock};
use tokio::task::JoinHandle;
use tower_http::cors::CorsLayer;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use crate::config_store::{
    default_config_path, load_config, save_config, PersistedClientConfig, SavedUser,
};
use crate::service::handle_service_command;
use crate::signaling_client::run_signaling_loop;
use crate::ui::static_handler;

const UI_COOKIE_NAME: &str = "molian_ui_sid";

#[derive(Debug, Clone, Parser)]
#[command(name = "molian-client", version, about = "墨连 (MoLian) P2P 虚拟组网客户端")]
pub struct Args {
    #[command(subcommand)]
    pub command: Option<ClientCommand>,

    #[arg(long, env = "MOLIAN_UI_LISTEN", default_value = "127.0.0.1:28680", global = true)]
    pub ui_listen: String,

    #[arg(long, env = "MOLIAN_SERVER", default_value = "https://natrce.moyefu.cn", global = true)]
    pub server: String,

    #[arg(long, env = "MOLIAN_STUN", default_value = "", global = true)]
    pub stun: String,

    #[arg(long, env = "MOLIAN_CONFIG", global = true)]
    pub config: Option<PathBuf>,

    /// 启动时直接设置独立控制台密码
    #[arg(long, env = "MOLIAN_UI_PASSWORD", global = true)]
    pub ui_password: Option<String>,

    /// 启动时自动登录的账号（用户名或邮箱）
    #[arg(long, env = "MOLIAN_ACCOUNT", global = true)]
    pub account: Option<String>,

    /// 启动时自动登录的密码
    #[arg(long, env = "MOLIAN_PASSWORD", global = true)]
    pub password: Option<String>,

    /// 启动后自动创建/开启房主房间（需已登录或同时提供 --account 与 --password）
    #[arg(long, env = "MOLIAN_AUTO_HOST", default_value_t = false, global = true)]
    pub auto_host: bool,

    /// 自动开房的房间名称
    #[arg(long, env = "MOLIAN_ROOM_NAME", default_value = "我的墨连服务", global = true)]
    pub room_name: String,

    /// 自动开房模式: port_forward (端口映射, 免网卡) | subnet (虚拟子网, 建网卡)
    #[arg(long, env = "MOLIAN_ROOM_MODE", default_value = "port_forward", global = true)]
    pub room_mode: String,

    /// 自动开房的可选密码（1-32 位字母/数字/特殊符号，不含空格）
    #[arg(long, env = "MOLIAN_ROOM_PIN", global = true)]
    pub room_pin: Option<String>,

    /// 自动开房的虚拟子网 CIDR（默认 10.144.0.0/24）
    #[arg(long, env = "MOLIAN_CIDR", default_value = "10.144.0.0/24", global = true)]
    pub cidr: String,
}

#[derive(Debug, Clone, Subcommand)]
pub enum ClientCommand {
    /// 安装为系统开机自启服务并启动（Linux systemd / Windows 计划任务）
    Install,
    /// 卸载系统开机自启服务
    Uninstall,
    /// 启动系统服务
    Start,
    /// 停止系统服务
    Stop,
    /// 重启系统服务
    Restart,
    /// 查看系统服务运行状态
    Status,
    /// 查看客户端版本与构建平台信息
    Version,
    /// 前台运行客户端（默认行为）
    Run,
    /// 设置独立控制台访问密码
    SetConsolePassword {
        /// 新的控制台密码
        password: String,
    },
    /// 清除独立控制台访问密码（恢复免密访问）
    ClearConsolePassword,
    /// 查看当前控制台访问密码
    ShowConsolePassword,
    /// 退出当前保存的墨连账号登录并关闭自动重连
    Logout,
    /// 查看本地配置摘要（已脱敏）
    Info,
    /// 重置并清空本地加密配置文件
    ResetConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientConfigState {
    pub server_url: String,
    pub stun_addr: String,
    pub device_name: String,
    pub preference: TunnelPreference,
    pub mtu: u16,
    pub network_id: String,
    pub device_id: String,
    pub token: String,
    pub subnet_routes: Vec<String>,
    pub port_forwards: Vec<PortForwardRule>,
}

fn default_bind_addr() -> String {
    "0.0.0.0".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PortForwardRule {
    pub name: String,
    pub protocol: String,
    #[serde(default = "default_bind_addr")]
    pub bind_addr: String,
    pub local_port: u16,
    pub remote_vip: String,
    pub remote_port: u16,
    pub enabled: bool,
}

#[derive(Debug)]
pub enum P2pForwardCmd {
    Open {
        stream_id: u32,
        target_vip: String,
        target_addr: String,
        data_tx: mpsc::UnboundedSender<Vec<u8>>,
        close_tx: mpsc::UnboundedSender<Option<String>>,
        ack_tx: tokio::sync::oneshot::Sender<Result<(), String>>,
    },
    Data {
        stream_id: u32,
        target_vip: String,
        payload: Vec<u8>,
    },
    Close {
        stream_id: u32,
        target_vip: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForwardStatus {
    pub name: String,
    pub local_port: u16,
    pub target: String,
    pub active: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkItem {
    pub id: String,
    pub name: String,
    pub cidr: String,
    #[serde(default)]
    pub room_code: String,
    #[serde(default)]
    pub room_mode: String,
    #[serde(default)]
    pub has_pin: bool,
    #[serde(default)]
    pub host_online: bool,
    #[serde(default)]
    pub is_owner: bool,
    #[serde(default)]
    pub allow_multi_subnet: bool,
    pub allow_relay: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerView {
    pub device_id: String,
    pub name: String,
    pub virtual_ip: String,
    pub nat_type: NatType,
    pub transport: TransportKind,
    pub rtt_ms: Option<u32>,
    pub tx_kbps: f64,
    pub rx_kbps: f64,
    pub subnet_routes: Vec<String>,
}

pub struct RuntimeState {
    pub config_path: PathBuf,
    pub persisted: PersistedClientConfig,
    pub config: ClientConfigState,
    pub public_key: String,
    pub role: String,
    pub room_code: String,
    /// "port_forward" (免网卡) | "subnet" (创建真实 tun-rs 虚拟网卡)
    pub room_mode: String,
    pub room_version: u64,
    pub room_has_pin: bool,
    pub p2p_forward_tx: Option<mpsc::UnboundedSender<P2pForwardCmd>>,
    pub allow_multi_subnet: bool,
    pub last_ui_activity: std::time::Instant,
    pub connected: bool,
    pub status_text: String,
    pub server_mode: String,
    pub virtual_ip: String,
    pub nat_type: NatType,
    pub relay_available: bool,
    pub networks: Vec<NetworkItem>,
    pub peers: Vec<PeerView>,
    pub logs: Vec<String>,
    pub nic: Option<VirtualNic>,
    pub tun_error: Option<String>,
    pub forward_tasks: Vec<JoinHandle<()>>,
    pub forward_shutdown: Option<tokio::sync::watch::Sender<bool>>,
    pub forward_statuses: Vec<ForwardStatus>,
    pub sig_task: Option<JoinHandle<()>>,
    pub ui_sessions: HashSet<String>,
}

impl RuntimeState {
    pub fn log(&mut self, msg: impl Into<String>) {
        let line = format!("[{}] {}", Utc::now().format("%H:%M:%S"), msg.into());
        self.logs.push(line);
        if self.logs.len() > 200 {
            self.logs.remove(0);
        }
    }

    pub fn sync_and_save(&mut self) {
        self.persisted.server_url = self.config.server_url.clone();
        self.persisted.stun_addr = self.config.stun_addr.clone();
        self.persisted.device_name = self.config.device_name.clone();
        self.persisted.preference = self.config.preference;
        self.persisted.mtu = self.config.mtu;
        self.persisted.network_id = self.config.network_id.clone();
        self.persisted.device_id = self.config.device_id.clone();
        self.persisted.token = self.config.token.clone();
        self.persisted.virtual_ip = self.virtual_ip.clone();
        self.persisted.role = self.role.clone();
        self.persisted.room_code = self.room_code.clone();
        self.persisted.room_mode = self.room_mode.clone();
        self.persisted.room_version = self.room_version;
        self.persisted.subnet_routes = self.config.subnet_routes.clone();
        self.persisted.port_forwards = self.config.port_forwards.clone();
        let _ = save_config(&self.config_path, &self.persisted);
    }

    pub fn stop_forwarders(&mut self) {
        if let Some(tx) = self.forward_shutdown.take() {
            let _ = tx.send(true);
        }
        for task in self.forward_tasks.drain(..) {
            task.abort();
        }
        self.forward_statuses.clear();
    }
}

#[derive(Clone)]
struct AppState {
    rt: Arc<RwLock<RuntimeState>>,
    http: reqwest::Client,
}

type ApiErr = (StatusCode, Json<serde_json::Value>);

fn api_err(status: StatusCode, msg: impl Into<String>) -> ApiErr {
    (status, Json(json!({ "error": msg.into() })))
}

fn extract_ui_cookie(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let mut kv = part.trim().splitn(2, '=');
        if kv.next()? == UI_COOKIE_NAME {
            let v = kv.next()?.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

async fn require_ui_auth(state: &AppState, headers: &HeaderMap) -> Result<(), ApiErr> {
    let rt = state.rt.read().await;
    // 未设置控制台密码时，直接放行访问（前端展示黄色风险警告）
    if rt.persisted.console_password.is_empty() {
        return Ok(());
    }
    let sid = extract_ui_cookie(headers)
        .ok_or_else(|| api_err(StatusCode::UNAUTHORIZED, "请输入控制台访问密码解锁"))?;
    if !rt.ui_sessions.contains(&sid) {
        return Err(api_err(StatusCode::UNAUTHORIZED, "控制台会话已失效，请重新输入控制台密码"));
    }
    Ok(())
}

fn make_cookie_header(sid: &str, max_age_secs: i64) -> HeaderValue {
    let val = format!(
        "{}={}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}",
        UI_COOKIE_NAME, sid, max_age_secs
    );
    HeaderValue::from_str(&val).unwrap_or_else(|_| HeaderValue::from_static(""))
}

/// 按需创建真实虚拟网卡（仅在 subnet 模式下或对端开启子网时调用）
pub async fn ensure_tun_open(rt_arc: &Arc<RwLock<RuntimeState>>) {
    let (already_open, cfg) = {
        let rt = rt_arc.read().await;
        let open = rt.nic.as_ref().map(|n| n.is_active()).unwrap_or(false);
        let vip = if rt.virtual_ip.is_empty() {
            "10.144.0.2".to_string()
        } else {
            rt.virtual_ip.clone()
        };
        (
            open,
            TunConfig {
                name: "molian0".to_string(),
                virtual_ip: vip,
                netmask: "255.255.255.0".to_string(),
                mtu: rt.config.mtu,
            },
        )
    };
    if already_open {
        return;
    }

    match VirtualNic::open(cfg.clone()) {
        Ok(nic) => {
            let mut rt = rt_arc.write().await;
            rt.nic = Some(nic);
            rt.tun_error = None;
            rt.log(format!("已创建真实虚拟网卡 {} (IP={})", cfg.name, cfg.virtual_ip));
        }
        Err(e) => {
            let msg = e.to_string();
            error!("{}", msg);
            let mut rt = rt_arc.write().await;
            rt.tun_error = Some(msg.clone());
            rt.log(format!("虚拟网卡创建失败: {}", msg));
        }
    }
}

/// 真实启动/重启端口映射 TCP 监听器并回显每条规则状态
pub async fn restart_forwarders(rt_arc: &Arc<RwLock<RuntimeState>>) {
    let (old_tasks, is_pf, rules, shut_rx_base) = {
        let mut rt = rt_arc.write().await;
        // 广播关闭信号，立即切断所有存量转发的 Keep-Alive TCP 长连接（防止旧连接串台）
        if let Some(tx) = rt.forward_shutdown.take() {
            let _ = tx.send(true);
        }
        let old_tasks: Vec<JoinHandle<()>> = rt.forward_tasks.drain(..).collect();
        rt.forward_statuses.clear();
        let is_pf = rt.room_mode == "port_forward";
        let rules = rt.config.port_forwards.clone();
        let shut_rx_base = if is_pf {
            let (shut_tx, shut_rx) = tokio::sync::watch::channel(false);
            rt.forward_shutdown = Some(shut_tx);
            Some(shut_rx)
        } else {
            None
        };
        (old_tasks, is_pf, rules, shut_rx_base)
    };

    // 确保旧 TcpListener 任务完全退出并释放端口，避免同端口热重载触发 os error 10048 / 98
    for task in old_tasks {
        task.abort();
        let _ = task.await;
    }

    if !is_pf {
        return;
    }
    let Some(shut_rx_base) = shut_rx_base else {
        return;
    };

    let mut handles = Vec::new();
    let mut statuses = Vec::new();
    let mut log_lines = Vec::new();

    for rule in rules {
        if !rule.enabled {
            continue;
        }
        let bind_host = if rule.bind_addr.trim().is_empty() {
            "0.0.0.0"
        } else {
            rule.bind_addr.trim()
        };
        let bind_addr = format!("{}:{}", bind_host, rule.local_port);
        let target_vip = rule.remote_vip.trim().to_string();
        let target_addr = format!("127.0.0.1:{}", rule.remote_port);
        let display_target = format!("{}:{}", target_vip, rule.remote_port);

        let listener = match TcpListener::bind(&bind_addr).await {
            Ok(l) => l,
            Err(e) => {
                let err_msg = e.to_string();
                error!("端口映射启动失败 {}: {}", bind_addr, err_msg);
                log_lines.push(format!(
                    "端口映射失败: {} ({}) -> {}",
                    rule.name, bind_addr, err_msg
                ));
                statuses.push(ForwardStatus {
                    name: rule.name,
                    local_port: rule.local_port,
                    target: display_target,
                    active: false,
                    error: Some(err_msg),
                });
                continue;
            }
        };

        log_lines.push(format!(
            "P2P 端口映射已启动: {} ({} -> [{}]:{})",
            rule.name, bind_addr, target_vip, rule.remote_port
        ));
        statuses.push(ForwardStatus {
            name: rule.name,
            local_port: rule.local_port,
            target: display_target,
            active: true,
            error: None,
        });

        let rt_fwd = Arc::clone(rt_arc);
        let mut shut_rx_accept = shut_rx_base.clone();
        let h = tokio::spawn(async move {
            loop {
                let (stream, _peer) = tokio::select! {
                    res = listener.accept() => match res {
                        Ok(v) => v,
                        Err(_) => break,
                    },
                    _ = shut_rx_accept.changed() => break,
                };
                let fwd_tx = { rt_fwd.read().await.p2p_forward_tx.clone() };
                let Some(fwd_tx) = fwd_tx else {
                    continue;
                };
                let stream_id: u32 = rand::random();
                let (data_tx, mut data_rx) = mpsc::unbounded_channel::<Vec<u8>>();
                let (close_tx, mut close_rx) = mpsc::unbounded_channel::<Option<String>>();
                let (ack_tx, ack_rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
                if fwd_tx
                    .send(P2pForwardCmd::Open {
                        stream_id,
                        target_vip: target_vip.clone(),
                        target_addr: target_addr.clone(),
                        data_tx,
                        close_tx,
                        ack_tx,
                    })
                    .is_err()
                {
                    continue;
                }
                let tv_read = target_vip.clone();
                let tv_close = target_vip.clone();
                let tx_read = fwd_tx.clone();
                let tx_close = fwd_tx.clone();
                let mut shut_rx_conn = shut_rx_accept.clone();
                tokio::spawn(async move {
                    // 等待远端 TcpOpenAck 确认目标端口已连通，避免首包 TcpData 抢跑丢失
                    tokio::select! {
                        res = tokio::time::timeout(std::time::Duration::from_secs(6), ack_rx) => {
                            match res {
                                Ok(Ok(Ok(()))) => {}
                                _ => {
                                    let _ = tx_close.send(P2pForwardCmd::Close {
                                        stream_id,
                                        target_vip: tv_close,
                                    });
                                    return;
                                }
                            }
                        }
                        _ = shut_rx_conn.changed() => {
                            let _ = tx_close.send(P2pForwardCmd::Close {
                                stream_id,
                                target_vip: tv_close,
                            });
                            return;
                        }
                    }
                    let (mut rd, mut wr) = stream.into_split();
                    let mut shut_rx_rd = shut_rx_conn.clone();
                    let mut shut_rx_wr = shut_rx_conn;
                    let read_task = tokio::spawn(async move {
                        let mut buf = vec![0u8; 1200];
                        loop {
                            tokio::select! {
                                res = rd.read(&mut buf) => match res {
                                    Ok(0) | Err(_) => break,
                                    Ok(n) => {
                                        if tx_read
                                            .send(P2pForwardCmd::Data {
                                                stream_id,
                                                target_vip: tv_read.clone(),
                                                payload: buf[..n].to_vec(),
                                            })
                                            .is_err()
                                        {
                                            break;
                                        }
                                    }
                                },
                                _ = shut_rx_rd.changed() => break,
                            }
                        }
                        let _ = tx_close.send(P2pForwardCmd::Close {
                            stream_id,
                            target_vip: tv_close,
                        });
                    });
                    let write_task = tokio::spawn(async move {
                        loop {
                            tokio::select! {
                                chunk = data_rx.recv() => {
                                    match chunk {
                                        Some(bytes) => {
                                            if wr.write_all(&bytes).await.is_err() {
                                                break;
                                            }
                                        }
                                        None => break,
                                    }
                                }
                                _ = close_rx.recv() => {
                                    break;
                                }
                                _ = shut_rx_wr.changed() => {
                                    break;
                                }
                            }
                        }
                        let _ = wr.shutdown().await;
                    });
                    let _ = tokio::join!(read_task, write_task);
                });
            }
        });
        handles.push(h);
    }

    let mut rt = rt_arc.write().await;
    rt.forward_tasks = handles;
    rt.forward_statuses = statuses;
    for line in log_lines {
        rt.log(line);
    }
}

async fn sync_subnet_routes_to_server(
    http: &reqwest::Client,
    server_url: &str,
    token: &str,
    device_id: &str,
    routes: &[String],
) -> Result<(), String> {
    let base = format!(
        "{}/api/devices/{}/routes",
        server_url.trim_end_matches('/'),
        device_id
    );
    let _ = http.delete(&base).bearer_auth(token).send().await;
    for cidr in routes {
        let c = cidr.trim();
        if c.is_empty() {
            continue;
        }
        let resp = http
            .post(&base)
            .bearer_auth(token)
            .json(&json!({ "cidr": c }))
            .send()
            .await
            .map_err(|e| format!("同步子网 {} 失败: {}", c, e))?;
        if !resp.status().is_success() {
            let txt = resp.text().await.unwrap_or_default();
            return Err(format!("服务端拒绝子网 {}: {}", c, txt));
        }
    }
    Ok(())
}

async fn start_connection_inner(rt_arc: &Arc<RwLock<RuntimeState>>) -> Result<(), String> {
    let (room_mode, url, code) = {
        let mut rt = rt_arc.write().await;
        if rt.config.token.trim().is_empty() || rt.config.device_id.trim().is_empty() {
            return Err("请先创建服务或通过 8 位房间号加入组网".to_string());
        }
        if let Some(prev) = rt.sig_task.take() {
            prev.abort();
        }
        rt.connected = true;
        rt.tun_error = None;
        rt.status_text = "正在连接信令并执行 NAT 探测...".to_string();
        let url = rt.config.server_url.clone();
        let code = rt.room_code.clone();
        let mode = rt.room_mode.clone();
        rt.log(format!("启动连接 -> {} (房间号 {} / 模式={})", url, code, mode));
        let rt_clone = Arc::clone(rt_arc);
        rt.sig_task = Some(tokio::spawn(run_signaling_loop(rt_clone)));
        (rt.room_mode.clone(), url, code)
    };
    let _ = (url, code);

    // 二选一：subnet 模式按需创建真实虚拟网卡；port_forward 模式免网卡并启动真实 TCP 映射
    if room_mode == "subnet" {
        ensure_tun_open(rt_arc).await;
    } else {
        {
            let mut rt = rt_arc.write().await;
            if let Some(mut nic) = rt.nic.take() {
                nic.close();
            }
        }
        restart_forwarders(rt_arc).await;
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let args = Args::parse();
    let config_path = args.config.clone().unwrap_or_else(default_config_path);

    if let Some(ref cmd) = args.command {
        match cmd {
            ClientCommand::Install
            | ClientCommand::Uninstall
            | ClientCommand::Start
            | ClientCommand::Stop
            | ClientCommand::Restart
            | ClientCommand::Status => {
                return handle_service_command(cmd, &args);
            }
            ClientCommand::SetConsolePassword { password } => {
                let mut cfg = load_config(&config_path);
                cfg.console_password = password.trim().to_string();
                save_config(&config_path, &cfg)?;
                println!("已更新控制台访问密码为: {}", cfg.console_password);
                return Ok(());
            }
            ClientCommand::ClearConsolePassword => {
                let mut cfg = load_config(&config_path);
                cfg.console_password.clear();
                save_config(&config_path, &cfg)?;
                println!("已清除控制台访问密码（当前可免密访问面板，建议尽快重新设置）");
                return Ok(());
            }
            ClientCommand::ShowConsolePassword => {
                let cfg = load_config(&config_path);
                if cfg.console_password.is_empty() {
                    println!("当前未设置控制台访问密码（免密模式）");
                } else {
                    println!("当前控制台访问密码: {}", cfg.console_password);
                }
                return Ok(());
            }
            ClientCommand::Logout => {
                let mut cfg = load_config(&config_path);
                cfg.token.clear();
                cfg.network_id.clear();
                cfg.device_id.clear();
                cfg.user = None;
                cfg.role = "none".to_string();
                cfg.room_code.clear();
                cfg.virtual_ip.clear();
                cfg.unattended_enabled = false;
                save_config(&config_path, &cfg)?;
                println!("已退出账号登录并关闭自动重连");
                return Ok(());
            }
            ClientCommand::Info => {
                let cfg = load_config(&config_path);
                println!("配置文件: {}", config_path.display());
                println!("信令地址: {}", cfg.server_url);
                println!("STUN 地址: {}", if cfg.stun_addr.is_empty() { "自动发现" } else { &cfg.stun_addr });
                println!("设备名称: {}", cfg.device_name);
                println!("绑定账号: {}", cfg.user.as_ref().map(|u| u.username.as_str()).unwrap_or("未登录"));
                println!("角色/房间: {} / {}", cfg.role, if cfg.room_code.is_empty() { "-" } else { &cfg.room_code });
                println!("虚拟 IP: {}", if cfg.virtual_ip.is_empty() { "-" } else { &cfg.virtual_ip });
                println!("自动重连: {}", if cfg.unattended_enabled { "开启" } else { "关闭" });
                println!("控制台密码: {}", if cfg.console_password.is_empty() { "未设置" } else { "已设置" });
                return Ok(());
            }
            ClientCommand::ResetConfig => {
                if config_path.exists() {
                    std::fs::remove_file(&config_path)?;
                }
                println!("已重置并删除本地配置: {}", config_path.display());
                return Ok(());
            }
            ClientCommand::Version => {
                println!(
                    "molian-client v{} ({}/{})",
                    env!("CARGO_PKG_VERSION"),
                    std::env::consts::OS,
                    std::env::consts::ARCH
                );
                return Ok(());
            }
            ClientCommand::Run => {}
        }
    }

    let mut persisted = load_config(&config_path);

    if !args.stun.trim().is_empty() {
        persisted.stun_addr = args.stun.trim().to_string();
    }
    if persisted.server_url.trim().is_empty() {
        persisted.server_url = args.server.clone();
    }
    if args.server != "https://natrce.moyefu.cn" {
        persisted.server_url = args.server.clone();
    }
    if let Some(ref cli_pw) = args.ui_password {
        persisted.console_password = cli_pw.trim().to_string();
        let _ = save_config(&config_path, &persisted);
    }

    let kp = persisted.keypair();
    let public_key = kp.public_b64();

    let config = ClientConfigState {
        server_url: persisted.server_url.clone(),
        stun_addr: persisted.stun_addr.clone(),
        device_name: persisted.device_name.clone(),
        preference: persisted.preference,
        mtu: persisted.mtu,
        network_id: persisted.network_id.clone(),
        device_id: persisted.device_id.clone(),
        token: persisted.token.clone(),
        subnet_routes: persisted.subnet_routes.clone(),
        port_forwards: persisted.port_forwards.clone(),
    };

    let mut rt = RuntimeState {
        config_path,
        virtual_ip: persisted.virtual_ip.clone(),
        room_mode: if persisted.room_mode.is_empty() {
            "port_forward".to_string()
        } else {
            persisted.room_mode.clone()
        },
        room_version: persisted.room_version,
        p2p_forward_tx: None,
        persisted,
        config,
        public_key,
        role: "none".to_string(),
        room_code: String::new(),
        room_has_pin: false,
        allow_multi_subnet: false,
        last_ui_activity: std::time::Instant::now(),
        connected: false,
        status_text: "未接入房间".to_string(),
        server_mode: String::new(),
        nat_type: NatType::Unknown,
        relay_available: false,
        networks: Vec::new(),
        peers: Vec::new(),
        logs: Vec::new(),
        nic: None,
        tun_error: None,
        forward_tasks: Vec::new(),
        forward_shutdown: None,
        forward_statuses: Vec::new(),
        sig_task: None,
        ui_sessions: HashSet::new(),
    };
    rt.log(format!(
        "墨连客户端启动 | os={} arch={} | 信令={} | STUN={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        rt.config.server_url,
        if rt.config.stun_addr.is_empty() { "自动发现" } else { &rt.config.stun_addr }
    ));

    let rt_arc = Arc::new(RwLock::new(rt));
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()?;

    // 启动无人值守守护任务（房主启动即开房；房客在闲置 60s 无 Web 操作后自动尝试重连）
    {
        let rt_watch = Arc::clone(&rt_arc);
        let http_watch = http.clone();
        tokio::spawn(async move {
            run_unattended_watcher(rt_watch, http_watch).await;
        });
    }

    let state = AppState { rt: rt_arc, http };

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/ui/state", get(public_ui_state))
        .route("/api/ui/unlock", post(unlock_console))
        .route("/api/ui/password", put(set_console_password))
        .route("/api/auth/login", post(proxy_login))
        .route("/api/auth/logout", post(logout))
        .route("/api/status", get(get_status))
        .route("/api/networks", get(fetch_networks))
        .route("/api/rooms/create", post(create_room))
        .route("/api/rooms/join", post(join_room))
        .route("/api/rooms/leave", post(leave_room))
        .route("/api/rooms/pin", patch(update_room_pin))
        .route("/api/unattended", post(set_unattended))
        .route("/api/config", put(update_config))
        .route("/api/connect", post(connect))
        .route("/api/disconnect", post(disconnect))
        .route("/api/logs", get(get_logs))
        .fallback(static_handler)
        .layer(CorsLayer::permissive())
        .with_state(state.clone());

    let addr: SocketAddr = args.ui_listen.parse()?;
    let _ = CLIENT_UI_PORT.set(addr.port());
    info!("墨连 (MoLian) Client Web UI listening on http://{}", addr);

    // 命令行自动登录与自动开房（在启动 Web 面板前完成并打印状态与房间号）
    if let (Some(acc), Some(pwd)) = (
        args.account.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        args.password.as_deref().filter(|s| !s.is_empty()),
    ) {
        let server_url = state.rt.read().await.config.server_url.trim_end_matches('/').to_string();
        let login_url = format!("{}/api/auth/login", server_url);
        match state
            .http
            .post(&login_url)
            .json(&json!({ "account": acc, "password": pwd }))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    let token = val.get("token").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let user: Option<SavedUser> = val
                        .get("user")
                        .and_then(|v| serde_json::from_value(v.clone()).ok());
                    if !token.is_empty() {
                        let mut rt = state.rt.write().await;
                        rt.config.token = token;
                        rt.persisted.user = user.clone();
                        rt.log(format!("CLI 自动登录成功: {}", acc));
                        rt.sync_and_save();
                        info!("CLI 自动登录成功 | 账号={}", acc);
                    }
                }
            }
            Ok(resp) => {
                let txt = resp.text().await.unwrap_or_default();
                tracing::error!("CLI 自动登录失败: {}", txt);
            }
            Err(e) => {
                tracing::error!("CLI 自动登录请求失败 ({}): {}", server_url, e);
            }
        }
    }

    if args.auto_host {
        let (server_url, token, device_name, public_key) = {
            let rt = state.rt.read().await;
            (
                rt.config.server_url.trim_end_matches('/').to_string(),
                rt.config.token.clone(),
                rt.config.device_name.clone(),
                rt.public_key.clone(),
            )
        };
        if token.is_empty() {
            tracing::error!("--auto-host 失败：尚未登录，请同时传入 --account 与 --password 或先在 Web 面板登录");
        } else {
            let room_mode = if args.room_mode.trim() == "subnet" {
                "subnet"
            } else {
                "port_forward"
            };
            let create_url = format!("{}/api/networks", server_url);
            match state
                .http
                .post(&create_url)
                .bearer_auth(&token)
                .json(&json!({
                    "name": args.room_name.trim(),
                    "cidr": args.cidr.trim(),
                    "room_mode": room_mode,
                    "room_pin": args.room_pin,
                }))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(net) = resp.json::<serde_json::Value>().await {
                        let net_id = net.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let room_code = net.get("room_code").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let room_version = net.get("room_version").and_then(|v| v.as_u64()).unwrap_or(1);
                        let has_pin = net.get("has_pin").and_then(|v| v.as_bool()).unwrap_or(false);
                        let reused = net.get("reused").and_then(|v| v.as_bool()).unwrap_or(false);
                        let allow_multi_subnet = net.get("allow_multi_subnet").and_then(|v| v.as_bool()).unwrap_or(false);
                        if !net_id.is_empty() {
                            match register_self_device(
                                &state.http,
                                &server_url,
                                &token,
                                &net_id,
                                &device_name,
                                &public_key,
                            )
                            .await
                            {
                                Ok((device_id, virtual_ip, approval_status)) => {
                                    let _ = state
                                        .http
                                        .post(&create_url)
                                        .bearer_auth(&token)
                                        .json(&json!({
                                            "name": args.room_name.trim(),
                                            "cidr": args.cidr.trim(),
                                            "room_mode": room_mode,
                                            "room_pin": args.room_pin,
                                            "host_device_id": device_id,
                                        }))
                                        .send()
                                        .await;
                                    {
                                        let mut rt = state.rt.write().await;
                                        rt.role = "host".to_string();
                                        rt.room_code = room_code.clone();
                                        rt.room_mode = room_mode.to_string();
                                        rt.room_version = room_version;
                                        rt.room_has_pin = has_pin;
                                        rt.allow_multi_subnet = allow_multi_subnet;
                                        rt.config.network_id = net_id.clone();
                                        rt.config.device_id = device_id.clone();
                                        rt.virtual_ip = virtual_ip.clone();
                                        rt.log(format!(
                                            "CLI 自动开房成功（{}）| 房间号={} | 模式={} | 虚拟IP={}",
                                            if reused { "复用已有房间" } else { "新建房间" },
                                            room_code,
                                            room_mode,
                                            virtual_ip
                                        ));
                                        rt.sync_and_save();
                                    }
                                    if approval_status == "approved" {
                                        let _ = start_connection_inner(&state.rt).await;
                                    }
                                    println!("========================================================");
                                    println!(
                                        "自动开房成功（{}）",
                                        if reused { "复用已有房间" } else { "新建房间" }
                                    );
                                    println!("房间号:   {}", room_code);
                                    println!("房间模式: {}", room_mode);
                                    println!("虚拟 IP:  {}", virtual_ip);
                                    println!("房间密码: {}", if has_pin { "已设置" } else { "无" });
                                    println!("审批状态: {}", approval_status);
                                    println!("========================================================");
                                }
                                Err(e) => tracing::error!("CLI 自动开房注册设备失败: {}", e),
                            }
                        }
                    }
                }
                Ok(resp) => {
                    let txt = resp.text().await.unwrap_or_default();
                    tracing::error!("CLI 自动开房失败: {}", txt);
                }
                Err(e) => tracing::error!("CLI 自动开房请求失败: {}", e),
            }
        }
    }

    let cpw = state.rt.read().await.persisted.console_password.clone();
    if cpw.is_empty() {
        tracing::warn!("未设置控制台密码！任何能访问 http://{} 的人均可直接打开控制台，建议登录后尽快设置", addr);
    } else {
        info!("控制台访问密码: {}", cpw);
    }
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

async fn health() -> impl IntoResponse {
    Json(json!({ "status": "ok", "service": "molian-client" }))
}

async fn public_ui_state(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    let rt = state.rt.read().await;
    let has_console_password = !rt.persisted.console_password.is_empty();
    let authed = if !has_console_password {
        true
    } else {
        extract_ui_cookie(&headers)
            .map(|sid| rt.ui_sessions.contains(&sid))
            .unwrap_or(false)
    };
    let account_logged_in = rt.persisted.user.is_some() && !rt.config.token.is_empty();
    Json(json!({
        "authenticated": authed,
        "has_console_password": has_console_password,
        "has_saved_account": account_logged_in,
        "account_logged_in": account_logged_in,
        "server_url": rt.config.server_url,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
    }))
}

#[derive(Deserialize)]
struct UnlockReq {
    password: String,
}

async fn unlock_console(
    State(state): State<AppState>,
    Json(req): Json<UnlockReq>,
) -> Result<Response, ApiErr> {
    let sid = uuid_like_token();
    {
        let mut rt = state.rt.write().await;
        if !rt.persisted.console_password.is_empty()
            && req.password != rt.persisted.console_password
        {
            return Err(api_err(StatusCode::UNAUTHORIZED, "控制台密码错误"));
        }
        rt.ui_sessions.insert(sid.clone());
    }
    let mut resp = Json(json!({ "ok": true })).into_response();
    resp.headers_mut()
        .insert(header::SET_COOKIE, make_cookie_header(&sid, 86400 * 7));
    Ok(resp)
}

#[derive(Deserialize)]
struct SetConsolePasswordReq {
    console_password: String,
}

async fn set_console_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SetConsolePasswordReq>,
) -> Result<Response, ApiErr> {
    require_ui_auth(&state, &headers).await?;
    let next_pw = req.console_password.trim().to_string();
    let sid = uuid_like_token();
    {
        let mut rt = state.rt.write().await;
        rt.persisted.console_password = next_pw.clone();
        if next_pw.is_empty() {
            rt.ui_sessions.clear();
            rt.log("警告：已清除控制台密码，当前可免密访问面板");
        } else {
            rt.ui_sessions.insert(sid.clone());
            rt.log("已更新独立控制台访问密码");
            info!("控制台访问密码已更新为: {}", next_pw);
        }
        rt.sync_and_save();
    }
    let mut resp = Json(json!({
        "ok": true,
        "has_console_password": !next_pw.is_empty(),
    }))
    .into_response();
    if !next_pw.is_empty() {
        resp.headers_mut()
            .insert(header::SET_COOKIE, make_cookie_header(&sid, 86400 * 7));
    }
    Ok(resp)
}

async fn get_status(State(state): State<AppState>, headers: HeaderMap) -> Result<impl IntoResponse, ApiErr> {
    let _sid = require_ui_auth(&state, &headers).await?;
    let rt = state.rt.read().await;
    let tun_active = rt.nic.as_ref().map(|n| n.is_active()).unwrap_or(false);
    let logged_in = rt.persisted.user.is_some() && !rt.config.token.is_empty();
    Ok(Json(json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "logged_in": logged_in,
        "has_console_password": !rt.persisted.console_password.is_empty(),
        "user": rt.persisted.user,
        "role": rt.role,
        "room_code": rt.room_code,
        "room_mode": rt.room_mode,
        "room_has_pin": rt.room_has_pin,
        "allow_multi_subnet": rt.allow_multi_subnet,
        "unattended_enabled": rt.persisted.unattended_enabled,
        "unattended_role": rt.persisted.unattended_role,
        "unattended_room_code": rt.persisted.unattended_room_code,
        "connected": rt.connected,
        "status_text": rt.status_text,
        "server_mode": rt.server_mode,
        "virtual_ip": rt.virtual_ip,
        "tun_active": tun_active,
        "tun_error": rt.tun_error,
        "forward_statuses": rt.forward_statuses,
        "nat_type": rt.nat_type,
        "relay_available": rt.relay_available,
        "public_key": rt.public_key,
        "config": rt.config,
        "networks": rt.networks,
        "peers": rt.peers,
    })))
}

#[derive(Deserialize)]
struct LoginPayload {
    account: String,
    password: String,
    server_url: Option<String>,
    stun_addr: Option<String>,
}

async fn fetch_server_networks(
    http: &reqwest::Client,
    server_base: &str,
    token: &str,
) -> Result<Vec<NetworkItem>, String> {
    let url = format!("{}/api/networks", server_base.trim_end_matches('/'));
    let resp = http
        .get(&url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| format!("无法连接服务端获取房间列表: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("获取房间列表失败 ({})", resp.status()));
    }
    resp.json::<Vec<NetworkItem>>()
        .await
        .map_err(|e| format!("解析房间列表失败: {}", e))
}

static CLIENT_UI_PORT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();

async fn register_self_device(
    http: &reqwest::Client,
    server_base: &str,
    token: &str,
    network_id: &str,
    device_name: &str,
    public_key: &str,
) -> Result<(String, String, String), String> {
    let url = format!("{}/api/devices", server_base.trim_end_matches('/'));
    let ui_port = CLIENT_UI_PORT.get().copied().unwrap_or(28680);
    let body = json!({
        "network_id": network_id,
        "name": device_name,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "public_key": public_key,
        "machine_id": crate::config_store::current_machine_id(),
        "ui_port": ui_port,
    });
    let resp = http
        .post(&url)
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("绑定本机设备失败: {}", e))?;
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("解析设备响应失败: {}", e))?;
    if let Some(err) = val.get("error").and_then(|v| v.as_str()) {
        return Err(err.to_string());
    }
    let id = val
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "服务端未返回设备 ID".to_string())?
        .to_string();
    let vip = val
        .get("virtual_ip")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let status = val
        .get("approval_status")
        .and_then(|v| v.as_str())
        .unwrap_or("pending")
        .to_string();
    Ok((id, vip, status))
}

async fn proxy_login(
    State(state): State<AppState>,
    Json(req): Json<LoginPayload>,
) -> Result<Response, ApiErr> {
    let (server_url, mut stun_addr) = {
        let rt = state.rt.read().await;
        let s_url = req
            .server_url
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| rt.config.server_url.clone())
            .trim()
            .trim_end_matches('/')
            .to_string();
        let st = req
            .stun_addr
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| rt.config.stun_addr.clone());
        (s_url, st)
    };

    let info_url = format!("{}/api/public/info", server_url);
    let mut server_mode = String::new();
    if let Ok(resp) = state.http.get(&info_url).send().await {
        if let Ok(info) = resp.json::<serde_json::Value>().await {
            if let Some(m) = info.get("server_mode").and_then(|v| v.as_str()) {
                server_mode = m.to_string();
            }
            if stun_addr.is_empty() {
                if let (Some(h), Some(p)) = (
                    info.get("stun_host").and_then(|v| v.as_str()),
                    info.get("stun_port").and_then(|v| v.as_u64()),
                ) {
                    if !h.is_empty() {
                        stun_addr = format!("{}:{}", h, p);
                    }
                }
            }
        }
    }

    let login_url = format!("{}/api/auth/login", server_url);
    let resp = state
        .http
        .post(&login_url)
        .json(&json!({ "account": req.account.trim(), "password": req.password }))
        .send()
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, format!("无法连接服务端 {}: {}", server_url, e)))?;

    let status = resp.status();
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, format!("响应解析失败: {}", e)))?;
    if !status.is_success() {
        let msg = val.get("error").and_then(|v| v.as_str()).unwrap_or("登录失败，请检查账号或密码");
        return Err(api_err(StatusCode::UNAUTHORIZED, msg));
    }

    let token = val
        .get("token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| api_err(StatusCode::BAD_GATEWAY, "服务端未返回 token"))?
        .to_string();
    let user: SavedUser = val
        .get("user")
        .ok_or_else(|| api_err(StatusCode::BAD_GATEWAY, "服务端未返回用户信息"))
        .and_then(|v| {
            serde_json::from_value(v.clone())
                .map_err(|_| api_err(StatusCode::BAD_GATEWAY, "用户信息格式异常"))
        })?;

    {
        let rt = state.rt.read().await;
        if rt.connected {
            if let Some(ref bound) = rt.persisted.user {
                if bound.id != user.id {
                    return Err(api_err(
                        StatusCode::FORBIDDEN,
                        "当前客户端正在运行其他账号的组网，请先用原账号登录解锁",
                    ));
                }
            }
        }
    }

    let networks = fetch_server_networks(&state.http, &server_url, &token)
        .await
        .unwrap_or_default();

    let sid = uuid_like_token();
    {
        let mut rt = state.rt.write().await;
        rt.config.server_url = server_url;
        rt.config.stun_addr = stun_addr;
        rt.config.token = token;
        rt.persisted.user = Some(user.clone());
        rt.server_mode = server_mode;
        let net_count = networks.len();
        rt.networks = networks;
        rt.ui_sessions.insert(sid.clone());
        rt.log(format!("账号 {} 已登录控制台（发现 {} 个房主在线的房间）", user.username, net_count));
        rt.sync_and_save();
    }

    let mut resp = Json(json!({ "ok": true, "user": user })).into_response();
    resp.headers_mut()
        .insert(header::SET_COOKIE, make_cookie_header(&sid, 86400 * 7));
    Ok(resp)
}

fn uuid_like_token() -> String {
    use rand::RngCore;
    let mut b = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut b);
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let mut rt = state.rt.write().await;
    if let Some(sid) = extract_ui_cookie(&headers) {
        rt.ui_sessions.remove(&sid);
    }
    rt.connected = false;
    rt.stop_forwarders();
    if let Some(task) = rt.sig_task.take() {
        task.abort();
    }
    if let Some(mut nic) = rt.nic.take() {
        nic.close();
    }
    rt.role = "none".to_string();
    rt.room_code.clear();
    rt.room_has_pin = false;
    rt.tun_error = None;
    rt.config.token.clear();
    rt.config.network_id.clear();
    rt.config.device_id.clear();
    rt.persisted.user = None;
    rt.virtual_ip.clear();
    rt.networks.clear();
    rt.peers.clear();
    rt.status_text = "未接入房间".to_string();
    rt.log("已退出登录并清除本地会话");
    rt.sync_and_save();

    let mut resp = Json(json!({ "ok": true })).into_response();
    resp.headers_mut()
        .insert(header::SET_COOKIE, make_cookie_header("", 0));
    resp
}

async fn fetch_networks(State(state): State<AppState>, headers: HeaderMap) -> Result<impl IntoResponse, ApiErr> {
    let _sid = require_ui_auth(&state, &headers).await?;
    let (server_url, token) = {
        let rt = state.rt.read().await;
        (rt.config.server_url.clone(), rt.config.token.clone())
    };
    let nets = fetch_server_networks(&state.http, &server_url, &token)
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e))?;
    state.rt.write().await.networks = nets.clone();
    Ok(Json(nets))
}

#[derive(Deserialize)]
struct CreateRoomReq {
    name: String,
    cidr: Option<String>,
    room_mode: Option<String>,
    room_pin: Option<String>,
}

async fn create_room(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateRoomReq>,
) -> Result<impl IntoResponse, ApiErr> {
    let _sid = require_ui_auth(&state, &headers).await?;
    let (server_url, token, device_name, public_key) = {
        let rt = state.rt.read().await;
        (
            rt.config.server_url.clone(),
            rt.config.token.clone(),
            rt.config.device_name.clone(),
            rt.public_key.clone(),
        )
    };
    if req.name.trim().is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "请填写房间/服务名称"));
    }
    let room_mode = match req.room_mode.as_deref().unwrap_or("port_forward") {
        "subnet" => "subnet",
        _ => "port_forward",
    };

    let url = format!("{}/api/networks", server_url);
    let resp = state
        .http
        .post(&url)
        .bearer_auth(&token)
        .json(&json!({
            "name": req.name.trim(),
            "cidr": req.cidr.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "10.144.0.0/24".to_string()),
            "room_mode": room_mode,
            "room_pin": req.room_pin,
            "require_approval": false,
        }))
        .send()
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, format!("创建房间失败: {}", e)))?;

    let st = resp.status();
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    if !st.is_success() {
        let msg = val.get("error").and_then(|v| v.as_str()).unwrap_or("创建房间失败");
        return Err(api_err(StatusCode::BAD_REQUEST, msg));
    }

    let net_id = val.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let room_code = val.get("room_code").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let has_pin = val.get("has_pin").and_then(|v| v.as_bool()).unwrap_or(false);
    let allow_multi_subnet = val.get("allow_multi_subnet").and_then(|v| v.as_bool()).unwrap_or(false);

    let (device_id, virtual_ip, approval_status) = register_self_device(
        &state.http,
        &server_url,
        &token,
        &net_id,
        &device_name,
        &public_key,
    )
    .await
    .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e))?;

    // 回写 host_device_id 便于服务端准确判断房主在线状态（保留 room_pin 避免旧版服务端覆盖清空）
    let _ = state
        .http
        .post(&url)
        .bearer_auth(&token)
        .json(&json!({
            "name": req.name.trim(),
            "room_mode": room_mode,
            "room_pin": req.room_pin,
            "host_device_id": device_id,
        }))
        .send()
        .await;

    let nets = fetch_server_networks(&state.http, &server_url, &token)
        .await
        .unwrap_or_default();

    {
        let mut rt = state.rt.write().await;
        rt.role = "host".to_string();
        rt.room_code = room_code.clone();
        rt.room_mode = room_mode.to_string();
        rt.room_has_pin = has_pin;
        rt.allow_multi_subnet = allow_multi_subnet;
        rt.last_ui_activity = std::time::Instant::now();
        rt.config.network_id = net_id.clone();
        rt.config.device_id = device_id.clone();
        rt.virtual_ip = virtual_ip.clone();
        if rt.persisted.unattended_enabled {
            rt.persisted.unattended_role = "host".to_string();
            rt.persisted.unattended_room_name = req.name.trim().to_string();
            rt.persisted.unattended_room_code = room_code.clone();
            rt.persisted.unattended_network_id = net_id.clone();
            rt.persisted.unattended_room_mode = room_mode.to_string();
        }
        rt.networks = nets;
        rt.log(format!(
            "已开启服务（房主模式 / {}）| 房间号={} | 虚拟IP={} | 密码={}",
            room_mode,
            room_code,
            virtual_ip,
            if has_pin { "已设置" } else { "无" }
        ));
        rt.sync_and_save();
    }

    if approval_status == "approved" {
        let _ = start_connection_inner(&state.rt).await;
    }

    Ok(Json(json!({
        "ok": true,
        "role": "host",
        "room_mode": room_mode,
        "network_id": net_id,
        "room_code": room_code,
        "has_pin": has_pin,
        "virtual_ip": virtual_ip,
    })))
}

#[derive(Deserialize)]
struct JoinRoomReq {
    room_code: Option<String>,
    room_pin: Option<String>,
    network_id: Option<String>,
}

async fn join_room(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<JoinRoomReq>,
) -> Result<impl IntoResponse, ApiErr> {
    let _sid = require_ui_auth(&state, &headers).await?;
    let (server_url, token, device_name, public_key) = {
        let rt = state.rt.read().await;
        (
            rt.config.server_url.clone(),
            rt.config.token.clone(),
            rt.config.device_name.clone(),
            rt.public_key.clone(),
        )
    };

    let (net_id, room_code, room_mode, has_pin) =
        if let Some(ref code) = req.room_code.as_ref().filter(|s| !s.trim().is_empty()) {
            let url = format!("{}/api/rooms/join", server_url);
            let resp = state
                .http
                .post(&url)
                .bearer_auth(&token)
                .json(&json!({ "room_code": code.trim(), "room_pin": req.room_pin }))
                .send()
                .await
                .map_err(|e| api_err(StatusCode::BAD_GATEWAY, format!("加入房间失败: {}", e)))?;
            let st = resp.status();
            let val: serde_json::Value = resp
                .json()
                .await
                .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
            if !st.is_success() {
                let msg = val.get("error").and_then(|v| v.as_str()).unwrap_or("加入房间失败");
                return Err(api_err(StatusCode::FORBIDDEN, msg));
            }
            (
                val.get("network_id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                val.get("room_code").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                val.get("room_mode").and_then(|v| v.as_str()).unwrap_or("port_forward").to_string(),
                req.room_pin.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false),
            )
        } else if let Some(ref nid) = req.network_id.as_ref().filter(|s| !s.trim().is_empty()) {
            let nets = fetch_server_networks(&state.http, &server_url, &token)
                .await
                .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e))?;
            let found = nets
                .iter()
                .find(|n| n.id == nid.trim())
                .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "该房间房主当前不在线或不存在"))?;
            (
                found.id.clone(),
                found.room_code.clone(),
                if found.room_mode.is_empty() { "port_forward".to_string() } else { found.room_mode.clone() },
                found.has_pin,
            )
        } else {
            return Err(api_err(StatusCode::BAD_REQUEST, "请输入 8 位数字房间号或选择在线房间"));
        };

    let (device_id, virtual_ip, approval_status) = register_self_device(
        &state.http,
        &server_url,
        &token,
        &net_id,
        &device_name,
        &public_key,
    )
    .await
    .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e))?;

    {
        let mut rt = state.rt.write().await;
        rt.role = "member".to_string();
        rt.room_code = room_code.clone();
        rt.room_mode = room_mode.clone();
        rt.room_has_pin = has_pin;
        rt.last_ui_activity = std::time::Instant::now();
        rt.config.network_id = net_id.clone();
        rt.config.device_id = device_id.clone();
        rt.virtual_ip = virtual_ip.clone();
        if let Some(ref raw_pin) = req.room_pin {
            rt.persisted.unattended_room_pin = raw_pin.trim().to_string();
        } else {
            rt.persisted.unattended_room_pin.clear();
        }
        if rt.persisted.unattended_enabled {
            rt.persisted.unattended_role = "member".to_string();
            rt.persisted.unattended_room_code = room_code.clone();
            rt.persisted.unattended_network_id = net_id.clone();
            rt.persisted.unattended_room_mode = room_mode.clone();
        }
        rt.log(format!(
            "已加入房间 {} (模式={}) | 虚拟IP={} ({})",
            room_code, room_mode, virtual_ip, approval_status
        ));
        rt.sync_and_save();
    }

    if approval_status == "approved" {
        let _ = start_connection_inner(&state.rt).await;
    }

    Ok(Json(json!({
        "ok": true,
        "role": "member",
        "room_mode": room_mode,
        "network_id": net_id,
        "room_code": room_code,
        "virtual_ip": virtual_ip,
        "approval_status": approval_status,
    })))
}

async fn leave_room(State(state): State<AppState>, headers: HeaderMap) -> Result<impl IntoResponse, ApiErr> {
    let _sid = require_ui_auth(&state, &headers).await?;
    let host_close_info = {
        let rt = state.rt.read().await;
        if rt.role == "host" && !rt.config.network_id.is_empty() && !rt.config.token.is_empty() {
            Some((
                rt.config.server_url.clone(),
                rt.config.token.clone(),
                rt.config.network_id.clone(),
            ))
        } else {
            None
        }
    };
    if let Some((server_url, token, network_id)) = host_close_info {
        let url = format!("{}/api/rooms/close", server_url.trim_end_matches('/'));
        let _ = state
            .http
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({ "network_id": network_id }))
            .send()
            .await;
    }
    let mut rt = state.rt.write().await;
    rt.connected = false;
    rt.p2p_forward_tx = None;
    rt.stop_forwarders();
    if let Some(task) = rt.sig_task.take() {
        task.abort();
    }
    if let Some(mut nic) = rt.nic.take() {
        nic.close();
    }
    rt.role = "none".to_string();
    rt.room_code.clear();
    rt.room_version = 0;
    rt.room_has_pin = false;
    rt.allow_multi_subnet = false;
    rt.tun_error = None;
    rt.persisted.unattended_enabled = false;
    rt.last_ui_activity = std::time::Instant::now();
    rt.peers.clear();
    rt.status_text = "未接入房间".to_string();
    rt.log("已断开并返回大厅（已自动关闭自动重连）");
    rt.sync_and_save();
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct UpdatePinReq {
    room_pin: Option<String>,
}

async fn update_room_pin(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<UpdatePinReq>,
) -> Result<impl IntoResponse, ApiErr> {
    let _sid = require_ui_auth(&state, &headers).await?;
    let (role, server_url, token, net_id) = {
        let rt = state.rt.read().await;
        (rt.role.clone(), rt.config.server_url.clone(), rt.config.token.clone(), rt.config.network_id.clone())
    };
    if role != "host" {
        return Err(api_err(StatusCode::FORBIDDEN, "仅创建服务的房主可修改房间密码"));
    }
    let url = format!("{}/api/networks/{}/room", server_url, net_id);
    let resp = state
        .http
        .patch(&url)
        .bearer_auth(&token)
        .json(&json!({ "room_pin": req.room_pin }))
        .send()
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    let st = resp.status();
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    if !st.is_success() {
        let msg = val.get("error").and_then(|v| v.as_str()).unwrap_or("修改密码失败");
        return Err(api_err(StatusCode::BAD_REQUEST, msg));
    }
    let has_pin = val.get("has_pin").and_then(|v| v.as_bool()).unwrap_or(false);
    state.rt.write().await.room_has_pin = has_pin;
    Ok(Json(json!({ "ok": true, "has_pin": has_pin })))
}

async fn update_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(cfg): Json<ClientConfigState>,
) -> Result<impl IntoResponse, ApiErr> {
    let _sid = require_ui_auth(&state, &headers).await?;
    let (role, room_mode, server_url, token, device_id, routes_changed) = {
        let mut rt = state.rt.write().await;
        let routes_changed = cfg.subnet_routes != rt.config.subnet_routes;
        if routes_changed && rt.role != "host" {
            return Err(api_err(StatusCode::FORBIDDEN, "仅创建服务的房主可申报子网路由"));
        }
        if routes_changed && !rt.allow_multi_subnet {
            return Err(api_err(StatusCode::FORBIDDEN, "服务端未为该房间开启多子网申报权限"));
        }
        if routes_changed && rt.room_mode != "subnet" {
            return Err(api_err(StatusCode::BAD_REQUEST, "当前房间为端口映射模式，不支持同时申报子网"));
        }
        rt.last_ui_activity = std::time::Instant::now();
        let url = cfg.server_url.clone();
        let stun = cfg.stun_addr.clone();
        rt.config = cfg;
        rt.log(format!("已保存配置 | 信令={} | STUN={}", url, stun));
        rt.sync_and_save();
        (
            rt.role.clone(),
            rt.room_mode.clone(),
            rt.config.server_url.clone(),
            rt.config.token.clone(),
            rt.config.device_id.clone(),
            routes_changed,
        )
    };

    if room_mode == "subnet" && role == "host" && routes_changed {
        let routes = state.rt.read().await.config.subnet_routes.clone();
        if !device_id.is_empty() && !token.is_empty() {
            match sync_subnet_routes_to_server(&state.http, &server_url, &token, &device_id, &routes).await {
                Ok(()) => {
                    state.rt.write().await.log(format!("已同步 {} 条子网路由到服务端", routes.len()));
                }
                Err(e) => {
                    state.rt.write().await.log(format!("子网路由同步失败: {}", e));
                    return Err(api_err(StatusCode::BAD_GATEWAY, e));
                }
            }
        }
        ensure_tun_open(&state.rt).await;
    }

    if room_mode == "port_forward" {
        restart_forwarders(&state.rt).await;
    }

    let rt = state.rt.read().await;
    Ok(Json(json!({
        "ok": true,
        "tun_active": rt.nic.as_ref().map(|n| n.is_active()).unwrap_or(false),
        "tun_error": rt.tun_error,
        "forward_statuses": rt.forward_statuses,
    })))
}

async fn connect(State(state): State<AppState>, headers: HeaderMap) -> Result<impl IntoResponse, ApiErr> {
    let _sid = require_ui_auth(&state, &headers).await?;
    start_connection_inner(&state.rt)
        .await
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e))?;
    Ok(Json(json!({ "ok": true })))
}

async fn disconnect(State(state): State<AppState>, headers: HeaderMap) -> Result<impl IntoResponse, ApiErr> {
    let _sid = require_ui_auth(&state, &headers).await?;
    let mut rt = state.rt.write().await;
    rt.connected = false;
    rt.stop_forwarders();
    if let Some(task) = rt.sig_task.take() {
        task.abort();
    }
    if let Some(mut nic) = rt.nic.take() {
        nic.close();
    }
    rt.status_text = "已断开".to_string();
    rt.peers.clear();
    rt.log("已断开虚拟组网连接");
    Ok(Json(json!({ "ok": true })))
}

async fn get_logs(State(state): State<AppState>, headers: HeaderMap) -> Result<impl IntoResponse, ApiErr> {
    let _sid = require_ui_auth(&state, &headers).await?;
    let rt = state.rt.read().await;
    Ok(Json(json!({ "logs": rt.logs })))
}

#[derive(Deserialize)]
struct UnattendedReq {
    enabled: bool,
}

async fn set_unattended(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<UnattendedReq>,
) -> Result<impl IntoResponse, ApiErr> {
    let _sid = require_ui_auth(&state, &headers).await?;
    let mut rt = state.rt.write().await;
    rt.last_ui_activity = std::time::Instant::now();
    rt.persisted.unattended_enabled = req.enabled;
    if req.enabled && rt.role != "none" {
        rt.persisted.unattended_role = rt.role.clone();
        rt.persisted.unattended_room_code = rt.room_code.clone();
        rt.persisted.unattended_network_id = rt.config.network_id.clone();
        rt.persisted.unattended_room_mode = rt.room_mode.clone();
        if rt.persisted.unattended_room_name.is_empty() {
            rt.persisted.unattended_room_name = "我的墨连服务".to_string();
        }
    }
    let msg = if req.enabled {
        format!(
            "已开启自动重连模式 (角色={} / 房间={})",
            rt.persisted.unattended_role, rt.persisted.unattended_room_code
        )
    } else {
        "已关闭自动重连模式".to_string()
    };
    rt.log(msg);
    rt.sync_and_save();
    Ok(Json(json!({
        "ok": true,
        "unattended_enabled": rt.persisted.unattended_enabled,
        "unattended_role": rt.persisted.unattended_role,
    })))
}

fn urlencoding_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// 无人值守守护循环：
/// - 房主：客户端启动后立即自动开房并连接；
/// - 房客：客户端启动后立即执行第一次连接尝试；若房主暂时离线则每 10 秒重试；
///   用户主动在 Web 端点击「断开并返回大厅」会自动关闭无人值守，不会擅自重连。
async fn run_unattended_watcher(rt_arc: Arc<RwLock<RuntimeState>>, http: reqwest::Client) {
    // 1. 启动即时检查房主无人值守
    let boot = {
        let rt = rt_arc.read().await;
        if rt.persisted.unattended_enabled
            && rt.persisted.unattended_role == "host"
            && !rt.config.token.is_empty()
            && !rt.config.network_id.is_empty()
            && !rt.config.device_id.is_empty()
        {
            Some((
                rt.persisted.unattended_room_code.clone(),
                rt.persisted.unattended_room_mode.clone(),
            ))
        } else {
            None
        }
    };
    if let Some((code, mode)) = boot {
        {
            let mut rt = rt_arc.write().await;
            rt.role = "host".to_string();
            rt.room_code = code.clone();
            rt.room_mode = if mode.is_empty() { "port_forward".to_string() } else { mode };
            rt.log(format!("自动重连：启动自动恢复房主服务 (房间号 {})", code));
        }
        let _ = start_connection_inner(&rt_arc).await;
        return;
    }

    // 2. 房客启动立即执行首次尝试，之后每 10 秒重试（主动离开房间会关闭无人值守）
    let mut first_run = true;
    loop {
        if !first_run {
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        }
        first_run = false;

        let maybe_target = {
            let rt = rt_arc.read().await;
            if !rt.persisted.unattended_enabled
                || rt.persisted.unattended_role != "member"
                || rt.connected
                || rt.config.token.is_empty()
                || rt.persisted.unattended_room_code.is_empty()
            {
                None
            } else {
                Some((
                    rt.config.server_url.clone(),
                    rt.config.token.clone(),
                    rt.config.device_name.clone(),
                    rt.public_key.clone(),
                    rt.persisted.unattended_room_code.clone(),
                    rt.persisted.unattended_room_mode.clone(),
                    rt.persisted.unattended_room_pin.clone(),
                ))
            }
        };

        let Some((server_url, token, device_name, public_key, room_code, saved_mode, saved_pin)) = maybe_target else {
            continue;
        };

        // 先通过服务端一致性检测接口检查房间在线状态、最后断线原因、模式与密码一致性
        let status_url = format!(
            "{}/api/rooms/status?room_code={}&room_mode={}&pin={}",
            server_url.trim_end_matches('/'),
            room_code,
            saved_mode,
            urlencoding_simple(&saved_pin)
        );
        if let Ok(sresp) = http.get(&status_url).send().await {
            if let Ok(sval) = sresp.json::<serde_json::Value>().await {
                let exists = sval.get("exists").and_then(|v| v.as_bool()).unwrap_or(false);
                if !exists {
                    continue;
                }
                let mode_match = sval.get("mode_match").and_then(|v| v.as_bool()).unwrap_or(true);
                let pin_match = sval.get("pin_match").and_then(|v| v.as_bool()).unwrap_or(true);
                if !mode_match || !pin_match {
                    let mut rt = rt_arc.write().await;
                    rt.persisted.unattended_enabled = false;
                    let reason = if !mode_match && !pin_match {
                        "房间类型和密码均已变更"
                    } else if !mode_match {
                        "房间类型已变更"
                    } else {
                        "房间密码已变更"
                    };
                    rt.status_text = format!("自动重连已停止：{}", reason);
                    rt.log(format!("自动重连已停止：{}，请重新确认后手动加入房间 {}", reason, room_code));
                    rt.sync_and_save();
                    continue;
                }
                let host_online = sval.get("host_online").and_then(|v| v.as_bool()).unwrap_or(false);
                if !host_online {
                    continue;
                }
            }
        }

        let join_url = format!("{}/api/rooms/join", server_url.trim_end_matches('/'));
        let Ok(resp) = http
            .post(&join_url)
            .bearer_auth(&token)
            .json(&json!({ "room_code": room_code, "room_pin": if saved_pin.is_empty() { serde_json::Value::Null } else { json!(saved_pin) } }))
            .send()
            .await
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(val) = resp.json::<serde_json::Value>().await else {
            continue;
        };
        let net_id = val.get("network_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let mode = val.get("room_mode").and_then(|v| v.as_str()).unwrap_or("port_forward").to_string();
        let ver = val.get("room_version").and_then(|v| v.as_u64()).unwrap_or(0);
        if net_id.is_empty() {
            continue;
        }
        if let Ok((device_id, virtual_ip, status)) =
            register_self_device(&http, &server_url, &token, &net_id, &device_name, &public_key).await
        {
            let mut rt = rt_arc.write().await;
            if rt.connected || !rt.persisted.unattended_enabled {
                continue;
            }
            rt.role = "member".to_string();
            rt.room_code = room_code.clone();
            rt.room_mode = mode;
            rt.room_version = ver;
            rt.config.network_id = net_id;
            rt.config.device_id = device_id;
            rt.virtual_ip = virtual_ip;
            rt.log(format!("自动重连：已自动重连房间 {} ({})", room_code, status));
            rt.sync_and_save();
            drop(rt);
            if status == "approved" {
                let _ = start_connection_inner(&rt_arc).await;
            }
        }
    }
}
