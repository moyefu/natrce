mod config_store;
mod service;
mod signaling_client;
mod ui;

use std::net::SocketAddr;
use std::path::PathBuf;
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
use molian_proto::{NatType, TransportKind, TunnelPreference};
use molian_tun::{TunConfig, VirtualNic};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::RwLock;
use tokio::task::JoinHandle;
use tower_http::cors::CorsLayer;
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::config_store::{
    default_config_path, load_config, save_config, PersistedClientConfig, SavedUser,
};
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

    /// 墨连信令服务端地址（若指定则覆盖本地配置文件中的地址）
    #[arg(long, env = "MOLIAN_SERVER", default_value = "https://natrce.moyefu.cn", global = true)]
    pub server: String,

    /// STUN/打洞 UDP 服务器地址（留空自动从服务端 /api/public/info 获取）
    #[arg(long, env = "MOLIAN_STUN", default_value = "", global = true)]
    pub stun: String,

    /// 本地持久化配置文件路径（默认可执行文件同目录 molian-client.json）
    #[arg(long, env = "MOLIAN_CONFIG", global = true)]
    pub config: Option<PathBuf>,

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
pub struct NetworkItem {
    pub id: String,
    pub name: String,
    pub cidr: String,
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
        self.persisted.subnet_routes = self.config.subnet_routes.clone();
        self.persisted.port_forwards = self.config.port_forwards.clone();
        let _ = save_config(&self.config_path, &self.persisted);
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

async fn start_connection_inner(rt_arc: &Arc<RwLock<RuntimeState>>) -> Result<(), String> {
    let mut rt = rt_arc.write().await;
    if rt.config.token.trim().is_empty() || rt.config.device_id.trim().is_empty() {
        return Err("请先登录账号并绑定本机设备".to_string());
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
    .map_err(|e| e.to_string())?;

    rt.nic = Some(nic);
    rt.connected = true;
    rt.status_text = "正在连接信令并执行 NAT 探测...".to_string();
    let url = rt.config.server_url.clone();
    rt.log(format!("启动连接 -> {}", url));
    let rt_clone = Arc::clone(rt_arc);
    rt.sig_task = Some(tokio::spawn(run_signaling_loop(rt_clone)));
    Ok(())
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

    let config_path = args.config.clone().unwrap_or_else(default_config_path);
    let mut persisted = load_config(&config_path);

    // 若用户显式传了 --stun 则覆盖
    if !args.stun.trim().is_empty() {
        persisted.stun_addr = args.stun.trim().to_string();
    }
    // 若配置文件里的 server_url 为空则使用 CLI 默认值
    if persisted.server_url.trim().is_empty() {
        persisted.server_url = args.server.clone();
    }
    // 如果命令行显式指定了非默认 server，则同步更新
    if args.server != "https://natrce.moyefu.cn" {
        persisted.server_url = args.server.clone();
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
    let should_auto_connect = !config.token.is_empty()
        && !config.network_id.is_empty()
        && !config.device_id.is_empty();

    let mut rt = RuntimeState {
        config_path,
        virtual_ip: persisted.virtual_ip.clone(),
        persisted,
        config,
        public_key,
        connected: false,
        status_text: "未连接".to_string(),
        server_mode: String::new(),
        nat_type: NatType::Unknown,
        relay_available: false,
        networks: Vec::new(),
        peers: Vec::new(),
        logs: Vec::new(),
        nic: None,
        sig_task: None,
    };
    rt.log(format!(
        "墨连客户端启动 | os={} arch={} | 信令={} | STUN={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        rt.config.server_url,
        if rt.config.stun_addr.is_empty() { "自动发现" } else { &rt.config.stun_addr }
    ));

    if !args.ui_listen.starts_with("127.0.0.1") && args.ui_password.is_none() {
        rt.log("警告：Web 面板正在监听非本机地址但未设置 --ui-password，建议尽快配置访问密码");
    }

    let rt_arc = Arc::new(RwLock::new(rt));
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()?;

    // 若本地已记住登录，启动即自动恢复连接
    if should_auto_connect {
        let rt_boot = Arc::clone(&rt_arc);
        tokio::spawn(async move {
            rt_boot.write().await.log("检测到已保存的登录凭证，正在自动恢复连接...");
            let _ = start_connection_inner(&rt_boot).await;
        });
    }

    let state = AppState { rt: rt_arc, http };

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/status", get(get_status))
        .route("/api/auth/login", post(proxy_login))
        .route("/api/auth/logout", post(logout))
        .route("/api/networks", get(fetch_networks))
        .route("/api/networks/select", post(select_network))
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
    let logged_in = !rt.config.token.is_empty() && rt.persisted.user.is_some();
    Json(json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "logged_in": logged_in,
        "user": rt.persisted.user,
        "connected": rt.connected,
        "status_text": rt.status_text,
        "server_mode": rt.server_mode,
        "virtual_ip": rt.virtual_ip,
        "nat_type": rt.nat_type,
        "relay_available": rt.relay_available,
        "public_key": rt.public_key,
        "config": rt.config,
        "networks": rt.networks,
        "peers": rt.peers,
    }))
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
        .map_err(|e| format!("无法连接服务端获取网络列表: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("获取网络列表失败 ({})", resp.status()));
    }
    resp.json::<Vec<NetworkItem>>()
        .await
        .map_err(|e| format!("解析网络列表失败: {}", e))
}

async fn register_self_device(
    http: &reqwest::Client,
    server_base: &str,
    token: &str,
    network_id: &str,
    device_name: &str,
    public_key: &str,
) -> Result<(String, String, String), String> {
    let url = format!("{}/api/devices", server_base.trim_end_matches('/'));
    let body = json!({
        "network_id": network_id,
        "name": device_name,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "public_key": public_key,
    });
    let resp = http
        .post(&url)
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("注册本机设备失败: {}", e))?;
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
) -> Result<impl IntoResponse, ApiErr> {
    let (server_url, mut stun_addr, device_name, public_key) = {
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
        (s_url, st, rt.config.device_name.clone(), rt.public_key.clone())
    };

    // 1. 拉取服务端公共信息（自动同步双域名 STUN 地址）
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

    // 2. 代理登录服务端
    let login_url = format!("{}/api/auth/login", server_url);
    let resp = state
        .http
        .post(&login_url)
        .json(&json!({
            "account": req.account.trim(),
            "password": req.password,
        }))
        .send()
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, format!("无法连接服务端 {}: {}", server_url, e)))?;

    let status = resp.status();
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, format!("响应解析失败: {}", e)))?;
    if !status.is_success() {
        let msg = val
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("登录失败，请检查账号或密码");
        return Err(api_err(StatusCode::UNAUTHORIZED, msg));
    }

    let token = val
        .get("token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| api_err(StatusCode::BAD_GATEWAY, "服务端未返回 token"))?
        .to_string();
    let user_val = val
        .get("user")
        .ok_or_else(|| api_err(StatusCode::BAD_GATEWAY, "服务端未返回用户信息"))?;
    let user: SavedUser = serde_json::from_value(user_val.clone())
        .map_err(|_| api_err(StatusCode::BAD_GATEWAY, "用户信息格式异常"))?;

    // 3. 获取网络列表（若为空则自动创建默认网络）
    let mut networks = fetch_server_networks(&state.http, &server_url, &token)
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e))?;

    if networks.is_empty() {
        let create_url = format!("{}/api/networks", server_url);
        let c_resp = state
            .http
            .post(&create_url)
            .bearer_auth(&token)
            .json(&json!({ "name": "我的默认网络" }))
            .send()
            .await
            .map_err(|e| api_err(StatusCode::BAD_GATEWAY, format!("创建默认网络失败: {}", e)))?;
        if c_resp.status().is_success() {
            networks = fetch_server_networks(&state.http, &server_url, &token)
                .await
                .unwrap_or_default();
        }
    }

    let target_net = networks
        .first()
        .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "当前账号下没有可用虚拟网络"))?
        .clone();

    // 4. 幂等注册/绑定本机设备
    let (device_id, virtual_ip, approval_status) = register_self_device(
        &state.http,
        &server_url,
        &token,
        &target_net.id,
        &device_name,
        &public_key,
    )
    .await
    .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e))?;

    // 5. 持久化状态
    {
        let mut rt = state.rt.write().await;
        rt.config.server_url = server_url;
        rt.config.stun_addr = stun_addr;
        rt.config.token = token;
        rt.config.network_id = target_net.id.clone();
        rt.config.device_id = device_id.clone();
        rt.persisted.user = Some(user.clone());
        rt.server_mode = server_mode;
        rt.virtual_ip = virtual_ip.clone();
        rt.networks = networks;
        rt.log(format!(
            "登录成功 ({}) | 自动绑定网络「{}」| 虚拟IP={} ({})",
            user.username, target_net.name, virtual_ip, approval_status
        ));
        rt.sync_and_save();
    }

    // 6. 若已获批，自动发起连接
    if approval_status == "approved" {
        let _ = start_connection_inner(&state.rt).await;
    }

    Ok(Json(json!({
        "ok": true,
        "user": user,
        "network_id": target_net.id,
        "device_id": device_id,
        "virtual_ip": virtual_ip,
        "approval_status": approval_status,
    })))
}

async fn logout(State(state): State<AppState>) -> impl IntoResponse {
    let mut rt = state.rt.write().await;
    rt.connected = false;
    if let Some(task) = rt.sig_task.take() {
        task.abort();
    }
    if let Some(mut nic) = rt.nic.take() {
        nic.close();
    }
    rt.config.token.clear();
    rt.config.network_id.clear();
    rt.config.device_id.clear();
    rt.persisted.user = None;
    rt.virtual_ip.clear();
    rt.networks.clear();
    rt.peers.clear();
    rt.status_text = "未连接".to_string();
    rt.log("已退出登录并清除本地凭证");
    rt.sync_and_save();
    Json(json!({ "ok": true }))
}

async fn fetch_networks(State(state): State<AppState>) -> Result<impl IntoResponse, ApiErr> {
    let (server_url, token) = {
        let rt = state.rt.read().await;
        (rt.config.server_url.clone(), rt.config.token.clone())
    };
    if token.is_empty() {
        return Err(api_err(StatusCode::UNAUTHORIZED, "尚未登录"));
    }
    let nets = fetch_server_networks(&state.http, &server_url, &token)
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e))?;
    state.rt.write().await.networks = nets.clone();
    Ok(Json(nets))
}

#[derive(Deserialize)]
struct SelectNetworkReq {
    network_id: String,
}

async fn select_network(
    State(state): State<AppState>,
    Json(req): Json<SelectNetworkReq>,
) -> Result<impl IntoResponse, ApiErr> {
    let (server_url, token, device_name, public_key) = {
        let rt = state.rt.read().await;
        (
            rt.config.server_url.clone(),
            rt.config.token.clone(),
            rt.config.device_name.clone(),
            rt.public_key.clone(),
        )
    };
    if token.is_empty() {
        return Err(api_err(StatusCode::UNAUTHORIZED, "尚未登录"));
    }
    let (device_id, virtual_ip, approval_status) = register_self_device(
        &state.http,
        &server_url,
        &token,
        req.network_id.trim(),
        &device_name,
        &public_key,
    )
    .await
    .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e))?;

    {
        let mut rt = state.rt.write().await;
        rt.config.network_id = req.network_id.trim().to_string();
        rt.config.device_id = device_id.clone();
        rt.virtual_ip = virtual_ip.clone();
        rt.log(format!(
            "已切换网络 -> {} | 虚拟IP={} ({})",
            req.network_id, virtual_ip, approval_status
        ));
        rt.sync_and_save();
    }

    if approval_status == "approved" {
        let _ = start_connection_inner(&state.rt).await;
    }

    Ok(Json(json!({
        "ok": true,
        "device_id": device_id,
        "virtual_ip": virtual_ip,
        "approval_status": approval_status,
    })))
}

async fn update_config(
    State(state): State<AppState>,
    Json(cfg): Json<ClientConfigState>,
) -> impl IntoResponse {
    let mut rt = state.rt.write().await;
    let url = cfg.server_url.clone();
    let stun = cfg.stun_addr.clone();
    rt.config = cfg;
    rt.log(format!("已保存配置 | 信令={} | STUN={}", url, stun));
    rt.sync_and_save();
    Json(json!({ "ok": true }))
}

async fn connect(State(state): State<AppState>) -> Result<impl IntoResponse, ApiErr> {
    start_connection_inner(&state.rt)
        .await
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e))?;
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
