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
use clap::Parser;
use molian_crypto::IdentityKeypair;
use molian_proto::{NatType, TransportKind, TunnelPreference};
use molian_tun::{TunConfig, VirtualNic};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::RwLock;
use tower_http::cors::CorsLayer;
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::ui::static_handler;

#[derive(Debug, Clone, Parser)]
#[command(name = "molian-client", about = "墨连 (MoLian) P2P 虚拟组网客户端")]
struct Args {
    /// 本地 Web 管理面板监听地址（默认仅本机；若开放给局域网访问请配合 --ui-password）
    #[arg(long, env = "MOLIAN_UI_LISTEN", default_value = "127.0.0.1:28680")]
    ui_listen: String,

    /// 墨连服务端地址
    #[arg(long, env = "MOLIAN_SERVER", default_value = "https://natrce.moyefu.cn")]
    server: String,

    /// 局域网访问面板密码（开放非 127.0.0.1 监听时强烈建议设置）
    #[arg(long, env = "MOLIAN_UI_PASSWORD")]
    ui_password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ClientConfigState {
    server_url: String,
    device_name: String,
    preference: TunnelPreference,
    mtu: u16,
    network_id: String,
    device_id: String,
    token: String,
    subnet_routes: Vec<String>,
    port_forwards: Vec<PortForwardRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PortForwardRule {
    name: String,
    protocol: String,
    local_port: u16,
    remote_vip: String,
    remote_port: u16,
    enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PeerView {
    device_id: String,
    name: String,
    virtual_ip: String,
    nat_type: NatType,
    transport: TransportKind,
    rtt_ms: Option<u32>,
    tx_kbps: f64,
    rx_kbps: f64,
    subnet_routes: Vec<String>,
}

struct RuntimeState {
    config: ClientConfigState,
    public_key: String,
    connected: bool,
    status_text: String,
    virtual_ip: String,
    nat_type: NatType,
    relay_available: bool,
    peers: Vec<PeerView>,
    logs: Vec<String>,
    nic: Option<VirtualNic>,
}

impl RuntimeState {
    fn log(&mut self, msg: impl Into<String>) {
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
    let kp = IdentityKeypair::generate();
    let public_key = kp.public_b64();

    let host_name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| format!("molian-{}", std::env::consts::OS));

    let mut rt = RuntimeState {
        config: ClientConfigState {
            server_url: args.server.clone(),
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
    };
    rt.log(format!(
        "墨连客户端启动 | os={} arch={} | 默认服务器={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        args.server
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
    rt.config = cfg;
    rt.log(format!("已更新配置，目标服务器：{}", url));
    Json(json!({ "ok": true }))
}

async fn connect(State(state): State<AppState>) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let mut rt = state.rt.write().await;
    if rt.config.token.trim().is_empty() || rt.config.device_id.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "请先在面板登录并绑定/选择已审批的设备" })),
        ));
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
    Ok(Json(json!({ "ok": true })))
}

async fn disconnect(State(state): State<AppState>) -> impl IntoResponse {
    let mut rt = state.rt.write().await;
    if let Some(mut nic) = rt.nic.take() {
        nic.close();
    }
    rt.connected = false;
    rt.status_text = "已断开".to_string();
    rt.log("已断开虚拟组网连接");
    Json(json!({ "ok": true }))
}

async fn get_logs(State(state): State<AppState>) -> impl IntoResponse {
    let rt = state.rt.read().await;
    Json(json!({ "logs": rt.logs }))
}
