//! 报文记录存储（对应 Python 版 core/packet_records.py）。
//!
//! 持久化在全局配置的 `packet_records` 键下，结构保持兼容。

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::util;

pub const CONFIG_KEY: &str = "packet_records";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PacketRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub text: String,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub created: f64,
}

fn default_mode() -> String {
    "ascii".into()
}

impl PacketRecord {
    /// 用首个非空行作为默认名称。
    pub fn suggest_name(text: &str) -> String {
        for line in text.lines() {
            let name = line.split_whitespace().collect::<Vec<_>>().join(" ");
            if !name.is_empty() {
                return name.chars().take(32).collect();
            }
        }
        "record".into()
    }

    pub fn add(cfg: &mut Config, name: &str, text: &str, mode: &str) -> Option<PacketRecord> {
        if text.trim().is_empty() {
            return None;
        }
        let rec = PacketRecord {
            id: util::short_id(),
            name: if name.trim().is_empty() {
                Self::suggest_name(text)
            } else {
                name.trim().to_owned()
            },
            text: text.to_owned(),
            mode: normalize_mode(mode),
            created: util::now_secs(),
        };
        let mut items = Self::load(cfg);
        items.insert(0, rec.clone());
        save(cfg, &items);
        Some(rec)
    }

    pub fn load(cfg: &Config) -> Vec<PacketRecord> {
        cfg.get_array(CONFIG_KEY)
            .into_iter()
            .filter_map(|v| serde_json::from_value::<PacketRecord>(v).ok())
            .filter(|r| !r.text.trim().is_empty())
            .map(|mut r| {
                if r.id.is_empty() {
                    r.id = util::short_id();
                }
                if r.name.trim().is_empty() {
                    r.name = Self::suggest_name(&r.text);
                }
                r.mode = normalize_mode(&r.mode);
                r
            })
            .collect()
    }

    pub fn update(cfg: &mut Config, id: &str, name: &str, text: &str, mode: &str) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        let mut items = Self::load(cfg);
        let Some(rec) = items.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        rec.text = text.to_owned();
        rec.name = if name.trim().is_empty() {
            Self::suggest_name(text)
        } else {
            name.trim().to_owned()
        };
        rec.mode = normalize_mode(mode);
        save(cfg, &items);
        true
    }

    pub fn remove(cfg: &mut Config, id: &str) -> bool {
        let mut items = Self::load(cfg);
        let before = items.len();
        items.retain(|r| r.id != id);
        if items.len() == before {
            return false;
        }
        save(cfg, &items);
        true
    }
}

fn normalize_mode(mode: &str) -> String {
    if mode == "hex" {
        "hex".into()
    } else {
        "ascii".into()
    }
}

fn save(cfg: &mut Config, items: &[PacketRecord]) {
    let value = serde_json::to_value(items).unwrap_or(serde_json::Value::Array(vec![]));
    cfg.set(CONFIG_KEY, value);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config() -> Config {
        let path = std::env::temp_dir().join(format!("snt_rec_{}.json", util::short_id()));
        Config::load_from(path)
    }

    #[test]
    fn add_load_update_remove() {
        let mut cfg = temp_config();
        let rec = PacketRecord::add(&mut cfg, "", "01 03 00 00", "hex").unwrap();
        assert_eq!(rec.name, "01 03 00 00");
        assert_eq!(PacketRecord::load(&cfg).len(), 1);

        assert!(PacketRecord::update(
            &mut cfg,
            &rec.id,
            "读取保持寄存器",
            "01 03 00 00",
            "hex"
        ));
        let loaded = PacketRecord::load(&cfg);
        assert_eq!(loaded[0].name, "读取保持寄存器");

        assert!(PacketRecord::remove(&mut cfg, &rec.id));
        assert!(PacketRecord::load(&cfg).is_empty());
    }

    #[test]
    fn suggest_name_uses_first_non_empty_line() {
        assert_eq!(
            PacketRecord::suggest_name("\n\n  hello  world \nrest"),
            "hello world"
        );
        assert_eq!(PacketRecord::suggest_name(""), "record");
    }
}
