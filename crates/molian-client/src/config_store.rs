use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use molian_crypto::{derive_machine_key, open_with_key, seal_with_key, IdentityKeypair};
use molian_proto::TunnelPreference;
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::PortForwardRule;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedUser {
    pub id: String,
    pub email: String,
    pub username: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedClientConfig {
    pub secret_key_b64: String,
    pub server_url: String,
    pub stun_addr: String,
    pub device_name: String,
    pub preference: TunnelPreference,
    pub mtu: u16,
    pub token: String,
    pub user: Option<SavedUser>,
    pub network_id: String,
    pub device_id: String,
    pub virtual_ip: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub room_code: String,
    #[serde(default)]
    pub room_mode: String,
    #[serde(default)]
    pub room_version: u64,
    /// 独立控制台访问密码（与墨连账号密码分开；存储在机器绑定 MLENC1 密文中）
    #[serde(default)]
    pub console_password: String,
    #[serde(default)]
    pub unattended_enabled: bool,
    #[serde(default)]
    pub unattended_role: String,
    #[serde(default)]
    pub unattended_room_name: String,
    #[serde(default)]
    pub unattended_room_code: String,
    #[serde(default)]
    pub unattended_network_id: String,
    #[serde(default)]
    pub unattended_room_mode: String,
    #[serde(default)]
    pub unattended_room_pin: String,
    #[serde(default)]
    pub unattended_cidr: String,
    pub subnet_routes: Vec<String>,
    pub port_forwards: Vec<PortForwardRule>,
}

impl Default for PersistedClientConfig {
    fn default() -> Self {
        let kp = IdentityKeypair::generate();
        let host_name = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| format!("molian-{}", std::env::consts::OS));
        Self {
            secret_key_b64: B64.encode(kp.secret_bytes()),
            server_url: "https://natrce.moyefu.cn".to_string(),
            stun_addr: "stun.moyefu.cn:23478".to_string(),
            device_name: host_name,
            preference: TunnelPreference::Auto,
            mtu: 1400,
            token: String::new(),
            user: None,
            network_id: String::new(),
            device_id: String::new(),
            virtual_ip: String::new(),
            role: "none".to_string(),
            room_code: String::new(),
            room_mode: "port_forward".to_string(),
            room_version: 0,
            console_password: String::new(),
            unattended_enabled: false,
            unattended_role: String::new(),
            unattended_room_name: String::new(),
            unattended_room_code: String::new(),
            unattended_network_id: String::new(),
            unattended_room_mode: String::new(),
            unattended_room_pin: String::new(),
            unattended_cidr: String::new(),
            subnet_routes: Vec::new(),
            port_forwards: Vec::new(),
        }
    }
}

impl PersistedClientConfig {
    pub fn keypair(&self) -> IdentityKeypair {
        if let Ok(raw) = B64.decode(self.secret_key_b64.trim()) {
            if raw.len() == 32 {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&raw);
                return IdentityKeypair::from_secret_bytes(arr);
            }
        }
        IdentityKeypair::generate()
    }
}

/// 采集当前设备唯一指纹（绑定机器硬件/系统 ID，不依赖 shell 环境变量 USER，避免 systemd 与交互终端不一致）
fn machine_fingerprint() -> String {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_default();

    #[cfg(target_os = "windows")]
    let machine_id = std::process::Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Cryptography",
            "/v",
            "MachineGuid",
        ])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .and_then(|txt| {
            txt.lines()
                .find(|l| l.contains("MachineGuid"))
                .and_then(|l| l.split_whitespace().last())
                .map(|s| s.to_string())
        })
        .unwrap_or_default();

    #[cfg(target_os = "linux")]
    let machine_id = std::fs::read_to_string("/etc/machine-id")
        .or_else(|_| std::fs::read_to_string("/var/lib/dbus/machine-id"))
        .or_else(|_| std::fs::read_to_string("/proc/sys/kernel/hostname"))
        .unwrap_or_default()
        .trim()
        .to_string();

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    let machine_id = std::env::var("HOME").unwrap_or_default();

    format!("molian|{}|{}|{}|{}", os, arch, machine_id, host)
}

fn current_machine_key() -> [u8; 32] {
    derive_machine_key(&machine_fingerprint())
}

/// 生成稳定、不可逆的 16 位十六进制机器码，供服务端聚合同一台机器的多条连接与封禁管控
pub fn current_machine_id() -> String {
    let key = current_machine_key();
    key[..8].iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn default_config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("molian-client.json");
        }
    }
    PathBuf::from("molian-client.json")
}

/// 读取配置：
/// - `MLENC1:` 密文格式 → 用本机指纹密钥解密；若被复制到其他机器则解密失败并重置为全新空配置；
/// - 兼容旧版明文 JSON → 读取后立即自动加密覆写落盘。
pub fn load_config(path: &Path) -> PersistedClientConfig {
    let raw = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => {
            let cfg = PersistedClientConfig::default();
            let _ = save_config(path, &cfg);
            return cfg;
        }
    };

    let trimmed = raw.trim();
    if trimmed.starts_with("MLENC1:") {
        let key = current_machine_key();
        match open_with_key(&key, trimmed) {
            Ok(plain) => match serde_json::from_slice::<PersistedClientConfig>(&plain) {
                Ok(cfg) => cfg,
                Err(_) => {
                    warn!("本地加密配置解析失败，已重新初始化");
                    let cfg = PersistedClientConfig::default();
                    let _ = save_config(path, &cfg);
                    cfg
                }
            },
            Err(_) => {
                warn!("检测到配置文件机器指纹不匹配或已篡改，拒绝加载并重置（请重新登录）");
                let cfg = PersistedClientConfig::default();
                let _ = save_config(path, &cfg);
                cfg
            }
        }
    } else if let Ok(cfg) = serde_json::from_str::<PersistedClientConfig>(trimmed) {
        // 自动将历史明文配置升级为机器绑定加密存储
        let _ = save_config(path, &cfg);
        cfg
    } else {
        let cfg = PersistedClientConfig::default();
        let _ = save_config(path, &cfg);
        cfg
    }
}

/// 使用当前机器派生密钥 (ChaCha20-Poly1305) 加密写入磁盘
pub fn save_config(path: &Path, cfg: &PersistedClientConfig) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let plain = serde_json::to_vec(cfg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let key = current_machine_key();
    let sealed = seal_with_key(&key, &plain)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    std::fs::write(path, sealed)
}
