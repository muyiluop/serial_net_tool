//! 结构化通信日志（对应 Python 版 core/log_store.py）。
//!
//! - 有界存储（超过上限丢弃最旧记录）
//! - 记录保存原始字节，展示/导出时才渲染
//! - 支持 TXT / CSV / Hex dump 三种导出

use std::collections::VecDeque;

use chrono::{DateTime, Local};

use crate::util;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    Tx,
    Rx,
    /// 系统事件（连接状态、错误提示等），不计入收发字节数。
    Sys,
}

impl Direction {
    pub fn code(self) -> &'static str {
        match self {
            Direction::Tx => "tx",
            Direction::Rx => "rx",
            Direction::Sys => "sys",
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Direction::Tx => "TX",
            Direction::Rx => "RX",
            Direction::Sys => "SYS",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LogRecord {
    pub direction: Direction,
    /// 展示文本（按写入时的 Hex/ASCII 模式渲染）
    pub text: String,
    /// 原始字节，用于 Hex 导出与字节统计
    pub raw: Vec<u8>,
    pub ts: DateTime<Local>,
    /// TCP 对端 / 来源
    pub peer: String,
    /// MQTT 主题
    pub topic: String,
    /// 可选事件标记（如 "file"）
    pub tag: String,
}

impl LogRecord {
    pub fn new(direction: Direction, text: impl Into<String>, raw: Vec<u8>) -> Self {
        Self {
            direction,
            text: text.into(),
            raw,
            ts: util::now(),
            peer: String::new(),
            topic: String::new(),
            tag: String::new(),
        }
    }

    pub fn with_peer(mut self, peer: impl Into<String>) -> Self {
        self.peer = peer.into();
        self
    }

    pub fn with_topic(mut self, topic: impl Into<String>) -> Self {
        self.topic = topic.into();
        self
    }
}

pub struct LogStore {
    max: usize,
    records: VecDeque<LogRecord>,
    rx_bytes: u64,
    tx_bytes: u64,
}

impl LogStore {
    pub fn new(max_lines: usize) -> Self {
        Self {
            max: max_lines.max(1),
            records: VecDeque::new(),
            rx_bytes: 0,
            tx_bytes: 0,
        }
    }

    pub fn max_lines(&self) -> usize {
        self.max
    }

    pub fn set_max_lines(&mut self, n: usize) {
        let n = n.max(1);
        if n == self.max {
            return;
        }
        self.max = n;
        while self.records.len() > n {
            self.records.pop_front();
        }
    }

    pub fn add(&mut self, record: LogRecord) {
        match record.direction {
            Direction::Rx => self.rx_bytes += record.raw.len() as u64,
            Direction::Tx => self.tx_bytes += record.raw.len() as u64,
            Direction::Sys => {}
        }
        if self.records.len() == self.max {
            self.records.pop_front();
        }
        self.records.push_back(record);
    }

    pub fn clear(&mut self) {
        self.records.clear();
        self.rx_bytes = 0;
        self.tx_bytes = 0;
    }

    pub fn rx_bytes(&self) -> u64 {
        self.rx_bytes
    }

    pub fn tx_bytes(&self) -> u64 {
        self.tx_bytes
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn all(&self) -> &VecDeque<LogRecord> {
        &self.records
    }

    /// 按方向/关键字/时间过滤。
    pub fn filtered(
        &self,
        direction: Option<Direction>,
        query: &str,
        since: Option<DateTime<Local>>,
        until: Option<DateTime<Local>>,
    ) -> Vec<&LogRecord> {
        let q = query.to_lowercase();
        self.records
            .iter()
            .filter(|r| {
                if let Some(d) = direction
                    && r.direction != d
                {
                    return false;
                }
                if let Some(t) = since
                    && r.ts < t
                {
                    return false;
                }
                if let Some(t) = until
                    && r.ts > t
                {
                    return false;
                }
                if !q.is_empty()
                    && !r.text.to_lowercase().contains(&q)
                    && !r.peer.to_lowercase().contains(&q)
                    && !r.topic.to_lowercase().contains(&q)
                {
                    return false;
                }
                true
            })
            .collect()
    }

    pub fn to_txt(&self, records: &[&LogRecord], include_ts: bool, include_dir: bool) -> String {
        let mut lines = Vec::with_capacity(records.len());
        for r in records {
            let mut parts: Vec<String> = Vec::new();
            if include_ts {
                parts.push(util::format_full(&r.ts));
            }
            if include_dir {
                parts.push(format!("[{}]", r.direction.tag()));
            }
            if !r.peer.is_empty() {
                parts.push(format!("@{}", r.peer));
            }
            if !r.topic.is_empty() {
                parts.push(format!("#{}", r.topic));
            }
            parts.push(r.text.clone());
            lines.push(parts.join(" "));
        }
        lines.join("\n")
    }

    pub fn to_csv(&self, records: &[&LogRecord], include_ts: bool, include_dir: bool) -> String {
        let mut out = String::new();
        let mut header: Vec<&str> = Vec::new();
        if include_ts {
            header.push("time");
        }
        if include_dir {
            header.push("direction");
        }
        header.extend(["peer", "topic", "text"]);
        out.push_str(&header.join(","));
        out.push('\n');
        for r in records {
            let mut row: Vec<String> = Vec::new();
            if include_ts {
                row.push(csv_escape(&util::format_full(&r.ts)));
            }
            if include_dir {
                row.push(r.direction.code().to_owned());
            }
            row.push(csv_escape(&r.peer));
            row.push(csv_escape(&r.topic));
            row.push(csv_escape(&r.text));
            out.push_str(&row.join(","));
            out.push('\n');
        }
        out
    }

    /// Hex dump：每 16 字节一行，含偏移与 ASCII 侧栏。
    pub fn to_hex(&self, records: &[&LogRecord]) -> String {
        let mut lines = Vec::new();
        for r in records {
            lines.push(format!(
                "[{}] {} {} bytes",
                util::format_full(&r.ts),
                r.direction.tag(),
                r.raw.len()
            ));
            for (off, chunk) in r.raw.chunks(16).enumerate() {
                let hexpart = chunk
                    .iter()
                    .map(|b| format!("{b:02X}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                let ascii: String = chunk
                    .iter()
                    .map(|&b| {
                        if (32..127).contains(&b) {
                            b as char
                        } else {
                            '.'
                        }
                    })
                    .collect();
                lines.push(format!("{:08X}  {:<47}  {}", off * 16, hexpart, ascii));
            }
        }
        lines.join("\n")
    }
}

fn csv_escape(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\n') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_store_drops_oldest_and_counts_bytes() {
        let mut store = LogStore::new(2);
        store.add(LogRecord::new(Direction::Rx, "a", vec![1, 2]));
        store.add(LogRecord::new(Direction::Tx, "b", vec![3]));
        store.add(LogRecord::new(Direction::Rx, "c", vec![4, 5, 6]));
        assert_eq!(store.len(), 2);
        assert_eq!(store.all()[0].text, "b");
        assert_eq!(store.rx_bytes(), 5);
        assert_eq!(store.tx_bytes(), 1);
    }

    #[test]
    fn csv_export_escapes_commas() {
        let mut store = LogStore::new(10);
        store.add(LogRecord::new(Direction::Tx, "a,b", vec![]));
        let recs: Vec<&LogRecord> = store.all().iter().collect();
        let csv = store.to_csv(&recs, false, false);
        assert!(csv.contains("\"a,b\""));
    }

    #[test]
    fn hex_dump_has_offsets_and_ascii() {
        let mut store = LogStore::new(10);
        store.add(LogRecord::new(Direction::Rx, "x", b"Hello".to_vec()));
        let recs: Vec<&LogRecord> = store.all().iter().collect();
        let dump = store.to_hex(&recs);
        assert!(dump.contains("00000000"));
        assert!(dump.contains("48 65 6C 6C 6F"));
        assert!(dump.contains("Hello"));
    }
}
