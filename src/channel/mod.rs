//! 通信通道抽象与线程模型（对应 Python 版 core/channel*.py）。
//!
//! 每个会话的 I/O 都在独立线程中执行，通过 `crossbeam_channel` 与 UI 线程通信：
//! UI -> 线程：`ChannelCommand`；线程 -> UI：`ChannelEvent`。

mod mqtt;
pub mod serial;
mod tcp;
mod udp;

use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender};

use crate::model::{ChannelKind, ChannelStatus, Subscription};
pub use mqtt::MqttOptions;
pub use serial::SerialOptions;
pub use tcp::TcpClientOptions;
pub use udp::UdpOptions;

#[derive(Clone, Debug)]
pub enum ChannelEvent {
    /// 状态变化。
    Status(ChannelStatus),
    /// 收到数据（已按粘包策略重组）。
    Data {
        data: Vec<u8>,
        peer: Option<String>,
        topic: Option<String>,
    },
    /// 错误描述。
    Error(String),
    /// 普通日志。
    Log { level: LogLevel, message: String },
    /// TCP 服务端已连接客户端列表变化。
    Peers(Vec<String>),
    /// MQTT 订阅列表变化。
    Subscriptions(Vec<Subscription>),
    /// 线程已退出（连接关闭 / 服务停止）。
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Info => "INFO",
            LogLevel::Warn => "WARN",
            LogLevel::Error => "ERROR",
        }
    }
}

#[derive(Clone, Debug)]
pub enum ChannelCommand {
    Send {
        data: Vec<u8>,
        target: Option<String>,
    },
    Close,
    Subscribe {
        topic: String,
        qos: u8,
    },
    Unsubscribe {
        topic: String,
    },
    SetPublish {
        topic: String,
        qos: u8,
        retain: bool,
    },
}

/// 通道句柄：持有命令发送端与事件接收端。
pub struct Channel {
    pub kind: ChannelKind,
    pub commands: Sender<ChannelCommand>,
    pub events: Receiver<ChannelEvent>,
    /// 是否支持多客户端定向发送（TCP 服务端）
    pub supports_peers: bool,
    /// 是否支持运行期订阅（MQTT）
    pub supports_subscriptions: bool,
    handles: Vec<JoinHandle<()>>,
}

impl Channel {
    pub fn send(&self, data: Vec<u8>, target: Option<String>) {
        let _ = self.commands.send(ChannelCommand::Send { data, target });
    }

    pub fn close(&self) {
        let _ = self.commands.send(ChannelCommand::Close);
    }

    pub fn subscribe(&self, topic: impl Into<String>, qos: u8) {
        let _ = self.commands.send(ChannelCommand::Subscribe {
            topic: topic.into(),
            qos,
        });
    }

    pub fn unsubscribe(&self, topic: impl Into<String>) {
        let _ = self.commands.send(ChannelCommand::Unsubscribe {
            topic: topic.into(),
        });
    }

    pub fn set_publish(&self, topic: impl Into<String>, qos: u8, retain: bool) {
        let _ = self.commands.send(ChannelCommand::SetPublish {
            topic: topic.into(),
            qos,
            retain,
        });
    }

    /// 等待所有工作线程退出（关闭时调用；有超时语义的通道会尽快返回）。
    pub fn join(&mut self) {
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

/// 按会话类型与配置创建通道。
pub fn open(kind: ChannelKind, cfg: &serde_json::Map<String, serde_json::Value>) -> Channel {
    match kind {
        ChannelKind::Serial => serial::open(SerialOptions::from_cfg(cfg)),
        ChannelKind::TcpClient => tcp::open_client(TcpClientOptions::from_cfg(cfg)),
        ChannelKind::TcpServer => tcp::open_server(TcpClientOptions::from_cfg(cfg)),
        ChannelKind::Udp => udp::open(UdpOptions::from_cfg(cfg)),
        ChannelKind::Mqtt => mqtt::open(MqttOptions::from_cfg(cfg)),
    }
}

/// 便捷读取配置字符串。
pub(crate) fn cfg_str(
    cfg: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    default: &str,
) -> String {
    cfg.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or(default)
        .to_owned()
}

pub(crate) fn cfg_u64(
    cfg: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    default: u64,
) -> u64 {
    cfg.get(key)
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        })
        .unwrap_or(default)
}

pub(crate) fn cfg_bool(
    cfg: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    default: bool,
) -> bool {
    cfg.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}
