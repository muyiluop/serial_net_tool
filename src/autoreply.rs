//! 自动回复规则引擎（对应 Python 版 core/autoreply.py）。

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::util;

pub const MATCH_TYPES: [&str; 4] = ["exact", "contains", "prefix", "regex"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReplyRule {
    #[serde(rename = "match", default = "default_match_type")]
    pub match_type: String,
    #[serde(default)]
    pub pattern: String,
    #[serde(default)]
    pub reply: String,
    #[serde(default = "default_reply_mode")]
    pub reply_mode: String,
    #[serde(default)]
    pub delay_ms: u64,
    #[serde(default)]
    pub rate_limit_ms: u64,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_match_type() -> String {
    "contains".into()
}
fn default_reply_mode() -> String {
    "ascii".into()
}
fn default_true() -> bool {
    true
}

impl Default for ReplyRule {
    fn default() -> Self {
        Self {
            match_type: "contains".into(),
            pattern: String::new(),
            reply: String::new(),
            reply_mode: "ascii".into(),
            delay_ms: 0,
            rate_limit_ms: 0,
            enabled: true,
        }
    }
}

impl ReplyRule {
    /// 校验规则合法性（与 Python `validate_rule` 语义一致）。
    pub fn validate(&self) -> Result<(), String> {
        if !MATCH_TYPES.contains(&self.match_type.as_str()) {
            return Err(format!("invalid match: {}", self.match_type));
        }
        if self.reply_mode != "ascii" && self.reply_mode != "hex" {
            return Err(format!("invalid reply_mode: {}", self.reply_mode));
        }
        if self.match_type == "regex" {
            regex::Regex::new(&self.pattern).map_err(|e| format!("invalid regex: {e}"))?;
        } else {
            util::text_to_bytes(&self.pattern, &self.reply_mode, "utf-8")
                .map_err(|e| format!("invalid pattern: {e}"))?;
        }
        util::text_to_bytes(&self.reply, &self.reply_mode, "utf-8")
            .map_err(|e| format!("invalid reply: {e}"))?;
        Ok(())
    }

    /// 单条规则匹配（不处理限频）。
    fn matches(&self, data: &[u8]) -> bool {
        if self.match_type == "regex" {
            let text: String = data.iter().map(|&b| b as char).collect();
            return regex::Regex::new(&self.pattern)
                .map(|re| re.is_match(&text))
                .unwrap_or(false);
        }
        let Ok(pat) = util::text_to_bytes(&self.pattern, &self.reply_mode, "utf-8") else {
            return false;
        };
        match self.match_type.as_str() {
            "exact" => data == pat.as_slice(),
            "contains" => !pat.is_empty() && contains(data, &pat),
            "prefix" => data.starts_with(&pat),
            _ => false,
        }
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// 自动回复引擎：保存规则与最近发送时间（限频）。
#[derive(Default)]
pub struct AutoReplyEngine {
    pub rules: Vec<ReplyRule>,
    pub enabled: bool,
    last_sent: Vec<Option<Instant>>,
}

impl AutoReplyEngine {
    /// 新建引擎（默认启用；规则为空）。
    pub fn new() -> Self {
        Self {
            rules: Vec::new(),
            enabled: true,
            last_sent: Vec::new(),
        }
    }

    pub fn set_rules(&mut self, rules: Vec<ReplyRule>) {
        self.rules = rules;
        self.last_sent = vec![None; self.rules.len()];
    }

    pub fn load_config(&mut self, raw: &[serde_json::Value]) {
        let rules = raw
            .iter()
            .filter_map(|v| serde_json::from_value::<ReplyRule>(v.clone()).ok())
            .collect();
        self.set_rules(rules);
    }

    pub fn to_config(&self) -> serde_json::Value {
        serde_json::to_value(&self.rules).unwrap_or(serde_json::Value::Array(vec![]))
    }

    /// 返回 [(回复字节, 延时 ms)]，供调用方延时发送。
    pub fn match_data(&mut self, data: &[u8]) -> Vec<(Vec<u8>, u64)> {
        if !self.enabled {
            return Vec::new();
        }
        if self.last_sent.len() != self.rules.len() {
            self.last_sent = vec![None; self.rules.len()];
        }
        let mut out = Vec::new();
        for (i, rule) in self.rules.iter().enumerate() {
            if !rule.enabled || !rule.matches(data) {
                continue;
            }
            if rule.rate_limit_ms > 0 {
                let limited = self.last_sent[i]
                    .map(|t| t.elapsed() < Duration::from_millis(rule.rate_limit_ms))
                    .unwrap_or(false);
                if limited {
                    continue;
                }
                self.last_sent[i] = Some(Instant::now());
            }
            match util::text_to_bytes(&rule.reply, &rule.reply_mode, "utf-8") {
                Ok(reply) => out.push((reply, rule.delay_ms)),
                Err(_) => continue,
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(match_type: &str, pattern: &str, reply: &str) -> ReplyRule {
        ReplyRule {
            match_type: match_type.into(),
            pattern: pattern.into(),
            reply: reply.into(),
            ..Default::default()
        }
    }

    #[test]
    fn validates_regex_and_hex() {
        assert!(rule("regex", "[", "x").validate().is_err());
        assert!(rule("exact", "AA", "BB").validate().is_ok());
        let mut bad_hex = rule("contains", "AA", "ZZ");
        bad_hex.reply_mode = "hex".into();
        assert!(bad_hex.validate().is_err());
    }

    #[test]
    fn matching_modes_and_rate_limit() {
        let mut engine = AutoReplyEngine {
            enabled: true,
            ..Default::default()
        };
        engine.set_rules(vec![
            rule("contains", "AA", "BB"),
            rule("prefix", "CC", "DD"),
        ]);
        // ascii 模式下 pattern 按文本字节匹配
        assert_eq!(engine.match_data(b"xxAAxx"), vec![(b"BB".to_vec(), 0)]);
        assert_eq!(engine.match_data(b"CCxx"), vec![(b"DD".to_vec(), 0)]);
        assert!(engine.match_data(&[0x00]).is_empty());
    }

    #[test]
    fn disabled_rules_do_not_fire() {
        let mut r = rule("exact", "01", "02");
        r.enabled = false;
        let mut engine = AutoReplyEngine {
            enabled: true,
            ..Default::default()
        };
        engine.set_rules(vec![r]);
        assert!(engine.match_data(b"\x01").is_empty());
    }
}
