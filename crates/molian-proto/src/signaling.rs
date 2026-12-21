use serde::{Deserialize, Serialize};

use crate::types::{NatType, TunnelPreference};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerEndpointInfo {
    pub device_id: String,
    pub short_id: u64,
    pub name: String,
    pub virtual_ip: String,
    pub public_key: String,
    pub nat_type: NatType,
    pub public_addrs: Vec<String>,
    pub lan_addrs: Vec<String>,
    pub ipv6_addrs: Vec<String>,
    pub subnet_routes: Vec<String>,
    pub online: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientSignal {
    /// 客户端鉴权并加入信令通道
    Hello {
        token: String,
        device_id: String,
        network_id: String,
        public_key: String,
        nat_type: NatType,
        public_addrs: Vec<String>,
        lan_addrs: Vec<String>,
        ipv6_addrs: Vec<String>,
        preference: TunnelPreference,
        #[serde(default)]
        room_version: Option<u64>,
    },
    /// 心跳上报最新网络状态
    Heartbeat {
        nat_type: NatType,
        public_addrs: Vec<String>,
        lan_addrs: Vec<String>,
        ipv6_addrs: Vec<String>,
    },
    /// 请求服务端协调与目标节点的 P2P 打洞
    PunchRequest {
        target_device_id: String,
        nonce: u64,
        candidate_addrs: Vec<String>,
        preference: TunnelPreference,
    },
    /// 回复打洞协调
    PunchAnswer {
        target_device_id: String,
        nonce: u64,
        candidate_addrs: Vec<String>,
    },
    /// 通过信令转发 E2EE 中转包（仅自建服务端开启 allow_relay 时有效）
    RelayPacket {
        target_device_id: String,
        /// Base64 编码的加密 Frame
        payload_b64: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerSignal {
    Welcome {
        device_id: String,
        short_id: u64,
        virtual_ip: String,
        network_cidr: String,
        server_mode: String,
        relay_enabled: bool,
        #[serde(default)]
        room_version: u64,
        peers: Vec<PeerEndpointInfo>,
    },
    RoomClosed {
        reason: String,
        message: String,
    },
    PeerUpdated {
        peer: PeerEndpointInfo,
    },
    PeerOffline {
        device_id: String,
    },
    PunchOffer {
        from_device_id: String,
        from_short_id: u64,
        nonce: u64,
        candidate_addrs: Vec<String>,
        preference: TunnelPreference,
        start_at_ms: i64,
    },
    PunchResponse {
        from_device_id: String,
        nonce: u64,
        candidate_addrs: Vec<String>,
        start_at_ms: i64,
    },
    RelayPacket {
        from_device_id: String,
        payload_b64: String,
    },
    Error {
        code: String,
        message: String,
    },
}
