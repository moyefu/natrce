mod api;
mod auth;
mod config;
mod db;
mod email;
mod service;
mod signaling;
mod stun;
mod ui;

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use clap::Parser;
use rand::RngCore;
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::api::{build_router, AppState};
use crate::auth::RateLimiter;
use crate::config::{ServerConfig, ServiceCommand};
use crate::db::{get_setting, init_pool, set_setting};
use crate::service::handle_service_command;
use crate::signaling::SignalingHub;
use crate::stun::run_stun_server;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cfg = ServerConfig::parse();
    if let Some(ref cmd) = cfg.command {
        if !matches!(cmd, ServiceCommand::Run) {
            return handle_service_command(cmd, &cfg);
        }
    }
    let forced_mode = cfg.server_mode();
    let pool = init_pool(&cfg.db).await?;

    let jwt_secret = match cfg.jwt_secret {
        Some(s) if !s.trim().is_empty() => s,
        _ => {
            if let Some(existing) = get_setting(&pool, "jwt_secret").await? {
                existing
            } else {
                let mut bytes = [0u8; 32];
                rand::rngs::OsRng.fill_bytes(&mut bytes);
                let generated = hex::encode(bytes);
                set_setting(&pool, "jwt_secret", &generated).await?;
                generated
            }
        }
    };

    let mut setup_bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut setup_bytes);
    let setup_token = hex::encode(setup_bytes);

    let user_count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM users")
        .fetch_one(&pool)
        .await
        .unwrap_or((0,));
    if user_count.0 == 0 {
        info!("========================================================");
        info!("首次启动：尚未检测到管理员账号，请访问 Web 面板完成初始化");
        info!("初始化 Setup Token: {}", setup_token);
        info!("========================================================");
    }

    let stun_addr: SocketAddr = format!("0.0.0.0:{}", cfg.udp_port).parse()?;
    tokio::spawn(async move {
        if let Err(e) = run_stun_server(stun_addr).await {
            tracing::error!("STUN server failed: {}", e);
        }
    });

    let state = AppState {
        pool,
        hub: Arc::new(SignalingHub::default()),
        limiter: Arc::new(RateLimiter::default()),
        jwt_secret,
        forced_mode,
        stun_host: cfg.stun_host.clone(),
        stun_port: cfg.udp_port,
        setup_token,
    };

    let app = build_router(state);
    let listen_addr: SocketAddr = cfg.listen.parse()?;
    info!(
        "墨连 (MoLian) Server started | mode={} | http/ws={} | stun_udp={}",
        forced_mode.as_str(),
        listen_addr,
        cfg.udp_port
    );

    let listener = tokio::net::TcpListener::bind(listen_addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}
