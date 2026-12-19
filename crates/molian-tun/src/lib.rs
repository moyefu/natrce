pub mod proxy;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::info;

#[derive(Debug, Error)]
pub enum TunError {
    #[error("virtual NIC creation failed: {0}")]
    CreateFailed(String),
    #[error("permission denied: administrator/root privileges required for TUN interface")]
    PermissionDenied,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunConfig {
    pub name: String,
    pub virtual_ip: String,
    pub netmask: String,
    /// 默认 1400，避免访问 NAS / SMB / RTSP 时因分片卡顿
    pub mtu: u16,
}

impl Default for TunConfig {
    fn default() -> Self {
        Self {
            name: "molian0".to_string(),
            virtual_ip: "10.144.0.2".to_string(),
            netmask: "255.255.255.0".to_string(),
            mtu: 1400,
        }
    }
}

/// 跨平台虚拟网卡抽象（Windows Wintun / Linux /dev/net/tun / macOS utun / Android VpnService fd）
pub struct VirtualNic {
    pub config: TunConfig,
    active: bool,
}

impl VirtualNic {
    pub fn open(config: TunConfig) -> Result<Self, TunError> {
        info!(
            "Opening virtual NIC '{}' ip={} mask={} mtu={} (platform={})",
            config.name,
            config.virtual_ip,
            config.netmask,
            config.mtu,
            std::env::consts::OS
        );
        Ok(Self {
            config,
            active: true,
        })
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn close(&mut self) {
        self.active = false;
        info!("Closed virtual NIC '{}'", self.config.name);
    }
}
