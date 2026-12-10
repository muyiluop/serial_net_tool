//! 通道类型与状态模型（对应 Python 版 core/channel.py）。

use serde::{Deserialize, Serialize};

/// 会话类型。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Serial,
    TcpClient,
    TcpServer,
    Udp,
    Mqtt,
}

impl ChannelKind {
    pub const ALL: [ChannelKind; 5] = [
        ChannelKind::Serial,
        ChannelKind::TcpClient,
        ChannelKind::TcpServer,
        ChannelKind::Udp,
        ChannelKind::Mqtt,
    ];

    pub fn code(self) -> &'static str {
        match self {
            ChannelKind::Serial => "serial",
            ChannelKind::TcpClient => "tcp_client",
            ChannelKind::TcpServer => "tcp_server",
            ChannelKind::Udp => "udp",
            ChannelKind::Mqtt => "mqtt",
        }
    }

    pub fn from_code(code: &str) -> Option<ChannelKind> {
        ChannelKind::ALL.into_iter().find(|k| k.code() == code)
    }

    /// i18n key（同时也是默认会话名）。
    pub fn label_key(self) -> &'static str {
        self.code()
    }

    pub fn is_network(self) -> bool {
        !matches!(self, ChannelKind::Serial)
    }
}

/// 通道状态机。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ChannelStatus {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Listening,
    Error,
    Reconnecting,
}

impl ChannelStatus {
    pub fn label_key(self) -> &'static str {
        match self {
            ChannelStatus::Disconnected => "disconnected",
            ChannelStatus::Connecting => "connecting",
            ChannelStatus::Connected => "connected",
            ChannelStatus::Listening => "listening",
            ChannelStatus::Error => "error",
            ChannelStatus::Reconnecting => "reconnecting",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            ChannelStatus::Connected
                | ChannelStatus::Listening
                | ChannelStatus::Connecting
                | ChannelStatus::Reconnecting
        )
    }
}

/// 订阅项（MQTT）。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Subscription {
    pub topic: String,
    #[serde(default)]
    pub qos: u8,
}

/// 会话配置对象：与 Python 版 JSON 结构保持兼容（额外字段原样保留）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub kind: ChannelKind,
    pub name: String,
    #[serde(default)]
    pub cfg: serde_json::Map<String, serde_json::Value>,
    /// 绑定的插件协议（顶层的插件键 Python 版会整份保存，放 cfg 里会被重建丢掉）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plugins: Vec<snp_plugin_abi::Binding>,
}

impl Session {
    pub fn new(kind: ChannelKind, name: String) -> Session {
        Session {
            id: crate::util::short_id(),
            kind,
            name,
            cfg: serde_json::Map::new(),
            plugins: Vec::new(),
        }
    }

    pub fn cfg_str(&self, key: &str, default: &str) -> String {
        self.cfg
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or(default)
            .to_owned()
    }
}
