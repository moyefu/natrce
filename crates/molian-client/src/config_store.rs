use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use molian_crypto::IdentityKeypair;
use molian_proto::TunnelPreference;
use serde::{Deserialize, Serialize};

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
            stun_addr: "stun.moyefu.cn:3478".to_string(),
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

pub fn default_config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("molian-client.json");
        }
    }
    PathBuf::from("molian-client.json")
}

pub fn load_config(path: &Path) -> PersistedClientConfig {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => {
            let cfg = PersistedClientConfig::default();
            let _ = save_config(path, &cfg);
            cfg
        }
    }
}

pub fn save_config(path: &Path, cfg: &PersistedClientConfig) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let text = serde_json::to_string_pretty(cfg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(path, text)
}
