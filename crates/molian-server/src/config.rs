use clap::{Parser, Subcommand};
use molian_proto::ServerMode;

#[derive(Debug, Clone, Parser)]
#[command(name = "molian-server", version, about = "墨连 (MoLian) P2P 信令与控制面板服务端")]
pub struct ServerConfig {
    #[command(subcommand)]
    pub command: Option<ServiceCommand>,

    /// HTTP + WebSocket + Web 面板监听地址
    #[arg(long, env = "MOLIAN_LISTEN", default_value = "0.0.0.0:28681", global = true)]
    pub listen: String,

    /// UDP STUN / 打洞探测端口
    #[arg(long, env = "MOLIAN_UDP_PORT", default_value_t = 3478, global = true)]
    pub udp_port: u16,

    /// 对外公布的 STUN 域名或 IP（双域名部署时填 stun.moyefu.cn，留空则客户端默认使用信令域名同源主机）
    #[arg(long, env = "MOLIAN_STUN_HOST", default_value = "", global = true)]
    pub stun_host: String,

    /// SQLite 数据库文件路径
    #[arg(long, env = "MOLIAN_DB", default_value = "molian-server.db", global = true)]
    pub db: String,

    /// 运行模式: public (强制禁用中转, 如 natrce.moyefu.cn) | self_hosted (支持辅助中转开关)
    #[arg(long, env = "MOLIAN_MODE", default_value = "self_hosted", global = true)]
    pub mode: String,

    /// JWT 签名密钥（留空则自动从数据库读取或随机生成持久化）
    #[arg(long, env = "MOLIAN_JWT_SECRET", global = true)]
    pub jwt_secret: Option<String>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum ServiceCommand {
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
    /// 查看服务端版本与构建平台信息
    Version,
    /// 前台运行服务端（默认行为，不加子命令时等价）
    Run,
    /// 重置指定账号（用户名或邮箱）的登录密码
    ResetAdmin {
        /// 用户名或邮箱
        account: String,
        /// 新密码
        password: String,
    },
    /// 查看服务端配置与数据库统计摘要
    Info,
}

impl ServerConfig {
    pub fn server_mode(&self) -> ServerMode {
        ServerMode::parse(&self.mode)
    }
}
