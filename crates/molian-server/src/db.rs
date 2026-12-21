use anyhow::Result;
use chrono::Utc;
use molian_proto::ServerMode;
use serde::{Deserialize, Serialize};
use sqlx::{sqlite::SqlitePoolOptions, SqlitePool};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::str::FromStr;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSettings {
    pub server_mode: String,
    pub allow_relay: bool,
    pub default_allow_multi_subnet: bool,
    pub allow_register: bool,
    pub require_email_verify: bool,
    pub default_network_cidr: String,
    pub relay_rate_limit_kbps: i64,
    pub smtp_host: String,
    pub smtp_port: i64,
    pub smtp_username: String,
    pub smtp_password: String,
    pub smtp_from: String,
    pub smtp_tls: bool,
}

impl Default for SystemSettings {
    fn default() -> Self {
        Self {
            server_mode: "self_hosted".to_string(),
            allow_relay: false,
            default_allow_multi_subnet: false,
            allow_register: true,
            require_email_verify: false,
            default_network_cidr: "10.144.0.0/24".to_string(),
            relay_rate_limit_kbps: 0,
            smtp_host: String::new(),
            smtp_port: 465,
            smtp_username: String::new(),
            smtp_password: String::new(),
            smtp_from: String::new(),
            smtp_tls: true,
        }
    }
}

pub async fn init_pool(db_path: &str) -> Result<SqlitePool> {
    let url = if db_path.starts_with("sqlite:") {
        db_path.to_string()
    } else {
        format!("sqlite://{}?mode=rwc", db_path)
    };
    let pool = SqlitePoolOptions::new()
        .max_connections(16)
        .connect(&url)
        .await?;
    sqlx::query("PRAGMA journal_mode = WAL;").execute(&pool).await?;
    sqlx::query("PRAGMA foreign_keys = ON;").execute(&pool).await?;
    run_migrations(&pool).await?;
    Ok(pool)
}

async fn run_migrations(pool: &SqlitePool) -> Result<()> {
    let stmts = [
        r#"CREATE TABLE IF NOT EXISTS system_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY,
            email TEXT NOT NULL UNIQUE,
            username TEXT NOT NULL UNIQUE,
            password_hash TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'user',
            status TEXT NOT NULL DEFAULT 'active',
            created_at TEXT NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS email_codes (
            id TEXT PRIMARY KEY,
            email TEXT NOT NULL,
            code_hash TEXT NOT NULL,
            purpose TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            used_at TEXT,
            created_at TEXT NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS networks (
            id TEXT PRIMARY KEY,
            owner_id TEXT NOT NULL,
            name TEXT NOT NULL,
            cidr TEXT NOT NULL DEFAULT '10.144.0.0/24',
            room_code TEXT UNIQUE,
            room_pin_hash TEXT,
            host_device_id TEXT,
            require_approval INTEGER NOT NULL DEFAULT 1,
            allow_relay INTEGER NOT NULL DEFAULT 1,
            room_version INTEGER NOT NULL DEFAULT 1,
            host_last_reason TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL,
            FOREIGN KEY (owner_id) REFERENCES users(id) ON DELETE CASCADE
        )"#,
        r#"CREATE TABLE IF NOT EXISTS network_members (
            network_id TEXT NOT NULL,
            user_id TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'member',
            invited_by TEXT,
            joined_at TEXT NOT NULL,
            PRIMARY KEY (network_id, user_id),
            FOREIGN KEY (network_id) REFERENCES networks(id) ON DELETE CASCADE,
            FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
        )"#,
        r#"CREATE TABLE IF NOT EXISTS devices (
            id TEXT PRIMARY KEY,
            short_id INTEGER NOT NULL UNIQUE,
            user_id TEXT NOT NULL,
            network_id TEXT NOT NULL,
            name TEXT NOT NULL,
            os TEXT NOT NULL DEFAULT '',
            arch TEXT NOT NULL DEFAULT '',
            public_key TEXT NOT NULL,
            virtual_ip TEXT NOT NULL,
            is_fixed_ip INTEGER NOT NULL DEFAULT 0,
            approval_status TEXT NOT NULL DEFAULT 'pending',
            last_nat_type TEXT NOT NULL DEFAULT 'unknown',
            last_seen_at TEXT,
            created_at TEXT NOT NULL,
            UNIQUE (network_id, virtual_ip),
            FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE,
            FOREIGN KEY (network_id) REFERENCES networks(id) ON DELETE CASCADE
        )"#,
        r#"CREATE TABLE IF NOT EXISTS subnet_routes (
            id TEXT PRIMARY KEY,
            device_id TEXT NOT NULL,
            network_id TEXT NOT NULL,
            cidr TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1,
            approved INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            FOREIGN KEY (device_id) REFERENCES devices(id) ON DELETE CASCADE,
            FOREIGN KEY (network_id) REFERENCES networks(id) ON DELETE CASCADE
        )"#,
        r#"CREATE TABLE IF NOT EXISTS invite_tokens (
            id TEXT PRIMARY KEY,
            network_id TEXT NOT NULL,
            token TEXT NOT NULL UNIQUE,
            max_uses INTEGER NOT NULL DEFAULT 10,
            used_count INTEGER NOT NULL DEFAULT 0,
            expires_at TEXT NOT NULL,
            created_by TEXT NOT NULL,
            created_at TEXT NOT NULL,
            FOREIGN KEY (network_id) REFERENCES networks(id) ON DELETE CASCADE
        )"#,
        r#"CREATE TABLE IF NOT EXISTS relay_stats (
            id TEXT PRIMARY KEY,
            network_id TEXT NOT NULL,
            device_id TEXT NOT NULL,
            bytes_tx INTEGER NOT NULL DEFAULT 0,
            bytes_rx INTEGER NOT NULL DEFAULT 0,
            period_hour TEXT NOT NULL,
            UNIQUE (network_id, device_id, period_hour)
        )"#,
        r#"CREATE TABLE IF NOT EXISTS audit_logs (
            id TEXT PRIMARY KEY,
            actor_id TEXT,
            action TEXT NOT NULL,
            target TEXT NOT NULL,
            ip TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS banned_machines (
            machine_id TEXT PRIMARY KEY,
            reason TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS banned_ips (
            ip TEXT PRIMARY KEY,
            reason TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS machine_policies (
            machine_id TEXT PRIMARY KEY,
            block_multi_connect INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        )"#,
    ];

    for sql in stmts {
        sqlx::query(sql).execute(pool).await?;
    }

    // 兼容已有 SQLite 数据库：安全补充房间号/密码/房主设备/模式列 & 设备机器码/端口/公网IP
    let alter_stmts = [
        "ALTER TABLE networks ADD COLUMN room_code TEXT",
        "ALTER TABLE networks ADD COLUMN room_pin_hash TEXT",
        "ALTER TABLE networks ADD COLUMN host_device_id TEXT",
        "ALTER TABLE networks ADD COLUMN room_mode TEXT NOT NULL DEFAULT 'port_forward'",
        "ALTER TABLE networks ADD COLUMN allow_multi_subnet INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE networks ADD COLUMN room_version INTEGER NOT NULL DEFAULT 1",
        "ALTER TABLE networks ADD COLUMN host_last_reason TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE devices ADD COLUMN machine_id TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE devices ADD COLUMN ui_port INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE devices ADD COLUMN last_public_ip TEXT NOT NULL DEFAULT ''",
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_networks_room_code ON networks(room_code) WHERE room_code IS NOT NULL",
    ];
    for sql in alter_stmts {
        let _ = sqlx::query(sql).execute(pool).await;
    }

    // 为历史上缺失或不足 8 位的 room_code 升级为固定 8 位纯数字房间号
    let missing: Vec<(String,)> =
        sqlx::query_as("SELECT id FROM networks WHERE room_code IS NULL OR length(room_code) != 8")
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    for (net_id,) in missing {
        if let Ok(code) = generate_unique_room_code(pool).await {
            let _ = sqlx::query("UPDATE networks SET room_code = ? WHERE id = ?")
                .bind(code)
                .bind(net_id)
                .execute(pool)
                .await;
        }
    }
    Ok(())
}

/// 生成全局唯一的固定 8 位纯数字房间号 (10000000..=99999999)
pub async fn generate_unique_room_code(pool: &SqlitePool) -> Result<String> {
    use rand::Rng;
    for _ in 0..80 {
        let num: u32 = rand::thread_rng().gen_range(10_000_000..=99_999_999);
        let code = num.to_string();
        let exists: Option<(String,)> =
            sqlx::query_as("SELECT id FROM networks WHERE room_code = ? LIMIT 1")
                .bind(&code)
                .fetch_optional(pool)
                .await?;
        if exists.is_none() {
            return Ok(code);
        }
    }
    anyhow::bail!("failed to generate unique 8-digit room code")
}

pub async fn get_setting(pool: &SqlitePool, key: &str) -> Result<Option<String>> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT value FROM system_settings WHERE key = ?")
            .bind(key)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|r| r.0))
}

pub async fn set_setting(pool: &SqlitePool, key: &str, value: &str) -> Result<()> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO system_settings (key, value, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(value)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn load_settings(pool: &SqlitePool, forced_mode: ServerMode) -> Result<SystemSettings> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM system_settings")
        .fetch_all(pool)
        .await?;
    let map: HashMap<String, String> = rows.into_iter().collect();
    let mut s = SystemSettings::default();
    s.server_mode = forced_mode.as_str().to_string();

    if let Some(v) = map.get("allow_relay") {
        s.allow_relay = v == "true" || v == "1";
    }
    if forced_mode == ServerMode::Public {
        // 公共服务器强制关闭中转
        s.allow_relay = false;
    }
    if let Some(v) = map.get("allow_register") {
        s.allow_register = v == "true" || v == "1";
    }
    if let Some(v) = map.get("default_allow_multi_subnet") {
        s.default_allow_multi_subnet = v == "true" || v == "1";
    }
    if let Some(v) = map.get("require_email_verify") {
        s.require_email_verify = v == "true" || v == "1";
    }
    if let Some(v) = map.get("default_network_cidr") {
        if !v.is_empty() {
            s.default_network_cidr = v.clone();
        }
    }
    if let Some(v) = map.get("relay_rate_limit_kbps") {
        s.relay_rate_limit_kbps = v.parse().unwrap_or(0);
    }
    if let Some(v) = map.get("smtp_host") {
        s.smtp_host = v.clone();
    }
    if let Some(v) = map.get("smtp_port") {
        s.smtp_port = v.parse().unwrap_or(465);
    }
    if let Some(v) = map.get("smtp_username") {
        s.smtp_username = v.clone();
    }
    if let Some(v) = map.get("smtp_password") {
        s.smtp_password = v.clone();
    }
    if let Some(v) = map.get("smtp_from") {
        s.smtp_from = v.clone();
    }
    if let Some(v) = map.get("smtp_tls") {
        s.smtp_tls = v != "false" && v != "0";
    }
    Ok(s)
}

pub async fn write_audit(
    pool: &SqlitePool,
    actor_id: Option<&str>,
    action: &str,
    target: &str,
    ip: &str,
) {
    let id = uuid::Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let _ = sqlx::query(
        "INSERT INTO audit_logs (id, actor_id, action, target, ip, created_at) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(actor_id)
    .bind(action)
    .bind(target)
    .bind(ip)
    .bind(now)
    .execute(pool)
    .await;
}

/// 在给定 CIDR 网段内分配未被占用的虚拟 IPv4 地址
/// 房主 (is_host=true) 默认分配网段第一位 .1；普通成员从 .2 开始顺序分配
pub async fn allocate_virtual_ip(
    pool: &SqlitePool,
    network_id: &str,
    cidr: &str,
    is_host: bool,
) -> Result<String> {
    let net = ipnetwork::Ipv4Network::from_str(cidr)
        .unwrap_or_else(|_| ipnetwork::Ipv4Network::from_str("10.144.0.0/24").unwrap());
    let used: Vec<(String,)> =
        sqlx::query_as("SELECT virtual_ip FROM devices WHERE network_id = ?")
            .bind(network_id)
            .fetch_all(pool)
            .await?;
    let used_set: std::collections::HashSet<String> = used.into_iter().map(|r| r.0).collect();

    if is_host {
        let host_ip = Ipv4Addr::from(u32::from(net.network()).saturating_add(1)).to_string();
        if !used_set.contains(&host_ip) {
            return Ok(host_ip);
        }
    }

    // 普通成员跳过 .0 和 .1 (房主默认使用 .1)
    let start = u32::from(net.network()).saturating_add(2);
    let end = u32::from(net.broadcast()).saturating_sub(1);
    for ip_int in start..=end {
        let candidate = Ipv4Addr::from(ip_int).to_string();
        if !used_set.contains(&candidate) {
            return Ok(candidate);
        }
    }
    anyhow::bail!("no available virtual IP in cidr {}", cidr)
}
