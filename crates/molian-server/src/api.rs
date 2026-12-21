use std::sync::Arc;

use axum::{
    extract::{Path, Query, State, WebSocketUpgrade},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{delete, get, patch, post},
    Json, Router,
};
use chrono::{Duration, Utc};
use molian_proto::{ApprovalStatus, ServerMode, UserRole};
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;
use tower_http::cors::CorsLayer;

use crate::{
    auth::{hash_code, hash_password, sign_jwt, verify_jwt, verify_password, Claims, RateLimiter},
    db::{allocate_virtual_ip, generate_unique_room_code, load_settings, set_setting, write_audit, SystemSettings},
    email::send_verification_email,
    signaling::{handle_signaling_socket, SignalingHub},
    ui::static_handler,
};

#[derive(Clone)]
pub struct AppState {
    pub pool: SqlitePool,
    pub hub: Arc<SignalingHub>,
    pub limiter: Arc<RateLimiter>,
    pub jwt_secret: String,
    pub forced_mode: ServerMode,
    pub stun_host: String,
    pub stun_port: u16,
    pub setup_token: String,
}

type ApiResult<T> = Result<Json<T>, (StatusCode, Json<serde_json::Value>)>;

fn err_resp(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<serde_json::Value>) {
    (status, Json(json!({ "error": msg.into() })))
}

fn extract_claims(state: &AppState, headers: &HeaderMap) -> Result<Claims, (StatusCode, Json<serde_json::Value>)> {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let token = auth
        .strip_prefix("Bearer ")
        .or_else(|| auth.strip_prefix("bearer "))
        .unwrap_or("");
    if token.is_empty() {
        return Err(err_resp(StatusCode::UNAUTHORIZED, "缺少登录凭证"));
    }
    verify_jwt(&state.jwt_secret, token)
        .map_err(|_| err_resp(StatusCode::UNAUTHORIZED, "登录凭证无效或已过期"))
}

fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<Claims, (StatusCode, Json<serde_json::Value>)> {
    let claims = extract_claims(state, headers)?;
    if claims.user_role() != UserRole::Admin {
        return Err(err_resp(StatusCode::FORBIDDEN, "需要管理员权限"));
    }
    Ok(claims)
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/public/info", get(public_info))
        .route("/api/setup", post(setup_admin))
        .route("/api/auth/send-code", post(send_code))
        .route("/api/auth/register", post(register))
        .route("/api/auth/login", post(login))
        .route("/api/auth/me", get(me))
        .route("/api/dashboard/stats", get(dashboard_stats))
        .route("/api/admin/settings", get(get_admin_settings).put(update_admin_settings))
        .route("/api/admin/settings/test-smtp", post(test_smtp))
        .route("/api/admin/users", get(list_users))
        .route("/api/admin/rooms/{id}", delete(admin_delete_room))
        .route("/api/admin/rooms/{id}/relay", patch(admin_toggle_room_relay))
        .route("/api/admin/rooms/{id}/multi-subnet", patch(admin_toggle_room_multi_subnet))
        .route("/api/admin/bans", get(list_bans))
        .route("/api/admin/bans/machine", post(toggle_ban_machine))
        .route("/api/admin/bans/ip", post(toggle_ban_ip))
        .route("/api/admin/machines/{machine_id}/policy", patch(update_machine_policy))
        .route("/api/admin/audit-logs", get(list_audit_logs))
        .route("/api/networks", get(list_networks).post(create_network))
        .route("/api/networks/{id}", patch(update_network))
        .route("/api/networks/{id}/room", patch(update_room_pin))
        .route("/api/networks/{id}/invites", post(create_invite))
        .route("/api/invites/accept", post(accept_invite))
        .route("/api/rooms/join", post(join_room_by_code))
        .route("/api/rooms/close", post(close_room))
        .route("/api/rooms/status", get(room_status))
        .route("/api/devices", get(list_devices).post(register_device))
        .route("/api/devices/{id}/approve", post(approve_device))
        .route("/api/devices/{id}/ip", patch(update_device_ip))
        .route("/api/devices/{id}/routes", post(add_subnet_route).delete(clear_subnet_routes))
        .route("/ws/signaling", get(ws_signaling))
        .fallback(static_handler)
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn health() -> impl IntoResponse {
    Json(json!({ "status": "ok", "service": "molian-server" }))
}

async fn public_info(State(state): State<AppState>) -> ApiResult<serde_json::Value> {
    let settings = load_settings(&state.pool, state.forced_mode)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let user_count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users")
        .fetch_one(&state.pool)
        .await
        .unwrap_or((0,));
    Ok(Json(json!({
        "name": "墨连 (MoLian)",
        "server_mode": state.forced_mode.as_str(),
        "relay_allowed": state.forced_mode.relay_allowed(settings.allow_relay),
        "allow_register": settings.allow_register,
        "require_email_verify": settings.require_email_verify,
        "stun_host": state.stun_host,
        "stun_port": state.stun_port,
        "needs_setup": user_count.0 == 0,
    })))
}

#[derive(Deserialize)]
struct SetupReq {
    setup_token: String,
    email: String,
    username: String,
    password: String,
}

async fn setup_admin(State(state): State<AppState>, Json(req): Json<SetupReq>) -> ApiResult<serde_json::Value> {
    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users")
        .fetch_one(&state.pool)
        .await
        .unwrap_or((0,));
    if count.0 > 0 {
        return Err(err_resp(StatusCode::CONFLICT, "服务端已完成初始化"));
    }
    if req.setup_token.trim() != state.setup_token {
        return Err(err_resp(StatusCode::FORBIDDEN, "初始化 Token 不正确，请查看服务端启动日志"));
    }
    if req.password.len() < 8 {
        return Err(err_resp(StatusCode::BAD_REQUEST, "管理员密码长度至少 8 位"));
    }

    let user_id = uuid::Uuid::new_v4().to_string();
    let pw_hash = hash_password(&req.password)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO users (id, email, username, password_hash, role, status, created_at)
         VALUES (?, ?, ?, ?, 'admin', 'active', ?)",
    )
    .bind(&user_id)
    .bind(req.email.trim().to_ascii_lowercase())
    .bind(req.username.trim())
    .bind(pw_hash)
    .bind(&now)
    .execute(&state.pool)
    .await
    .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;

    let net_id = uuid::Uuid::new_v4().to_string();
    let _ = sqlx::query(
        "INSERT INTO networks (id, owner_id, name, cidr, require_approval, allow_relay, created_at)
         VALUES (?, ?, '默认网络', '10.144.0.0/24', 1, 1, ?)",
    )
    .bind(&net_id)
    .bind(&user_id)
    .bind(&now)
    .execute(&state.pool)
    .await;

    write_audit(&state.pool, Some(&user_id), "setup_admin", &req.email, "").await;
    let token = sign_jwt(&state.jwt_secret, &user_id, &req.email, &req.username, "admin")
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "token": token, "user_id": user_id, "role": "admin" })))
}

#[derive(Deserialize)]
struct SendCodeReq {
    email: String,
    purpose: Option<String>,
}

async fn send_code(State(state): State<AppState>, Json(req): Json<SendCodeReq>) -> ApiResult<serde_json::Value> {
    let email = req.email.trim().to_ascii_lowercase();
    if !state.limiter.check(&format!("email:{}", email), 3, 600) {
        return Err(err_resp(StatusCode::TOO_MANY_REQUESTS, "验证码发送过于频繁，请稍后再试"));
    }
    let settings = load_settings(&state.pool, state.forced_mode)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let code: u32 = rand::thread_rng().gen_range(100000..999999);
    let code_str = code.to_string();
    let purpose = req.purpose.unwrap_or_else(|| "register".to_string());
    let now = Utc::now();
    let expires = now + Duration::minutes(10);

    sqlx::query(
        "INSERT INTO email_codes (id, email, code_hash, purpose, expires_at, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(&email)
    .bind(hash_code(&code_str))
    .bind(&purpose)
    .bind(expires.to_rfc3339())
    .bind(now.to_rfc3339())
    .execute(&state.pool)
    .await
    .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    send_verification_email(&settings, &email, &code_str, &purpose)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, format!("邮件发送失败: {}", e)))?;

    Ok(Json(json!({ "ok": true, "message": "验证码已发送，10 分钟内有效" })))
}

#[derive(Deserialize)]
struct RegisterReq {
    email: String,
    username: String,
    password: String,
    code: Option<String>,
}

async fn register(State(state): State<AppState>, Json(req): Json<RegisterReq>) -> ApiResult<serde_json::Value> {
    let email = req.email.trim().to_ascii_lowercase();
    if !state.limiter.check(&format!("reg:{}", email), 10, 600) {
        return Err(err_resp(StatusCode::TOO_MANY_REQUESTS, "请求过于频繁"));
    }
    let settings = load_settings(&state.pool, state.forced_mode)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !settings.allow_register {
        return Err(err_resp(StatusCode::FORBIDDEN, "当前服务端已关闭开放注册"));
    }
    if req.password.len() < 8 {
        return Err(err_resp(StatusCode::BAD_REQUEST, "密码长度至少 8 位"));
    }
    if settings.require_email_verify {
        let code = req.code.unwrap_or_default();
        if code.trim().is_empty() {
            return Err(err_resp(StatusCode::BAD_REQUEST, "请输入邮箱验证码"));
        }
        let hashed = hash_code(&code);
        let row: Option<(String, String)> = sqlx::query_as(
            "SELECT id, expires_at FROM email_codes
             WHERE email = ? AND code_hash = ? AND purpose = 'register' AND used_at IS NULL
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(&email)
        .bind(&hashed)
        .fetch_optional(&state.pool)
        .await
        .unwrap_or(None);

        let Some((code_id, expires_at)) = row else {
            return Err(err_resp(StatusCode::BAD_REQUEST, "验证码错误"));
        };
        if chrono::DateTime::parse_from_rfc3339(&expires_at)
            .map(|dt| dt < Utc::now())
            .unwrap_or(true)
        {
            return Err(err_resp(StatusCode::BAD_REQUEST, "验证码已过期"));
        }
        let _ = sqlx::query("UPDATE email_codes SET used_at = ? WHERE id = ?")
            .bind(Utc::now().to_rfc3339())
            .bind(code_id)
            .execute(&state.pool)
            .await;
    }

    let user_id = uuid::Uuid::new_v4().to_string();
    let pw_hash = hash_password(&req.password)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO users (id, email, username, password_hash, role, status, created_at)
         VALUES (?, ?, ?, ?, 'user', 'active', ?)",
    )
    .bind(&user_id)
    .bind(&email)
    .bind(req.username.trim())
    .bind(pw_hash)
    .bind(&now)
    .execute(&state.pool)
    .await
    .map_err(|e| err_resp(StatusCode::BAD_REQUEST, format!("注册失败（邮箱或用户名已存在）: {}", e)))?;

    let net_id = uuid::Uuid::new_v4().to_string();
    let _ = sqlx::query(
        "INSERT INTO networks (id, owner_id, name, cidr, require_approval, allow_relay, created_at)
         VALUES (?, ?, '我的默认网络', ?, 1, 1, ?)",
    )
    .bind(&net_id)
    .bind(&user_id)
    .bind(&settings.default_network_cidr)
    .bind(&now)
    .execute(&state.pool)
    .await;

    let token = sign_jwt(&state.jwt_secret, &user_id, &email, req.username.trim(), "user")
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    write_audit(&state.pool, Some(&user_id), "register", &email, "").await;
    Ok(Json(json!({ "token": token, "user_id": user_id, "role": "user" })))
}

#[derive(Deserialize)]
struct LoginReq {
    account: String,
    password: String,
}

async fn login(State(state): State<AppState>, Json(req): Json<LoginReq>) -> ApiResult<serde_json::Value> {
    let key = req.account.trim().to_ascii_lowercase();
    if !state.limiter.check(&format!("login:{}", key), 20, 300) {
        return Err(err_resp(StatusCode::TOO_MANY_REQUESTS, "登录尝试过于频繁"));
    }
    let row: Option<(String, String, String, String, String, String)> = sqlx::query_as(
        "SELECT id, email, username, password_hash, role, status FROM users
         WHERE lower(email) = ? OR lower(username) = ?",
    )
    .bind(&key)
    .bind(&key)
    .fetch_optional(&state.pool)
    .await
    .unwrap_or(None);

    let Some((id, email, username, pw_hash, role, status)) = row else {
        return Err(err_resp(StatusCode::UNAUTHORIZED, "账号或密码错误"));
    };
    if status != "active" {
        return Err(err_resp(StatusCode::FORBIDDEN, "账号已被禁用"));
    }
    if !verify_password(&req.password, &pw_hash) {
        return Err(err_resp(StatusCode::UNAUTHORIZED, "账号或密码错误"));
    }

    let token = sign_jwt(&state.jwt_secret, &id, &email, &username, &role)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({
        "token": token,
        "user": { "id": id, "email": email, "username": username, "role": role }
    })))
}

async fn me(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    Ok(Json(json!({
        "id": claims.sub,
        "email": claims.email,
        "username": claims.username,
        "role": claims.role,
    })))
}

async fn dashboard_stats(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<serde_json::Value> {
    let _claims = extract_claims(&state, &headers)?;
    let total_users: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users")
        .fetch_one(&state.pool)
        .await
        .unwrap_or((0,));
    let total_networks: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM networks")
        .fetch_one(&state.pool)
        .await
        .unwrap_or((0,));
    let total_devices: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM devices")
        .fetch_one(&state.pool)
        .await
        .unwrap_or((0,));
    let pending_devices: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM devices WHERE approval_status = 'pending'")
            .fetch_one(&state.pool)
            .await
            .unwrap_or((0,));
    let relay_bytes: (i64,) =
        sqlx::query_as("SELECT COALESCE(SUM(bytes_tx + bytes_rx), 0) FROM relay_stats")
            .fetch_one(&state.pool)
            .await
            .unwrap_or((0,));
    let online_devices = state.hub.online_count().await;
    let nat_dist = state.hub.online_nat_distribution().await;
    let settings = load_settings(&state.pool, state.forced_mode)
        .await
        .unwrap_or_default();

    Ok(Json(json!({
        "server_mode": state.forced_mode.as_str(),
        "relay_allowed": state.forced_mode.relay_allowed(settings.allow_relay),
        "total_users": total_users.0,
        "total_networks": total_networks.0,
        "total_devices": total_devices.0,
        "pending_devices": pending_devices.0,
        "online_devices": online_devices,
        "relay_bytes_total": relay_bytes.0,
        "nat_distribution": nat_dist,
    })))
}

async fn get_admin_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<SystemSettings> {
    let _admin = require_admin(&state, &headers)?;
    let mut s = load_settings(&state.pool, state.forced_mode)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if !s.smtp_password.is_empty() {
        s.smtp_password = "********".to_string();
    }
    Ok(Json(s))
}

async fn update_admin_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SystemSettings>,
) -> ApiResult<serde_json::Value> {
    let admin = require_admin(&state, &headers)?;
    let allow_relay = state.forced_mode.relay_allowed(req.allow_relay);
    let pairs = [
        ("allow_relay", if allow_relay { "true" } else { "false" }.to_string()),
        ("default_allow_multi_subnet", if req.default_allow_multi_subnet { "true" } else { "false" }.to_string()),
        ("allow_register", if req.allow_register { "true" } else { "false" }.to_string()),
        ("require_email_verify", if req.require_email_verify { "true" } else { "false" }.to_string()),
        ("default_network_cidr", req.default_network_cidr),
        ("relay_rate_limit_kbps", req.relay_rate_limit_kbps.to_string()),
        ("smtp_host", req.smtp_host),
        ("smtp_port", req.smtp_port.to_string()),
        ("smtp_username", req.smtp_username),
        ("smtp_from", req.smtp_from),
        ("smtp_tls", if req.smtp_tls { "true" } else { "false" }.to_string()),
    ];
    for (k, v) in pairs {
        set_setting(&state.pool, k, &v)
            .await
            .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    }
    if req.smtp_password != "********" && !req.smtp_password.is_empty() {
        let _ = set_setting(&state.pool, "smtp_password", &req.smtp_password).await;
    }
    write_audit(&state.pool, Some(&admin.sub), "update_settings", "system", "").await;
    Ok(Json(json!({ "ok": true, "effective_allow_relay": allow_relay })))
}

#[derive(Deserialize)]
struct TestSmtpReq {
    to_email: String,
}

async fn test_smtp(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TestSmtpReq>,
) -> ApiResult<serde_json::Value> {
    let _admin = require_admin(&state, &headers)?;
    let settings = load_settings(&state.pool, state.forced_mode)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    send_verification_email(&settings, &req.to_email, "000000", "test")
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Serialize)]
struct UserDto {
    id: String,
    email: String,
    username: String,
    role: String,
    status: String,
    created_at: String,
}

async fn list_users(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Vec<UserDto>> {
    let _admin = require_admin(&state, &headers)?;
    let rows: Vec<(String, String, String, String, String, String)> = sqlx::query_as(
        "SELECT id, email, username, role, status, created_at FROM users ORDER BY created_at DESC",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();
    Ok(Json(
        rows.into_iter()
            .map(|(id, email, username, role, status, created_at)| UserDto {
                id,
                email,
                username,
                role,
                status,
                created_at,
            })
            .collect(),
    ))
}

async fn admin_delete_room(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<serde_json::Value> {
    let admin = require_admin(&state, &headers)?;
    let res = sqlx::query("DELETE FROM networks WHERE id = ?")
        .bind(&id)
        .execute(&state.pool)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if res.rows_affected() == 0 {
        return Err(err_resp(StatusCode::NOT_FOUND, "房间不存在"));
    }
    write_audit(&state.pool, Some(&admin.sub), "admin_delete_room", &id, "").await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ToggleRelayReq {
    allow_relay: bool,
}

async fn admin_toggle_room_relay(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<ToggleRelayReq>,
) -> ApiResult<serde_json::Value> {
    let admin = require_admin(&state, &headers)?;
    let val = if req.allow_relay { 1 } else { 0 };
    let res = sqlx::query("UPDATE networks SET allow_relay = ? WHERE id = ?")
        .bind(val)
        .bind(&id)
        .execute(&state.pool)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if res.rows_affected() == 0 {
        return Err(err_resp(StatusCode::NOT_FOUND, "房间不存在"));
    }
    write_audit(
        &state.pool,
        Some(&admin.sub),
        "admin_toggle_room_relay",
        &format!("{}:{}", id, req.allow_relay),
        "",
    )
    .await;
    Ok(Json(json!({ "ok": true, "allow_relay": req.allow_relay })))
}

#[derive(Deserialize)]
struct ToggleMultiSubnetReq {
    allow_multi_subnet: bool,
}

async fn admin_toggle_room_multi_subnet(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<ToggleMultiSubnetReq>,
) -> ApiResult<serde_json::Value> {
    let admin = require_admin(&state, &headers)?;
    let val = if req.allow_multi_subnet { 1 } else { 0 };
    let res = sqlx::query("UPDATE networks SET allow_multi_subnet = ? WHERE id = ?")
        .bind(val)
        .bind(&id)
        .execute(&state.pool)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if res.rows_affected() == 0 {
        return Err(err_resp(StatusCode::NOT_FOUND, "房间不存在"));
    }
    write_audit(
        &state.pool,
        Some(&admin.sub),
        "admin_toggle_room_multi_subnet",
        &format!("{}:{}", id, req.allow_multi_subnet),
        "",
    )
    .await;
    Ok(Json(json!({ "ok": true, "allow_multi_subnet": req.allow_multi_subnet })))
}

#[derive(Serialize)]
struct AuditLogDto {
    id: String,
    actor_id: Option<String>,
    action: String,
    target: String,
    created_at: String,
}

async fn list_bans(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    let _admin = require_admin(&state, &headers)?;
    let machines: Vec<(String, String, String)> =
        sqlx::query_as("SELECT machine_id, reason, created_at FROM banned_machines ORDER BY created_at DESC")
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default();
    let ips: Vec<(String, String, String)> =
        sqlx::query_as("SELECT ip, reason, created_at FROM banned_ips ORDER BY created_at DESC")
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default();
    Ok(Json(json!({
        "machines": machines.into_iter().map(|(id, r, t)| json!({ "machine_id": id, "reason": r, "created_at": t })).collect::<Vec<_>>(),
        "ips": ips.into_iter().map(|(ip, r, t)| json!({ "ip": ip, "reason": r, "created_at": t })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct BanMachineReq {
    machine_id: String,
    banned: bool,
    reason: Option<String>,
}

async fn toggle_ban_machine(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<BanMachineReq>,
) -> ApiResult<serde_json::Value> {
    let admin = require_admin(&state, &headers)?;
    let mid = req.machine_id.trim();
    if mid.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "machine_id 不能为空"));
    }
    if req.banned {
        let now = Utc::now().to_rfc3339();
        let _ = sqlx::query(
            "INSERT INTO banned_machines (machine_id, reason, created_at) VALUES (?, ?, ?)
             ON CONFLICT(machine_id) DO UPDATE SET reason = excluded.reason",
        )
        .bind(mid)
        .bind(req.reason.as_deref().unwrap_or(""))
        .bind(&now)
        .execute(&state.pool)
        .await;
        let devs: Vec<(String,)> =
            sqlx::query_as("SELECT id FROM devices WHERE machine_id = ?")
                .bind(mid)
                .fetch_all(&state.pool)
                .await
                .unwrap_or_default();
        for (did,) in devs {
            state.hub.kick_device(&did, "machine_banned", "该机器码已被管理员封禁").await;
            state.hub.unregister(&did).await;
        }
    } else {
        let _ = sqlx::query("DELETE FROM banned_machines WHERE machine_id = ?")
            .bind(mid)
            .execute(&state.pool)
            .await;
    }
    write_audit(&state.pool, Some(&admin.sub), if req.banned { "ban_machine" } else { "unban_machine" }, mid, "").await;
    Ok(Json(json!({ "ok": true, "machine_id": mid, "banned": req.banned })))
}

#[derive(Deserialize)]
struct BanIpReq {
    ip: String,
    banned: bool,
    reason: Option<String>,
}

async fn toggle_ban_ip(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<BanIpReq>,
) -> ApiResult<serde_json::Value> {
    let admin = require_admin(&state, &headers)?;
    let ip = req.ip.trim();
    if ip.is_empty() {
        return Err(err_resp(StatusCode::BAD_REQUEST, "IP 不能为空"));
    }
    if req.banned {
        let now = Utc::now().to_rfc3339();
        let _ = sqlx::query(
            "INSERT INTO banned_ips (ip, reason, created_at) VALUES (?, ?, ?)
             ON CONFLICT(ip) DO UPDATE SET reason = excluded.reason",
        )
        .bind(ip)
        .bind(req.reason.as_deref().unwrap_or(""))
        .bind(&now)
        .execute(&state.pool)
        .await;
        let devs: Vec<(String,)> =
            sqlx::query_as("SELECT id FROM devices WHERE last_public_ip = ?")
                .bind(ip)
                .fetch_all(&state.pool)
                .await
                .unwrap_or_default();
        for (did,) in devs {
            state.hub.kick_device(&did, "ip_banned", &format!("当前 IP {} 已被管理员封禁", ip)).await;
            state.hub.unregister(&did).await;
        }
    } else {
        let _ = sqlx::query("DELETE FROM banned_ips WHERE ip = ?")
            .bind(ip)
            .execute(&state.pool)
            .await;
    }
    write_audit(&state.pool, Some(&admin.sub), if req.banned { "ban_ip" } else { "unban_ip" }, ip, "").await;
    Ok(Json(json!({ "ok": true, "ip": ip, "banned": req.banned })))
}

#[derive(Deserialize)]
struct MachinePolicyReq {
    block_multi_connect: bool,
}

async fn update_machine_policy(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(machine_id): Path<String>,
    Json(req): Json<MachinePolicyReq>,
) -> ApiResult<serde_json::Value> {
    let admin = require_admin(&state, &headers)?;
    let now = Utc::now().to_rfc3339();
    let val = if req.block_multi_connect { 1 } else { 0 };
    let _ = sqlx::query(
        "INSERT INTO machine_policies (machine_id, block_multi_connect, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(machine_id) DO UPDATE SET block_multi_connect = excluded.block_multi_connect, updated_at = excluded.updated_at",
    )
    .bind(machine_id.trim())
    .bind(val)
    .bind(&now)
    .execute(&state.pool)
    .await;
    write_audit(
        &state.pool,
        Some(&admin.sub),
        "update_machine_policy",
        &format!("{}:{}", machine_id.trim(), req.block_multi_connect),
        "",
    )
    .await;
    Ok(Json(json!({ "ok": true, "machine_id": machine_id.trim(), "block_multi_connect": req.block_multi_connect })))
}

async fn list_audit_logs(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Vec<AuditLogDto>> {
    let _admin = require_admin(&state, &headers)?;
    let rows: Vec<(String, Option<String>, String, String, String)> = sqlx::query_as(
        "SELECT id, actor_id, action, target, created_at FROM audit_logs ORDER BY created_at DESC LIMIT 200",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();
    Ok(Json(
        rows.into_iter()
            .map(|(id, actor_id, action, target, created_at)| AuditLogDto {
                id,
                actor_id,
                action,
                target,
                created_at,
            })
            .collect(),
    ))
}

#[derive(Serialize)]
struct NetworkDto {
    id: String,
    owner_id: String,
    name: String,
    cidr: String,
    room_code: String,
    room_mode: String,
    has_pin: bool,
    host_device_id: Option<String>,
    host_online: bool,
    is_owner: bool,
    require_approval: bool,
    allow_relay: bool,
    allow_multi_subnet: bool,
    created_at: String,
}

async fn list_networks(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Vec<NetworkDto>> {
    let claims = extract_claims(&state, &headers)?;
    let is_admin = claims.user_role() == UserRole::Admin;
    let rows: Vec<(String, String, String, String, Option<String>, String, Option<String>, Option<String>, i64, i64, i64, String)> =
        if is_admin {
            sqlx::query_as(
                "SELECT id, owner_id, name, cidr, room_code, room_mode, room_pin_hash, host_device_id, require_approval, allow_relay, allow_multi_subnet, created_at FROM networks ORDER BY created_at DESC",
            )
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default()
        } else {
            sqlx::query_as(
                "SELECT DISTINCT n.id, n.owner_id, n.name, n.cidr, n.room_code, n.room_mode, n.room_pin_hash, n.host_device_id, n.require_approval, n.allow_relay, n.allow_multi_subnet, n.created_at
                 FROM networks n LEFT JOIN network_members m ON m.network_id = n.id
                 WHERE n.owner_id = ? OR m.user_id = ? ORDER BY n.created_at DESC",
            )
            .bind(&claims.sub)
            .bind(&claims.sub)
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default()
        };

    let mut out = Vec::new();
    for (id, owner_id, name, cidr, room_code, room_mode, pin_hash, host_device_id, req_app, relay, multi_sub, created_at) in rows {
        let host_online = if let Some(ref hdev) = host_device_id {
            state.hub.is_online(hdev).await
        } else {
            !state.hub.peers_in_network(&id, "").await.is_empty()
        };
        // 普通客户端列表仅显示房主当前在线的房间；管理员监控可见全部
        if !is_admin && !host_online {
            continue;
        }
        out.push(NetworkDto {
            is_owner: owner_id == claims.sub,
            id,
            owner_id,
            name,
            cidr,
            room_code: room_code.unwrap_or_default(),
            room_mode,
            has_pin: pin_hash.as_deref().map(|s| !s.is_empty()).unwrap_or(false),
            host_device_id,
            host_online,
            require_approval: req_app != 0,
            allow_relay: relay != 0,
            allow_multi_subnet: multi_sub != 0,
            created_at,
        });
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
struct CreateNetworkReq {
    name: String,
    cidr: Option<String>,
    room_mode: Option<String>,
    room_pin: Option<String>,
    host_device_id: Option<String>,
    require_approval: Option<bool>,
}

fn validate_pin(pin: &Option<String>) -> Result<Option<String>, (StatusCode, Json<serde_json::Value>)> {
    let Some(raw) = pin.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if raw.len() > 32
        || !raw
            .chars()
            .all(|c| c.is_ascii_graphic())
    {
        return Err(err_resp(
            StatusCode::BAD_REQUEST,
            "房间密码长度需为 1–32 位，仅支持字母、数字及常见特殊符号（不含空格）",
        ));
    }
    let hashed = hash_password(raw)
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Some(hashed))
}

async fn create_network(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateNetworkReq>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    let pin_hash = validate_pin(&req.room_pin)?;
    let room_mode = match req.room_mode.as_deref().unwrap_or("port_forward") {
        "subnet" => "subnet",
        _ => "port_forward",
    };
    let cidr = req
        .cidr
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("10.144.0.0/24")
        .to_string();
    let require_approval = if req.require_approval.unwrap_or(false) { 1 } else { 0 };

    // 一人一房：同一账号已存在房间时直接复用其固定 8 位房间号，更新名称/模式/密码
    let existing: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT id, room_code FROM networks WHERE owner_id = ? ORDER BY created_at ASC LIMIT 1",
    )
    .bind(&claims.sub)
    .fetch_optional(&state.pool)
    .await
    .unwrap_or(None);

    if let Some((id, maybe_code)) = existing {
        let room_code = match maybe_code.filter(|c| c.len() == 8) {
            Some(c) => c,
            None => generate_unique_room_code(&state.pool)
                .await
                .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?,
        };
        let existing_meta: (Option<String>, String, String, Option<String>, i64) =
            sqlx::query_as("SELECT room_pin_hash, cidr, room_mode, host_device_id, room_version FROM networks WHERE id = ?")
                .bind(&id)
                .fetch_one(&state.pool)
                .await
                .unwrap_or((None, "10.144.0.0/24".to_string(), "port_forward".to_string(), None, 1));
        let (existing_pin_hash, existing_cidr, existing_mode, existing_host_dev, cur_version) = existing_meta;

        // 仅当调用方显式传入 room_pin 字段时才更新密码（防止仅回写 host_device_id 时误清空密码）
        let pin_changed = if let Some(ref raw_pin) = req.room_pin {
            let trimmed = raw_pin.trim();
            match &existing_pin_hash {
                Some(h) if !h.is_empty() => trimmed.is_empty() || !verify_password(trimmed, h),
                _ => !trimmed.is_empty(),
            }
        } else {
            false
        };
        let mode_changed = existing_mode != room_mode;
        let config_changed = pin_changed || mode_changed;
        let next_version = if config_changed { cur_version + 1 } else { cur_version };

        let next_pin = if req.room_pin.is_some() {
            pin_hash.clone()
        } else {
            existing_pin_hash
        };
        let next_cidr = req
            .cidr
            .as_deref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(&existing_cidr)
            .to_string();
        let next_reason = if config_changed { "config_changed" } else { "online" };

        sqlx::query(
            "UPDATE networks SET name = ?, cidr = ?, room_code = ?, room_mode = ?, room_pin_hash = ?, host_device_id = COALESCE(?, host_device_id), require_approval = ?, room_version = ?, host_last_reason = ? WHERE id = ?",
        )
        .bind(req.name.trim())
        .bind(&next_cidr)
        .bind(&room_code)
        .bind(room_mode)
        .bind(&next_pin)
        .bind(&req.host_device_id)
        .bind(require_approval)
        .bind(next_version)
        .bind(next_reason)
        .bind(&id)
        .execute(&state.pool)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;

        if config_changed {
            let exclude = req.host_device_id.as_deref().or(existing_host_dev.as_deref());
            state
                .hub
                .kick_network_guests(
                    &id,
                    exclude,
                    "room_config_changed",
                    "房主已变更房间类型或密码，请重新校验加入",
                )
                .await;
        }

        let cur_multi: (i64,) =
            sqlx::query_as("SELECT allow_multi_subnet FROM networks WHERE id = ?")
                .bind(&id)
                .fetch_one(&state.pool)
                .await
                .unwrap_or((0,));

        return Ok(Json(json!({
            "id": id,
            "name": req.name.trim(),
            "cidr": next_cidr,
            "room_code": room_code,
            "room_mode": room_mode,
            "room_version": next_version,
            "has_pin": next_pin.as_deref().map(|s| !s.is_empty()).unwrap_or(false),
            "allow_multi_subnet": cur_multi.0 != 0,
            "reused": true,
        })));
    }

    let room_code = generate_unique_room_code(&state.pool)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let id = uuid::Uuid::new_v4().to_string();
    let allow_relay = if state.forced_mode == ServerMode::SelfHosted { 1 } else { 0 };
    let settings = load_settings(&state.pool, state.forced_mode)
        .await
        .unwrap_or_default();
    let allow_multi_subnet = if settings.default_allow_multi_subnet { 1 } else { 0 };
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO networks (id, owner_id, name, cidr, room_code, room_mode, room_pin_hash, host_device_id, require_approval, allow_relay, allow_multi_subnet, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&claims.sub)
    .bind(req.name.trim())
    .bind(&cidr)
    .bind(&room_code)
    .bind(room_mode)
    .bind(&pin_hash)
    .bind(&req.host_device_id)
    .bind(require_approval)
    .bind(allow_relay)
    .bind(allow_multi_subnet)
    .bind(&now)
    .execute(&state.pool)
    .await
    .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;

    Ok(Json(json!({
        "id": id,
        "name": req.name.trim(),
        "cidr": cidr,
        "room_code": room_code,
        "room_mode": room_mode,
        "room_version": 1,
        "has_pin": pin_hash.is_some(),
        "allow_multi_subnet": allow_multi_subnet != 0,
        "reused": false,
    })))
}

#[derive(Deserialize)]
struct UpdateRoomPinReq {
    room_pin: Option<String>,
}

async fn update_room_pin(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateRoomPinReq>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    let row: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT owner_id, host_device_id FROM networks WHERE id = ?")
            .bind(&id)
            .fetch_optional(&state.pool)
            .await
            .unwrap_or(None);
    let Some((owner_id, host_device_id)) = row else {
        return Err(err_resp(StatusCode::NOT_FOUND, "房间不存在"));
    };
    if owner_id != claims.sub && claims.user_role() != UserRole::Admin {
        return Err(err_resp(StatusCode::FORBIDDEN, "仅房主或管理员可修改房间密码"));
    }
    let pin_hash = validate_pin(&req.room_pin)?;
    sqlx::query(
        "UPDATE networks SET room_pin_hash = ?, room_version = room_version + 1, host_last_reason = 'config_changed' WHERE id = ?",
    )
    .bind(&pin_hash)
    .bind(&id)
    .execute(&state.pool)
    .await
    .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state
        .hub
        .kick_network_guests(
            &id,
            host_device_id.as_deref(),
            "room_config_changed",
            "房主已修改房间密码，请重新输入密码加入",
        )
        .await;
    Ok(Json(json!({ "ok": true, "has_pin": pin_hash.is_some() })))
}

#[derive(Deserialize)]
struct JoinRoomReq {
    room_code: String,
    room_pin: Option<String>,
}

async fn join_room_by_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<JoinRoomReq>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    let code = req.room_code.trim();
    if code.len() != 8 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err(err_resp(StatusCode::BAD_REQUEST, "房间号必须是 8 位纯数字"));
    }
    if !state.limiter.check(&format!("room_join:{}", claims.sub), 20, 300) {
        return Err(err_resp(StatusCode::TOO_MANY_REQUESTS, "尝试加入过于频繁，请稍后再试"));
    }
    let row: Option<(String, String, String, String, String, Option<String>, Option<String>, i64)> = sqlx::query_as(
        "SELECT id, owner_id, name, cidr, room_mode, room_pin_hash, host_device_id, room_version FROM networks WHERE room_code = ? LIMIT 1",
    )
    .bind(code)
    .fetch_optional(&state.pool)
    .await
    .unwrap_or(None);
    let Some((net_id, owner_id, name, cidr, room_mode, pin_hash, host_device_id, room_version)) = row else {
        return Err(err_resp(StatusCode::NOT_FOUND, "未找到该 8 位房间号"));
    };

    let host_online = if let Some(ref hdev) = host_device_id {
        state.hub.is_online(hdev).await
    } else {
        !state.hub.peers_in_network(&net_id, "").await.is_empty()
    };
    if !host_online {
        return Err(err_resp(StatusCode::CONFLICT, "房主当前不在线，无法加入房间"));
    }

    if let Some(ref hash) = pin_hash {
        if !hash.is_empty() && owner_id != claims.sub && claims.user_role() != UserRole::Admin {
            let supplied = req.room_pin.as_deref().unwrap_or("").trim();
            if supplied.is_empty() || !verify_password(supplied, hash) {
                return Err(err_resp(StatusCode::FORBIDDEN, "房间密码错误"));
            }
        }
    }

    let now = Utc::now().to_rfc3339();
    if owner_id != claims.sub {
        let _ = sqlx::query(
            "INSERT OR IGNORE INTO network_members (network_id, user_id, role, invited_by, joined_at)
             VALUES (?, ?, 'member', ?, ?)",
        )
        .bind(&net_id)
        .bind(&claims.sub)
        .bind(&owner_id)
        .bind(&now)
        .execute(&state.pool)
        .await;
    }

    Ok(Json(json!({
        "ok": true,
        "network_id": net_id,
        "name": name,
        "cidr": cidr,
        "room_code": code,
        "room_mode": room_mode,
        "room_version": room_version.max(1),
        "is_owner": owner_id == claims.sub,
    })))
}

#[derive(Deserialize)]
struct CloseRoomReq {
    network_id: String,
}

/// 房主主动关闭房间：立即标记 host_last_reason='closed' 并踢出所有在线房客
async fn close_room(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CloseRoomReq>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    let row: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT owner_id, host_device_id FROM networks WHERE id = ?")
            .bind(req.network_id.trim())
            .fetch_optional(&state.pool)
            .await
            .unwrap_or(None);
    let Some((owner_id, host_device_id)) = row else {
        return Err(err_resp(StatusCode::NOT_FOUND, "房间不存在"));
    };
    if owner_id != claims.sub && claims.user_role() != UserRole::Admin {
        return Err(err_resp(StatusCode::FORBIDDEN, "仅房主可关闭房间"));
    }
    state.hub.cancel_host_grace(req.network_id.trim()).await;
    let _ = sqlx::query("UPDATE networks SET host_last_reason = 'closed' WHERE id = ?")
        .bind(req.network_id.trim())
        .execute(&state.pool)
        .await;
    state
        .hub
        .kick_network_guests(
            req.network_id.trim(),
            host_device_id.as_deref(),
            "host_closed",
            "房主已主动关闭房间",
        )
        .await;
    if let Some(ref hdev) = host_device_id {
        state.hub.unregister(hdev).await;
    }
    Ok(Json(json!({ "ok": true, "last_reason": "closed" })))
}

#[derive(Deserialize)]
struct RoomStatusQuery {
    room_code: String,
    room_mode: Option<String>,
    pin: Option<String>,
}

/// 查询房号在线状态、最后一次断线/关闭原因以及模式+密码一致性校验
async fn room_status(
    State(state): State<AppState>,
    Query(q): Query<RoomStatusQuery>,
) -> ApiResult<serde_json::Value> {
    let code = q.room_code.trim();
    if code.len() != 8 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err(err_resp(StatusCode::BAD_REQUEST, "房间号必须是 8 位纯数字"));
    }
    let row: Option<(String, String, Option<String>, Option<String>, i64, String)> = sqlx::query_as(
        "SELECT id, room_mode, room_pin_hash, host_device_id, room_version, host_last_reason FROM networks WHERE room_code = ? LIMIT 1",
    )
    .bind(code)
    .fetch_optional(&state.pool)
    .await
    .unwrap_or(None);

    let Some((net_id, room_mode, pin_hash, host_device_id, room_version, host_last_reason)) = row
    else {
        return Ok(Json(json!({
            "exists": false,
            "room_code": code,
            "host_online": false,
            "last_reason": "not_found",
            "consistent": false,
        })));
    };

    let host_online = if let Some(ref hdev) = host_device_id {
        state.hub.is_online(hdev).await
    } else {
        !state.hub.peers_in_network(&net_id, "").await.is_empty()
    };

    let has_pin = pin_hash.as_deref().map(|s| !s.is_empty()).unwrap_or(false);
    let mode_match = q
        .room_mode
        .as_deref()
        .map(|m| m.trim().is_empty() || m.trim() == room_mode)
        .unwrap_or(true);
    let pin_match = if let Some(ref supplied_raw) = q.pin {
        let supplied = supplied_raw.trim();
        if let Some(ref hash) = pin_hash {
            if hash.is_empty() {
                supplied.is_empty()
            } else {
                !supplied.is_empty() && verify_password(supplied, hash)
            }
        } else {
            supplied.is_empty()
        }
    } else {
        !has_pin
    };

    let last_reason = if host_online {
        "online".to_string()
    } else if host_last_reason.is_empty() {
        "offline".to_string()
    } else {
        host_last_reason
    };

    Ok(Json(json!({
        "exists": true,
        "room_code": code,
        "host_online": host_online,
        "last_reason": last_reason,
        "room_mode": room_mode,
        "room_version": room_version.max(1),
        "has_pin": has_pin,
        "mode_match": mode_match,
        "pin_match": pin_match,
        "consistent": host_online && mode_match && pin_match,
    })))
}

#[derive(Deserialize)]
struct UpdateNetworkReq {
    name: Option<String>,
    require_approval: Option<bool>,
    allow_relay: Option<bool>,
}

async fn update_network(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateNetworkReq>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    let row: Option<(String, String, i64, i64)> =
        sqlx::query_as("SELECT owner_id, name, require_approval, allow_relay FROM networks WHERE id = ?")
            .bind(&id)
            .fetch_optional(&state.pool)
            .await
            .unwrap_or(None);
    let Some((owner_id, cur_name, cur_app, cur_relay)) = row else {
        return Err(err_resp(StatusCode::NOT_FOUND, "网络不存在"));
    };
    if owner_id != claims.sub && claims.user_role() != UserRole::Admin {
        return Err(err_resp(StatusCode::FORBIDDEN, "无权修改该网络"));
    }
    let name = req.name.unwrap_or(cur_name);
    let app = req.require_approval.map(|b| if b { 1 } else { 0 }).unwrap_or(cur_app);
    // 非管理员不可自行修改房间中转开关
    let relay = if claims.user_role() == UserRole::Admin {
        req.allow_relay.map(|b| if b { 1 } else { 0 }).unwrap_or(cur_relay)
    } else {
        cur_relay
    };
    sqlx::query("UPDATE networks SET name = ?, require_approval = ?, allow_relay = ? WHERE id = ?")
        .bind(name)
        .bind(app)
        .bind(relay)
        .bind(&id)
        .execute(&state.pool)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

async fn create_invite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(network_id): Path<String>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    let token = format!("ml_{}", uuid::Uuid::new_v4().simple());
    let now = Utc::now();
    let expires = now + Duration::days(7);
    sqlx::query(
        "INSERT INTO invite_tokens (id, network_id, token, max_uses, used_count, expires_at, created_by, created_at)
         VALUES (?, ?, ?, 10, 0, ?, ?, ?)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(&network_id)
    .bind(&token)
    .bind(expires.to_rfc3339())
    .bind(&claims.sub)
    .bind(now.to_rfc3339())
    .execute(&state.pool)
    .await
    .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(json!({ "token": token, "expires_at": expires.to_rfc3339() })))
}

#[derive(Deserialize)]
struct AcceptInviteReq {
    token: String,
}

async fn accept_invite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<AcceptInviteReq>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    let row: Option<(String, String, i64, i64, String, String)> = sqlx::query_as(
        "SELECT id, network_id, max_uses, used_count, expires_at, created_by FROM invite_tokens WHERE token = ?",
    )
    .bind(req.token.trim())
    .fetch_optional(&state.pool)
    .await
    .unwrap_or(None);
    let Some((inv_id, net_id, max_uses, used_count, expires_at, created_by)) = row else {
        return Err(err_resp(StatusCode::NOT_FOUND, "邀请码无效"));
    };
    if used_count >= max_uses {
        return Err(err_resp(StatusCode::BAD_REQUEST, "邀请码已达使用上限"));
    }
    if chrono::DateTime::parse_from_rfc3339(&expires_at)
        .map(|dt| dt < Utc::now())
        .unwrap_or(true)
    {
        return Err(err_resp(StatusCode::BAD_REQUEST, "邀请码已过期"));
    }
    let now = Utc::now().to_rfc3339();
    let _ = sqlx::query(
        "INSERT OR IGNORE INTO network_members (network_id, user_id, role, invited_by, joined_at)
         VALUES (?, ?, 'member', ?, ?)",
    )
    .bind(&net_id)
    .bind(&claims.sub)
    .bind(&created_by)
    .bind(&now)
    .execute(&state.pool)
    .await;
    let _ = sqlx::query("UPDATE invite_tokens SET used_count = used_count + 1 WHERE id = ?")
        .bind(&inv_id)
        .execute(&state.pool)
        .await;
    Ok(Json(json!({ "ok": true, "network_id": net_id })))
}

#[derive(Serialize)]
struct DeviceDto {
    id: String,
    short_id: u64,
    user_id: String,
    network_id: String,
    name: String,
    os: String,
    arch: String,
    machine_id: String,
    ui_port: u16,
    last_public_ip: String,
    machine_banned: bool,
    ip_banned: bool,
    block_multi_connect: bool,
    virtual_ip: String,
    is_fixed_ip: bool,
    approval_status: String,
    last_nat_type: String,
    online: bool,
    last_seen_at: Option<String>,
    created_at: String,
}

async fn list_devices(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Vec<DeviceDto>> {
    let claims = extract_claims(&state, &headers)?;
    let rows: Vec<(String, i64, String, String, String, String, String, String, i64, String, String, Option<String>, String, String, i64, String)> =
        if claims.user_role() == UserRole::Admin {
            sqlx::query_as(
                "SELECT id, short_id, user_id, network_id, name, os, arch, virtual_ip, is_fixed_ip, approval_status, last_nat_type, last_seen_at, created_at, machine_id, ui_port, last_public_ip
                 FROM devices ORDER BY created_at DESC",
            )
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default()
        } else {
            sqlx::query_as(
                "SELECT id, short_id, user_id, network_id, name, os, arch, virtual_ip, is_fixed_ip, approval_status, last_nat_type, last_seen_at, created_at, machine_id, ui_port, last_public_ip
                 FROM devices WHERE user_id = ? ORDER BY created_at DESC",
            )
            .bind(&claims.sub)
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default()
        };

    let banned_machines: std::collections::HashSet<String> =
        sqlx::query_as::<_, (String,)>("SELECT machine_id FROM banned_machines")
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|r| r.0)
            .collect();
    let banned_ips: std::collections::HashSet<String> =
        sqlx::query_as::<_, (String,)>("SELECT ip FROM banned_ips")
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|r| r.0)
            .collect();
    let policies: std::collections::HashMap<String, bool> =
        sqlx::query_as::<_, (String, i64)>("SELECT machine_id, block_multi_connect FROM machine_policies")
            .fetch_all(&state.pool)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|(m, b)| (m, b != 0))
            .collect();

    let mut out = Vec::with_capacity(rows.len());
    for (id, short_id, user_id, network_id, name, os, arch, virtual_ip, is_fixed_ip, approval_status, last_nat_type, last_seen_at, created_at, machine_id, ui_port, last_public_ip) in rows {
        let online = state.hub.is_online(&id).await;
        let machine_banned = !machine_id.is_empty() && banned_machines.contains(&machine_id);
        let ip_banned = !last_public_ip.is_empty() && banned_ips.contains(&last_public_ip);
        let block_multi_connect = policies.get(&machine_id).copied().unwrap_or(false);
        out.push(DeviceDto {
            id,
            short_id: short_id as u64,
            user_id,
            network_id,
            name,
            os,
            arch,
            machine_id,
            ui_port: ui_port.max(0) as u16,
            last_public_ip,
            machine_banned,
            ip_banned,
            block_multi_connect,
            virtual_ip,
            is_fixed_ip: is_fixed_ip != 0,
            approval_status,
            last_nat_type,
            online,
            last_seen_at,
            created_at,
        });
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
struct RegisterDeviceReq {
    network_id: String,
    name: String,
    os: Option<String>,
    arch: Option<String>,
    public_key: String,
    machine_id: Option<String>,
    ui_port: Option<u16>,
}

async fn register_device(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RegisterDeviceReq>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    let machine_id = req.machine_id.as_deref().unwrap_or("").trim().to_string();
    let ui_port = req.ui_port.unwrap_or(0) as i64;
    if !machine_id.is_empty() {
        let banned: Option<(String,)> =
            sqlx::query_as("SELECT machine_id FROM banned_machines WHERE machine_id = ? LIMIT 1")
                .bind(&machine_id)
                .fetch_optional(&state.pool)
                .await
                .unwrap_or(None);
        if banned.is_some() {
            return Err(err_resp(StatusCode::FORBIDDEN, "该机器码已被管理员封禁"));
        }
    }
    let net_row: Option<(String, String, i64)> =
        sqlx::query_as("SELECT owner_id, cidr, require_approval FROM networks WHERE id = ?")
            .bind(&req.network_id)
            .fetch_optional(&state.pool)
            .await
            .unwrap_or(None);
    let Some((owner_id, cidr, require_approval)) = net_row else {
        return Err(err_resp(StatusCode::NOT_FOUND, "目标网络不存在"));
    };

    let is_owner = owner_id == claims.sub;
    let is_admin = claims.user_role() == UserRole::Admin;

    // 幂等识别：同一网络 + 同一用户 + 同一公钥已存在时直接复用，不重复创建设备
    let existing: Option<(String, i64, String, String)> = sqlx::query_as(
        "SELECT id, short_id, virtual_ip, approval_status FROM devices
         WHERE network_id = ? AND user_id = ? AND public_key = ? LIMIT 1",
    )
    .bind(&req.network_id)
    .bind(&claims.sub)
    .bind(req.public_key.trim())
    .fetch_optional(&state.pool)
    .await
    .unwrap_or(None);

    if let Some((id, short_id, virtual_ip, cur_status)) = existing {
        let mut status = cur_status;
        if (is_owner || is_admin) && status == "pending" {
            let _ = sqlx::query("UPDATE devices SET approval_status = 'approved' WHERE id = ?")
                .bind(&id)
                .execute(&state.pool)
                .await;
            status = "approved".to_string();
        }
        let _ = sqlx::query(
            "UPDATE devices SET name = ?, os = ?, arch = ?, machine_id = CASE WHEN ? != '' THEN ? ELSE machine_id END, ui_port = CASE WHEN ? > 0 THEN ? ELSE ui_port END WHERE id = ?",
        )
        .bind(req.name.trim())
        .bind(req.os.unwrap_or_default())
        .bind(req.arch.unwrap_or_default())
        .bind(&machine_id)
        .bind(&machine_id)
        .bind(ui_port)
        .bind(ui_port)
        .bind(&id)
        .execute(&state.pool)
        .await;
        return Ok(Json(json!({
            "id": id,
            "short_id": short_id,
            "virtual_ip": virtual_ip,
            "approval_status": status,
            "reused": true,
        })));
    }

    let virtual_ip = allocate_virtual_ip(&state.pool, &req.network_id, &cidr, is_owner)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;
    let id = uuid::Uuid::new_v4().to_string();
    let short_id: i64 = rand::thread_rng().gen_range(100_000..i32::MAX as i64);
    // 自己账号的设备自动放行，仅跨账号受邀成员在开启审批时进入 pending
    let approval = if !is_owner && !is_admin && require_approval != 0 {
        ApprovalStatus::Pending
    } else {
        ApprovalStatus::Approved
    };
    let now = Utc::now().to_rfc3339();

    sqlx::query(
        "INSERT INTO devices (id, short_id, user_id, network_id, name, os, arch, public_key, virtual_ip, is_fixed_ip, approval_status, machine_id, ui_port, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(short_id)
    .bind(&claims.sub)
    .bind(&req.network_id)
    .bind(req.name.trim())
    .bind(req.os.unwrap_or_default())
    .bind(req.arch.unwrap_or_default())
    .bind(req.public_key.trim())
    .bind(&virtual_ip)
    .bind(approval.as_str())
    .bind(&machine_id)
    .bind(ui_port)
    .bind(&now)
    .execute(&state.pool)
    .await
    .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    write_audit(&state.pool, Some(&claims.sub), "register_device", &id, "").await;
    Ok(Json(json!({
        "id": id,
        "short_id": short_id,
        "virtual_ip": virtual_ip,
        "approval_status": approval.as_str(),
        "reused": false,
    })))
}

#[derive(Deserialize)]
struct ApproveReq {
    status: String,
}

async fn approve_device(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<ApproveReq>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    let status = ApprovalStatus::parse(&req.status);
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT d.user_id, n.owner_id FROM devices d JOIN networks n ON n.id = d.network_id WHERE d.id = ?",
    )
    .bind(&id)
    .fetch_optional(&state.pool)
    .await
    .unwrap_or(None);
    let Some((_, owner_id)) = row else {
        return Err(err_resp(StatusCode::NOT_FOUND, "设备不存在"));
    };
    if owner_id != claims.sub && claims.user_role() != UserRole::Admin {
        return Err(err_resp(StatusCode::FORBIDDEN, "仅网络所有者或管理员可审批设备"));
    }
    sqlx::query("UPDATE devices SET approval_status = ? WHERE id = ?")
        .bind(status.as_str())
        .bind(&id)
        .execute(&state.pool)
        .await
        .map_err(|e| err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    write_audit(&state.pool, Some(&claims.sub), "approve_device", &format!("{}:{}", id, status.as_str()), "").await;
    Ok(Json(json!({ "ok": true, "status": status.as_str() })))
}

#[derive(Deserialize)]
struct UpdateIpReq {
    virtual_ip: String,
    is_fixed_ip: Option<bool>,
}

async fn update_device_ip(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateIpReq>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    if claims.user_role() != UserRole::Admin {
        let own: Option<(String,)> = sqlx::query_as(
            "SELECT n.owner_id FROM devices d JOIN networks n ON n.id = d.network_id WHERE d.id = ?",
        )
        .bind(&id)
        .fetch_optional(&state.pool)
        .await
        .unwrap_or(None);
        if own.map(|r| r.0) != Some(claims.sub.clone()) {
            return Err(err_resp(StatusCode::FORBIDDEN, "无权修改虚拟 IP"));
        }
    }
    let fixed = if req.is_fixed_ip.unwrap_or(true) { 1 } else { 0 };
    sqlx::query("UPDATE devices SET virtual_ip = ?, is_fixed_ip = ? WHERE id = ?")
        .bind(req.virtual_ip.trim())
        .bind(fixed)
        .bind(&id)
        .execute(&state.pool)
        .await
        .map_err(|e| err_resp(StatusCode::BAD_REQUEST, format!("虚拟 IP 冲突或无效: {}", e)))?;
    Ok(Json(json!({ "ok": true, "virtual_ip": req.virtual_ip.trim(), "is_fixed_ip": fixed != 0 })))
}

#[derive(Deserialize)]
struct AddRouteReq {
    cidr: String,
}

async fn add_subnet_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(device_id): Path<String>,
    Json(req): Json<AddRouteReq>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    let row: Option<(String, String, i64)> = sqlx::query_as(
        "SELECT d.network_id, n.owner_id, n.allow_multi_subnet FROM devices d JOIN networks n ON n.id = d.network_id WHERE d.id = ?",
    )
    .bind(&device_id)
    .fetch_optional(&state.pool)
    .await
    .unwrap_or(None);
    let Some((network_id, owner_id, allow_multi_subnet)) = row else {
        return Err(err_resp(StatusCode::NOT_FOUND, "设备不存在"));
    };
    if owner_id != claims.sub && claims.user_role() != UserRole::Admin {
        return Err(err_resp(StatusCode::FORBIDDEN, "仅创建服务的房主或管理员可申报子网路由"));
    }
    if allow_multi_subnet == 0 && claims.user_role() != UserRole::Admin {
        return Err(err_resp(StatusCode::FORBIDDEN, "服务端未为该房间开启多子网申报权限"));
    }
    let approved = 1;
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO subnet_routes (id, device_id, network_id, cidr, enabled, approved, created_at)
         VALUES (?, ?, ?, ?, 1, ?, ?)",
    )
    .bind(&id)
    .bind(&device_id)
    .bind(&network_id)
    .bind(req.cidr.trim())
    .bind(approved)
    .bind(Utc::now().to_rfc3339())
    .execute(&state.pool)
    .await
    .map_err(|e| err_resp(StatusCode::BAD_REQUEST, e.to_string()))?;

    let routes: Vec<(String,)> = sqlx::query_as(
        "SELECT cidr FROM subnet_routes WHERE device_id = ? AND enabled = 1 AND approved = 1",
    )
    .bind(&device_id)
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();
    state
        .hub
        .update_peer_routes(&device_id, routes.into_iter().map(|r| r.0).collect())
        .await;

    Ok(Json(json!({ "id": id, "approved": approved != 0 })))
}

async fn clear_subnet_routes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(device_id): Path<String>,
) -> ApiResult<serde_json::Value> {
    let claims = extract_claims(&state, &headers)?;
    let row: Option<(String,)> = sqlx::query_as(
        "SELECT n.owner_id FROM devices d JOIN networks n ON n.id = d.network_id WHERE d.id = ?",
    )
    .bind(&device_id)
    .fetch_optional(&state.pool)
    .await
    .unwrap_or(None);
    let Some((owner_id,)) = row else {
        return Err(err_resp(StatusCode::NOT_FOUND, "设备不存在"));
    };
    if owner_id != claims.sub && claims.user_role() != UserRole::Admin {
        return Err(err_resp(StatusCode::FORBIDDEN, "仅创建服务的房主或管理员可管理子网路由"));
    }
    let _ = sqlx::query("DELETE FROM subnet_routes WHERE device_id = ?")
        .bind(&device_id)
        .execute(&state.pool)
        .await;
    state.hub.update_peer_routes(&device_id, Vec::new()).await;
    Ok(Json(json!({ "ok": true })))
}

async fn ws_signaling(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| {
        handle_signaling_socket(
            socket,
            state.hub,
            state.pool,
            state.jwt_secret,
            state.forced_mode,
        )
    })
}
