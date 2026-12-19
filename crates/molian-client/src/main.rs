mod service;
mod signaling_client;
mod ui;

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use axum::{
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post, put},
    Json, Router,
};
use chrono::Utc;
use clap::{Parser, Subcommand};
use molian_crypto::IdentityKeypair;
use molian_proto::{NatType, TransportKind, TunnelPreference};
use molian_tun::{TunConfig, VirtualNic};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::RwLock;
use tokio::task::JoinHandle;
use tower_http::cors::CorsLayer;
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::service::handle_service_command;
use crate::signaling_client::run_signaling_loop;
use crate::ui::static_handler;

#[derive(Debug, Clone, Parser)]
#[command(name = "molian-client", about = "墨连 (MoLian) P2P 虚拟组网客户端")]
pub struct Args {
    #[command(subcommand)]
    pub command: Option<ClientCommand>,

    /// 本地 Web 管理面板监听地址（默认仅本机；若开放给局域网访问请配合 --ui-password）
    #[arg(long, env = "MOLIAN_UI_LISTEN", default_value = "127.0.0.1:28680", global = true)]
    pub ui_listen: String,

    /// 墨连信令服务端地址
    #[arg(long, env = "MOLIAN_SERVER", default_value = "https://natrce.moyefu.cn", global = true)]
    pub server: String,

    /// STUN/打洞 UDP 服务器地址（双域名部署时填 stun.moyefu.cn:3478；留空自动使用信令域名同源:3478）
    #[arg(long, env = "MOLIAN_STUN", default_value = "stun.moyefu.cn:3478", global = true)]
    pub stun: String,

    /// 局域网访问面板密码（开放非 127.0.0.1 监听时强烈建议设置）
    #[arg(long, env = "MOLIAN_UI_PASSWORD", global = true)]
    pub ui_password: Option<String>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum ClientCommand {
    /// 安装为系统服务并启动
    Install,
    /// 卸载系统服务
    Uninstall,
    /// 启动系统服务
    Start,
    /// 停止系统服务
    Stop,
    /// 重启系统服务
    Restart,
    /// 查看系统服务运行状态
    Status,
    /// 前台运行客户端（默认行为）
    Run,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortForwardRule {
    pub name: String,
    pub protocol: String,
    pub local_port: u16,
    pub remote_vip: String,
    pub remote_port: u16,
    pub enabled: bool,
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
    pub config: ClientConfigState,
    pub public_key: String,
    pub connected: bool,
    pub status_text: String,
    pub virtual_ip: String,
    pub nat_type: NatType,
    pub relay_available: bool,
    pub peers: Vec<PeerView>,
    pub logs: Vec<String>,
    pub nic: Option<VirtualNic>,
    pub sig_task: Option<JoinHandle<()>>,
}

impl RuntimeState {
    pub fn log(&mut self, msg: impl Into<String>) {
        let line = format!("[{}] {}", Utc::now().format("%H:%M:%S"), msg.into());
        self.logs.push(line);
        if self.logs.len() > 200 {
            self.logs.remove(0);
        }
    }
}

#[derive(Clone)]
struct AppState {
    rt: Arc<RwLock<RuntimeState>>,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let args = Args::parse();
    if let Some(ref cmd) = args.command {
        if !matches!(cmd, ClientCommand::Run) {
            return handle_service_command(cmd, &args);
        }
    }

    let kp = IdentityKeypair::generate();
    let public_key = kp.public_b64();

    let host_name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| format!("molian-{}", std::env::consts::OS));

    let mut rt = RuntimeState {
        config: ClientConfigState {
            server_url: args.server.clone(),
            stun_addr: args.stun.clone(),
            device_name: host_name,
            preference: TunnelPreference::Auto,
            mtu: 1400,
            network_id: String::new(),
            device_id: String::new(),
            token: String::new(),
            subnet_routes: Vec::new(),
            port_forwards: Vec::new(),
        },
        public_key,
        connected: false,
        status_text: "未连接".to_string(),
        virtual_ip: String::new(),
        nat_type: NatType::Unknown,
        relay_available: false,
        peers: Vec::new(),
        logs: Vec::new(),
        nic: None,
        sig_task: None,
    };
    rt.log(format!(
        "墨连客户端启动 | os={} arch={} | 信令={} | STUN={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        args.server,
        args.stun
    ));

    if !args.ui_listen.starts_with("127.0.0.1") && args.ui_password.is_none() {
        rt.log("警告：Web 面板正在监听非本机地址但未设置 --ui-password，建议尽快配置访问密码");
    }

    let state = AppState {
        rt: Arc::new(RwLock::new(rt)),
    };

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/status", get(get_status))
        .route("/api/config", put(update_config))
        .route("/api/connect", post(connect))
        .route("/api/disconnect", post(disconnect))
        .route("/api/logs", get(get_logs))
        .fallback(static_handler)
        .layer(CorsLayer::permissive())
        .with_state(state);

    let addr: SocketAddr = args.ui_listen.parse()?;
    info!("墨连 (MoLian) Client Web UI listening on http://{}", addr);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

async fn health() -> impl IntoResponse {
    Json(json!({ "status": "ok", "service": "molian-client" }))
}

async fn get_status(State(state): State<AppState>) -> impl IntoResponse {
    let rt = state.rt.read().await;
    Json(json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "connected": rt.connected,
        "status_text": rt.status_text,
        "virtual_ip": rt.virtual_ip,
        "nat_type": rt.nat_type,
        "relay_available": rt.relay_available,
        "public_key": rt.public_key,
        "config": rt.config,
        "peers": rt.peers,
    }))
}

async fn update_config(
    State(state): State<AppState>,
    Json(cfg): Json<ClientConfigState>,
) -> impl IntoResponse {
    let mut rt = state.rt.write().await;
    let url = cfg.server_url.clone();
    let stun = cfg.stun_addr.clone();
    rt.config = cfg;
    rt.log(format!("已更新配置 | 信令={} | STUN={}", url, stun));
    Json(json!({ "ok": true }))
}

async fn connect(
    State(state): State<AppState>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let mut rt = state.rt.write().await;
    if rt.config.token.trim().is_empty() || rt.config.device_id.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "请先在面板登录并绑定/选择已审批的设备" })),
        ));
    }
    if let Some(prev) = rt.sig_task.take() {
        prev.abort();
    }
    let nic = VirtualNic::open(TunConfig {
        mtu: rt.config.mtu,
        virtual_ip: if rt.virtual_ip.is_empty() {
            "10.144.0.2".to_string()
        } else {
            rt.virtual_ip.clone()
        },
        ..TunConfig::default()
    })
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))))?;

    rt.nic = Some(nic);
    rt.connected = true;
    rt.status_text = "正在连接信令并执行 NAT 探测...".to_string();
    let url = rt.config.server_url.clone();
    rt.log(format!("启动连接 -> {}", url));
    let rt_clone = Arc::clone(&state.rt);
    rt.sig_task = Some(tokio::spawn(run_signaling_loop(rt_clone)));
    Ok(Json(json!({ "ok": true })))
}

async fn disconnect(State(state): State<AppState>) -> impl IntoResponse {
    let mut rt = state.rt.write().await;
    rt.connected = false;
    if let Some(task) = rt.sig_task.take() {
        task.abort();
    }
    if let Some(mut nic) = rt.nic.take() {
        nic.close();
    }
    rt.status_text = "已断开".to_string();
    rt.peers.clear();
    rt.log("已断开虚拟组网连接");
    Json(json!({ "ok": true }))
}

async fn get_logs(State(state): State<AppState>) -> impl IntoResponse {
    let rt = state.rt.read().await;
    Json(json!({ "logs": rt.logs }))
}
