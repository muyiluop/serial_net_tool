//! 全局配置与会话持久化（对应 Python 版 core/config.py）。
//!
//! 配置文件路径与结构沿用 Python 版（`~/.serial_net_tool/config.json`），
//! 因此可以直接读取旧版本配置。

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::model::Session;

pub struct Config {
    pub path: PathBuf,
    pub data: Map<String, Value>,
}

impl Config {
    pub fn default_path() -> PathBuf {
        config_dir().join("config.json")
    }

    pub fn load() -> Self {
        Self::load_from(Self::default_path())
    }

    pub fn load_from(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref().to_path_buf();
        let mut data = default_data();
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&text)
        {
            for (k, v) in obj {
                data.insert(k, v);
            }
        }
        Config { path, data }
    }

    pub fn save(&self) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&Value::Object(self.data.clone())) {
            let _ = std::fs::write(&self.path, text);
        }
    }

    pub fn get<'a>(&'a self, key: &str) -> Option<&'a Value> {
        self.data.get(key)
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.data.insert(key.to_owned(), value);
        self.save();
    }

    pub fn set_without_save(&mut self, key: &str, value: Value) {
        self.data.insert(key.to_owned(), value);
    }

    pub fn get_str(&self, key: &str, default: &str) -> String {
        self.data
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or(default)
            .to_owned()
    }

    pub fn get_bool(&self, key: &str, default: bool) -> bool {
        self.data
            .get(key)
            .and_then(|v| v.as_bool())
            .unwrap_or(default)
    }

    pub fn get_u64(&self, key: &str, default: u64) -> u64 {
        self.data
            .get(key)
            .and_then(|v| v.as_u64())
            .or_else(|| {
                self.data
                    .get(key)
                    .and_then(|v| v.as_i64())
                    .map(|v| v.max(0) as u64)
            })
            .unwrap_or(default)
    }

    pub fn get_array(&self, key: &str) -> Vec<Value> {
        self.data
            .get(key)
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
    }

    pub fn sessions(&self) -> Vec<Session> {
        self.get_array("sessions")
            .into_iter()
            .filter_map(|v| serde_json::from_value::<Session>(v).ok())
            .collect()
    }

    pub fn set_sessions(&mut self, sessions: &[Session]) {
        let value = serde_json::to_value(sessions).unwrap_or(Value::Array(vec![]));
        self.set("sessions", value);
    }

    pub fn export_file(&self, path: impl AsRef<Path>) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&Value::Object(self.data.clone()))
            .map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| e.to_string())
    }

    /// 导入配置：只接受 JSON 对象，导入后写回磁盘。
    pub fn import_file(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let Value::Object(obj) = parsed else {
            return Err("config root must be a JSON object".into());
        };
        let mut merged = default_data();
        for (k, v) in obj {
            merged.insert(k, v);
        }
        self.data = merged;
        self.save();
        Ok(())
    }
}

fn default_data() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("language".into(), Value::String("zh".into()));
    m.insert("theme".into(), Value::String("dark".into()));
    m.insert("telemetry".into(), Value::Bool(false));
    m.insert("rx_timestamp".into(), Value::Bool(false));
    m.insert("tx_newline".into(), Value::Bool(true));
    m.insert("default_encoding".into(), Value::String("utf-8".into()));
    m.insert("sessions".into(), Value::Array(vec![]));
    m.insert("autoreply_rules".into(), Value::Array(vec![]));
    m.insert("packet_records".into(), Value::Array(vec![]));
    m.insert("disabled_plugins".into(), Value::Array(vec![]));
    m.insert("log_max_lines".into(), Value::from(5000));
    m.insert("log_wrap".into(), Value::Bool(true));
    m.insert("log_filter_dir".into(), Value::String("both".into()));
    m
}

/// `~/.serial_net_tool`：Windows 用 USERPROFILE，其它平台用 HOME。
pub fn config_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".serial_net_tool")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_roundtrip() {
        let dir = std::env::temp_dir().join(format!("snt_cfg_{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let mut cfg = Config::load_from(&path);
        assert_eq!(cfg.get_str("language", "zh"), "zh");
        assert_eq!(cfg.get_u64("log_max_lines", 0), 5000);
        cfg.set("language", Value::String("en".into()));
        let reloaded = Config::load_from(&path);
        assert_eq!(reloaded.get_str("language", "zh"), "en");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sessions_survive_serialization() {
        let mut cfg = Config::load_from(std::env::temp_dir().join("snt_unused.json"));
        let session = Session::new(crate::model::ChannelKind::Udp, "UDP 1".into());
        cfg.set_sessions(std::slice::from_ref(&session));
        let sessions = cfg.sessions();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].kind.code(), "udp");
    }
}
