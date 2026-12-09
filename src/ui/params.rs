//! 会话参数（对应 Python 版 ui/session_config.py 的表单模型）。

use serde_json::{Map, Value};

use crate::i18n::{Lang, tr};
use crate::model::ChannelKind;

#[derive(Clone, Debug)]
pub struct PktParams {
    pub mode: String,
    pub idle_ms: u64,
    pub delimiter: String,
    pub keep_delimiter: bool,
    pub len_bytes: u8,
    pub len_endian: String,
    pub includes_header: bool,
}

impl Default for PktParams {
    fn default() -> Self {
        Self {
            mode: "none".into(),
            idle_ms: 50,
            delimiter: "0D 0A".into(),
            keep_delimiter: false,
            len_bytes: 2,
            len_endian: "big".into(),
            includes_header: false,
        }
    }
}

/// 所有会话类型的表单字段（未使用的字段不写入配置）。
#[derive(Clone, Debug)]
pub struct Params {
    // serial
    pub port: String,
    pub baud: String,
    pub bytesize: String,
    pub parity: String,
    pub stopbits: String,
    pub xonxoff: bool,
    pub rtscts: bool,
    // tcp / udp
    pub host: String,
    pub net_port: u16,
    // udp
    pub local_port: u16,
    pub broadcast: bool,
    pub multicast: bool,
    pub multicast_group: String,
    pub multicast_iface: String,
    // mqtt
    pub client_id: String,
    pub username: String,
    pub password: String,
    pub keepalive: u16,
    pub use_tls: bool,
    // 粘包
    pub pkt: PktParams,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            port: String::new(),
            baud: "115200".into(),
            bytesize: "8".into(),
            parity: "N".into(),
            stopbits: "1".into(),
            xonxoff: false,
            rtscts: false,
            host: "127.0.0.1".into(),
            net_port: 8080,
            local_port: 0,
            broadcast: false,
            multicast: false,
            multicast_group: "239.0.0.1".into(),
            multicast_iface: "0.0.0.0".into(),
            client_id: "serial_net_tool".into(),
            username: String::new(),
            password: String::new(),
            keepalive: 60,
            use_tls: false,
            pkt: PktParams::default(),
        }
    }
}

impl Params {
    pub fn from_cfg(kind: ChannelKind, cfg: &Map<String, Value>) -> Self {
        let mut p = Params::default();
        let s = |key: &str, default: &str| -> String {
            cfg.get(key)
                .and_then(|v| v.as_str())
                .unwrap_or(default)
                .to_owned()
        };
        let u = |key: &str, default: u64| -> u64 {
            cfg.get(key)
                .and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
                })
                .unwrap_or(default)
        };
        let b = |key: &str, default: bool| -> bool {
            cfg.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
        };

        p.port = s("port", "");
        p.baud = s("baud", "115200");
        p.bytesize = s("bytesize", "8");
        p.parity = s("parity", "N");
        p.stopbits = s("stopbits", "1");
        p.xonxoff = b("xonxoff", false);
        p.rtscts = b("rtscts", false);

        match kind {
            ChannelKind::Serial | ChannelKind::TcpClient | ChannelKind::Udp | ChannelKind::Mqtt => {
                p.host = s(
                    "host",
                    if kind == ChannelKind::Mqtt {
                        "test.mosquitto.org"
                    } else {
                        "127.0.0.1"
                    },
                );
            }
            ChannelKind::TcpServer => {}
        }
        p.net_port = u(
            "port",
            if kind == ChannelKind::Mqtt {
                1883
            } else {
                8080
            },
        ) as u16;
        p.local_port = u("local_port", 0) as u16;
        p.broadcast = b("broadcast", false);
        p.multicast = b("multicast", false);
        p.multicast_group = s("multicast_group", "239.0.0.1");
        p.multicast_iface = s("multicast_iface", "0.0.0.0");
        p.client_id = s("client_id", "serial_net_tool");
        p.username = s("username", "");
        p.password = s("password", "");
        p.keepalive = u("keepalive", 60) as u16;
        p.use_tls = b("use_tls", false);
        p.pkt = PktParams {
            mode: s("pkt_mode", "none"),
            idle_ms: u("pkt_idle_ms", 50),
            delimiter: s("pkt_delimiter", "0D 0A"),
            keep_delimiter: b("pkt_keep_delimiter", false),
            len_bytes: u("pkt_len_bytes", 2).clamp(1, 8) as u8,
            len_endian: s("pkt_len_endian", "big"),
            includes_header: b("pkt_len_includes_header", false),
        };
        p
    }

    /// 生成写回会话配置的字段（未使用的字段不写入）。
    pub fn apply_to(&self, kind: ChannelKind, cfg: &mut Map<String, Value>) {
        let mut put = |k: &str, v: Value| {
            cfg.insert(k.to_owned(), v);
        };
        match kind {
            ChannelKind::Serial => {
                put("port", Value::String(self.port.clone()));
                put("baud", Value::String(self.baud.clone()));
                put("bytesize", Value::String(self.bytesize.clone()));
                put("parity", Value::String(self.parity.clone()));
                put("stopbits", Value::String(self.stopbits.clone()));
                put("xonxoff", Value::Bool(self.xonxoff));
                put("rtscts", Value::Bool(self.rtscts));
            }
            ChannelKind::TcpClient => {
                put("host", Value::String(self.host.clone()));
                put("port", Value::from(self.net_port));
                self.apply_pkt(cfg);
            }
            ChannelKind::TcpServer => {
                put("port", Value::from(self.net_port));
                self.apply_pkt(cfg);
            }
            ChannelKind::Udp => {
                put("host", Value::String(self.host.clone()));
                put("port", Value::from(self.net_port));
                put("local_port", Value::from(self.local_port));
                put("broadcast", Value::Bool(self.broadcast));
                put("multicast", Value::Bool(self.multicast));
                put(
                    "multicast_group",
                    Value::String(self.multicast_group.clone()),
                );
                put(
                    "multicast_iface",
                    Value::String(self.multicast_iface.clone()),
                );
            }
            ChannelKind::Mqtt => {
                put("host", Value::String(self.host.clone()));
                put("port", Value::from(self.net_port));
                put("client_id", Value::String(self.client_id.clone()));
                put("username", Value::String(self.username.clone()));
                put("password", Value::String(self.password.clone()));
                put("keepalive", Value::from(self.keepalive));
                put("use_tls", Value::Bool(self.use_tls));
            }
        }
    }

    fn apply_pkt(&self, cfg: &mut Map<String, Value>) {
        cfg.insert("pkt_mode".into(), Value::String(self.pkt.mode.clone()));
        cfg.insert("pkt_idle_ms".into(), Value::from(self.pkt.idle_ms));
        cfg.insert(
            "pkt_delimiter".into(),
            Value::String(self.pkt.delimiter.clone()),
        );
        cfg.insert(
            "pkt_keep_delimiter".into(),
            Value::Bool(self.pkt.keep_delimiter),
        );
        cfg.insert("pkt_len_bytes".into(), Value::from(self.pkt.len_bytes));
        cfg.insert(
            "pkt_len_endian".into(),
            Value::String(self.pkt.len_endian.clone()),
        );
        cfg.insert(
            "pkt_len_includes_header".into(),
            Value::Bool(self.pkt.includes_header),
        );
    }

    /// 连接前校验；返回 i18n key，便于弹框显示本地化错误。
    pub fn validate(&self, kind: ChannelKind) -> Result<(), &'static str> {
        match kind {
            ChannelKind::Serial => {
                if self.port.trim().is_empty() {
                    return Err("err_port_required");
                }
                if self.baud.trim().parse::<u32>().is_err() {
                    return Err("err_baud");
                }
            }
            ChannelKind::TcpClient | ChannelKind::Udp | ChannelKind::Mqtt => {
                if self.host.trim().is_empty() {
                    return Err("err_host_required");
                }
                if self.net_port == 0 {
                    return Err("err_port_range");
                }
            }
            ChannelKind::TcpServer => {
                if self.net_port == 0 {
                    return Err("err_port_range");
                }
            }
        }
        if matches!(kind, ChannelKind::TcpClient | ChannelKind::TcpServer)
            && self.pkt.mode == "delimiter"
            && crate::util::hex_to_bytes(&self.pkt.delimiter).is_err()
        {
            return Err("err_delimiter");
        }
        Ok(())
    }

    /// 折叠时显示的一行摘要（串口用 8N1 记法）。
    pub fn summary(&self, kind: ChannelKind, lang: Lang) -> String {
        let parts: Vec<String> = match kind {
            ChannelKind::Serial => {
                let mut v = vec![
                    self.port.clone(),
                    self.baud.clone(),
                    format!("{}{}{}", self.bytesize, self.parity, self.stopbits),
                ];
                if self.xonxoff {
                    v.push("XON".into());
                }
                if self.rtscts {
                    v.push("RTS".into());
                }
                v
            }
            ChannelKind::TcpClient => vec![self.host.clone(), self.net_port.to_string()],
            ChannelKind::TcpServer => vec![self.net_port.to_string()],
            ChannelKind::Udp => {
                let mut v = vec![self.host.clone(), self.net_port.to_string()];
                if self.multicast {
                    v.push(format!("mcast {}", self.multicast_group));
                }
                v
            }
            ChannelKind::Mqtt => vec![self.host.clone(), self.net_port.to_string()],
        };
        let text = parts
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        if text.is_empty() {
            tr(lang, "not_configured").to_owned()
        } else {
            text
        }
    }
}

/// 会话配置 + MQTT 运行期字段合并为完整配置。
pub fn effective_cfg(
    session: &crate::model::Session,
    mqtt: &super::state::MqttUi,
) -> Map<String, Value> {
    let mut cfg = session.cfg.clone();
    if session.kind == ChannelKind::Mqtt {
        cfg.insert(
            "publish_topic".into(),
            Value::String(mqtt.publish_topic.clone()),
        );
        cfg.insert("publish_qos".into(), Value::from(mqtt.publish_qos));
        cfg.insert("publish_retain".into(), Value::Bool(mqtt.publish_retain));
        cfg.insert("lwt_enable".into(), Value::Bool(mqtt.lwt_enable));
        cfg.insert("lwt_topic".into(), Value::String(mqtt.lwt_topic.clone()));
        cfg.insert(
            "lwt_payload".into(),
            Value::String(mqtt.lwt_payload.clone()),
        );
        cfg.insert("lwt_qos".into(), Value::from(mqtt.lwt_qos));
        cfg.insert("lwt_retain".into(), Value::Bool(mqtt.lwt_retain));
        cfg.insert(
            "subscriptions".into(),
            serde_json::to_value(&mqtt.subscriptions).unwrap_or(Value::Array(vec![])),
        );
    }
    cfg
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ChannelKind;

    #[test]
    fn serial_requires_port_and_valid_baud() {
        let params = Params {
            port: String::new(),
            ..Default::default()
        };
        assert_eq!(
            params.validate(ChannelKind::Serial).unwrap_err(),
            "err_port_required"
        );
        let params = Params {
            port: "COM1".into(),
            baud: "abc".into(),
            ..Default::default()
        };
        assert_eq!(
            params.validate(ChannelKind::Serial).unwrap_err(),
            "err_baud"
        );
        let params = Params {
            port: "COM1".into(),
            ..Default::default()
        };
        assert!(params.validate(ChannelKind::Serial).is_ok());
    }

    #[test]
    fn network_channels_require_host_and_port() {
        let params = Params {
            host: String::new(),
            ..Default::default()
        };
        assert_eq!(
            params.validate(ChannelKind::TcpClient).unwrap_err(),
            "err_host_required"
        );
        let params = Params {
            host: "127.0.0.1".into(),
            net_port: 0,
            ..Default::default()
        };
        assert_eq!(
            params.validate(ChannelKind::TcpServer).unwrap_err(),
            "err_port_range"
        );
        let params = Params {
            host: "127.0.0.1".into(),
            net_port: 8080,
            ..Default::default()
        };
        assert!(params.validate(ChannelKind::TcpServer).is_ok());
        assert!(params.validate(ChannelKind::Udp).is_ok());
    }

    #[test]
    fn delimiter_must_be_hex() {
        let bad = Params {
            host: "127.0.0.1".into(),
            net_port: 9000,
            pkt: PktParams {
                mode: "delimiter".into(),
                delimiter: "ZZ".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            bad.validate(ChannelKind::TcpClient).unwrap_err(),
            "err_delimiter"
        );
        let good = Params {
            pkt: PktParams {
                mode: "delimiter".into(),
                delimiter: "0D 0A".into(),
                ..Default::default()
            },
            ..bad
        };
        assert!(good.validate(ChannelKind::TcpClient).is_ok());
    }
}
