use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tracing::{info, warn};

/// 无虚拟网卡兜底：启动本地 TCP 端口映射（将 127.0.0.1:local_port 转发至目标 virtual_ip:remote_port）
pub async fn spawn_tcp_forwarder(
    bind_addr: String,
    target_addr: String,
) -> std::io::Result<JoinHandle<()>> {
    let listener = TcpListener::bind(&bind_addr).await?;
    info!("TCP forwarder active: {} -> {}", bind_addr, target_addr);

    let handle = tokio::spawn(async move {
        loop {
            let (mut inbound, peer) = match listener.accept().await {
                Ok(v) => v,
                Err(e) => {
                    warn!("forwarder accept error on {}: {}", bind_addr, e);
                    break;
                }
            };
            let target = target_addr.clone();
            tokio::spawn(async move {
                match TcpStream::connect(&target).await {
                    Ok(mut outbound) => {
                        let _ = copy_bidirectional(&mut inbound, &mut outbound).await;
                    }
                    Err(e) => {
                        warn!("forwarder connect {} (from {}) failed: {}", target, peer, e);
                    }
                }
            });
        }
    });

    Ok(handle)
}
