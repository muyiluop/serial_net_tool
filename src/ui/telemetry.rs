//! 隐私遥测（对应 Python 版 core/telemetry.py）：默认关闭，仅统计匿名事件计数。

use serde_json::{Map, Value};

use crate::config::Config;

const EVENTS: &[&str] = &[
    "app_launch",
    "session_serial",
    "session_tcp_client",
    "session_tcp_server",
    "session_udp",
    "session_mqtt",
    "session_modbus",
    "tool_crc",
    "tool_checksum",
    "tool_convert",
    "tool_hex_to_file",
    "tool_autoreply",
    "file_send",
    "plugin_loaded",
];

pub struct Telemetry {
    path: std::path::PathBuf,
    data: Map<String, Value>,
}

impl Telemetry {
    pub fn load() -> Self {
        let path = crate::config::config_dir().join("telemetry.json");
        let mut data = Map::new();
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&text)
        {
            data = obj;
        }
        for event in EVENTS {
            data.entry((*event).to_owned()).or_insert(Value::from(0));
        }
        let now = crate::util::now().to_rfc3339();
        data.entry("first_launch".to_owned())
            .or_insert(Value::String(now.clone()));
        data.insert("last_launch".to_owned(), Value::String(now));
        Self { path, data }
    }

    pub fn is_enabled(&self, config: &Config) -> bool {
        config.get_bool("telemetry", false)
    }

    pub fn record(&mut self, config: &Config, event: &str, count: u64) {
        if !self.is_enabled(config) || !EVENTS.contains(&event) {
            return;
        }
        let current = self.data.get(event).and_then(|v| v.as_u64()).unwrap_or(0);
        self.data
            .insert(event.to_owned(), Value::from(current + count));
        self.data.insert(
            "last_launch".to_owned(),
            Value::String(crate::util::now().to_rfc3339()),
        );
        self.save();
    }

    pub fn clear(&mut self) {
        self.data.clear();
        for event in EVENTS {
            self.data.insert((*event).to_owned(), Value::from(0));
        }
        let now = crate::util::now().to_rfc3339();
        self.data
            .insert("first_launch".to_owned(), Value::String(now.clone()));
        self.data
            .insert("last_launch".to_owned(), Value::String(now));
        self.save();
    }

    pub fn summary(&self) -> String {
        let get = |k: &str| self.data.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
        let mut out = String::new();
        out.push_str(&format!(
            "First launch: {}\nLast launch: {}\nApp launches: {}\n\nSessions:\n",
            self.data
                .get("first_launch")
                .and_then(|v| v.as_str())
                .unwrap_or("N/A"),
            self.data
                .get("last_launch")
                .and_then(|v| v.as_str())
                .unwrap_or("N/A"),
            get("app_launch")
        ));
        for k in [
            "session_serial",
            "session_tcp_client",
            "session_tcp_server",
            "session_udp",
            "session_mqtt",
            "session_modbus",
        ] {
            out.push_str(&format!("  {k}: {}\n", get(k)));
        }
        out.push_str("\nTools:\n");
        for k in [
            "tool_crc",
            "tool_checksum",
            "tool_convert",
            "tool_hex_to_file",
            "tool_autoreply",
            "file_send",
            "plugin_loaded",
        ] {
            out.push_str(&format!("  {k}: {}\n", get(k)));
        }
        out
    }

    fn save(&self) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&Value::Object(self.data.clone())) {
            let _ = std::fs::write(&self.path, text);
        }
    }
}
