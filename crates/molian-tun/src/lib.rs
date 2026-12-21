pub mod proxy;

use std::net::Ipv4Addr;
use std::str::FromStr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::{error, info};

#[derive(Debug, Error)]
pub enum TunError {
    #[error("创建虚拟网卡失败: {0}")]
    CreateFailed(String),
    #[error("权限不足：创建虚拟网卡需要管理员(Windows)/root(Linux)权限")]
    PermissionDenied,
    #[error("Windows 缺少 Wintun 驱动文件：请将官方 wintun.dll 放到客户端同目录后重试 ({0})")]
    MissingDriver(String),
    #[error("虚拟 IP 或子网掩码无效: {0}")]
    InvalidAddress(String),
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

/// 跨平台真实虚拟网卡封装（基于 tun-rs：Linux /dev/net/tun、Windows Wintun、macOS utun）
pub struct VirtualNic {
    pub config: TunConfig,
    device: Option<Arc<tun_rs::SyncDevice>>,
}

impl VirtualNic {
    pub fn open(config: TunConfig) -> Result<Self, TunError> {
        let ip = Ipv4Addr::from_str(config.virtual_ip.trim())
            .map_err(|e| TunError::InvalidAddress(format!("ip={} ({})", config.virtual_ip, e)))?;
        let mask = Ipv4Addr::from_str(config.netmask.trim())
            .map_err(|e| TunError::InvalidAddress(format!("mask={} ({})", config.netmask, e)))?;

        let builder = tun_rs::DeviceBuilder::new()
            .name(&config.name)
            .ipv4(ip, mask, None)
            .mtu(config.mtu);

        match builder.build_sync() {
            Ok(dev) => {
                info!(
                    "已创建真实虚拟网卡 '{}' ip={} mask={} mtu={} (platform={})",
                    config.name,
                    config.virtual_ip,
                    config.netmask,
                    config.mtu,
                    std::env::consts::OS
                );
                Ok(Self {
                    config,
                    device: Some(Arc::new(dev)),
                })
            }
            Err(e) => {
                let msg = e.to_string();
                let low = msg.to_ascii_lowercase();
                error!("创建虚拟网卡 '{}' 失败: {}", config.name, msg);
                if low.contains("wintun") || low.contains("module") || low.contains("dll") {
                    Err(TunError::MissingDriver(msg))
                } else if low.contains("permission")
                    || low.contains("operation not permitted")
                    || low.contains("access is denied")
                    || low.contains("errno 1")
                    || low.contains("errno 13")
                {
                    Err(TunError::PermissionDenied)
                } else {
                    Err(TunError::CreateFailed(msg))
                }
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.device.is_some()
    }

    /// 克隆底层 SyncDevice 句柄，供数据面收发线程并行使用
    pub fn device_handle(&self) -> Option<Arc<tun_rs::SyncDevice>> {
        self.device.clone()
    }

    pub fn close(&mut self) {
        if self.device.take().is_some() {
            info!("已关闭虚拟网卡 '{}'", self.config.name);
        }
    }
}
