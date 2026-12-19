use clap::Parser;
use molian_proto::ServerMode;

#[derive(Debug, Clone, Parser)]
#[command(name = "molian-server", about = "墨连 (MoLian) P2P 信令与控制面板服务端")]
pub struct ServerConfig {
    /// HTTP + WebSocket + Web 面板监听地址
    #[arg(long, env = "MOLIAN_LISTEN", default_value = "0.0.0.0:28681")]
    pub listen: String,

    /// UDP STUN / 打洞探测端口
    #[arg(long, env = "MOLIAN_UDP_PORT", default_value_t = 3478)]
    pub udp_port: u16,

    /// SQLite 数据库文件路径
    #[arg(long, env = "MOLIAN_DB", default_value = "molian-server.db")]
    pub db: String,

    /// 运行模式: public (强制禁用中转, 如 natrce.moyefu.cn) | self_hosted (支持辅助中转开关)
    #[arg(long, env = "MOLIAN_MODE", default_value = "self_hosted")]
    pub mode: String,

    /// JWT 签名密钥（留空则自动从数据库读取或随机生成持久化）
    #[arg(long, env = "MOLIAN_JWT_SECRET")]
    pub jwt_secret: Option<String>,
}

impl ServerConfig {
    pub fn server_mode(&self) -> ServerMode {
        ServerMode::parse(&self.mode)
    }
}
