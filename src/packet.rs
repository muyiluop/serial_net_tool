//! 粘包/拆包重组（对应 Python 版 core/packet_reassembler.py）。
//!
//! 四种模式：
//! - none: 直通
//! - timeout: 空闲 `idle_ms` 后把缓冲区当作一帧
//! - delimiter: 按分隔符切分（可保留分隔符）
//! - length_prefix: 前 N 字节为长度头（大端/小端，长度可含头）

use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum ReasmMode {
    #[default]
    None,
    Timeout {
        idle_ms: u64,
    },
    Delimiter {
        delimiter: Vec<u8>,
        include: bool,
    },
    LengthPrefix {
        len_bytes: usize,
        little_endian: bool,
        includes_header: bool,
    },
}

pub struct PacketReassembler {
    pub mode: ReasmMode,
    buf: Vec<u8>,
    last_recv: Option<Instant>,
}

impl PacketReassembler {
    pub fn new(mode: ReasmMode) -> Self {
        Self {
            mode,
            buf: Vec::new(),
            last_recv: None,
        }
    }

    /// 由会话配置构造（与 Python `_make_reassembler` 字段一致）。
    pub fn from_cfg(cfg: &serde_json::Map<String, serde_json::Value>) -> Self {
        let mode = cfg
            .get("pkt_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("none");
        match mode {
            "timeout" => {
                let idle = cfg
                    .get("pkt_idle_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(50);
                Self::new(ReasmMode::Timeout { idle_ms: idle })
            }
            "delimiter" => {
                let delim = cfg
                    .get("pkt_delimiter")
                    .and_then(|v| v.as_str())
                    .unwrap_or("0D 0A");
                let delimiter =
                    crate::util::hex_to_bytes(delim).unwrap_or_else(|_| vec![0x0D, 0x0A]);
                let include = cfg
                    .get("pkt_keep_delimiter")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                Self::new(ReasmMode::Delimiter { delimiter, include })
            }
            "length_prefix" => {
                let len_bytes = cfg
                    .get("pkt_len_bytes")
                    .and_then(|v| v.as_u64())
                    .map(|v| v.clamp(1, 8) as usize)
                    .unwrap_or(2);
                let little_endian = cfg
                    .get("pkt_len_endian")
                    .and_then(|v| v.as_str())
                    .unwrap_or("big")
                    == "little";
                let includes_header = cfg
                    .get("pkt_len_includes_header")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                Self::new(ReasmMode::LengthPrefix {
                    len_bytes,
                    little_endian,
                    includes_header,
                })
            }
            _ => Self::new(ReasmMode::None),
        }
    }

    /// 喂入原始数据，返回拆分后的完整帧。
    pub fn on_data(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        if data.is_empty() {
            return Vec::new();
        }
        match self.mode.clone() {
            ReasmMode::None => vec![data.to_vec()],
            ReasmMode::Timeout { idle_ms } => {
                let mut frames = Vec::new();
                if !self.buf.is_empty() && self.is_idle(idle_ms) {
                    frames.push(std::mem::take(&mut self.buf));
                }
                self.buf.extend_from_slice(data);
                self.last_recv = Some(Instant::now());
                frames
            }
            ReasmMode::Delimiter { delimiter, include } => {
                self.buf.extend_from_slice(data);
                let mut frames = Vec::new();
                if delimiter.is_empty() {
                    frames.push(std::mem::take(&mut self.buf));
                    return frames;
                }
                loop {
                    let Some(idx) = find_subslice(&self.buf, &delimiter) else {
                        break;
                    };
                    let end = if include { idx + delimiter.len() } else { idx };
                    let frame = self.buf[..end].to_vec();
                    if !frame.is_empty() {
                        frames.push(frame);
                    }
                    self.buf.drain(..idx + delimiter.len());
                }
                frames
            }
            ReasmMode::LengthPrefix {
                len_bytes,
                little_endian,
                includes_header,
            } => {
                self.buf.extend_from_slice(data);
                let mut frames = Vec::new();
                loop {
                    if self.buf.len() < len_bytes {
                        break;
                    }
                    let mut header = 0usize;
                    for (i, &b) in self.buf[..len_bytes].iter().enumerate() {
                        let shift = if little_endian {
                            i * 8
                        } else {
                            (len_bytes - 1 - i) * 8
                        };
                        header |= (b as usize) << shift;
                    }
                    let payload_len = if includes_header {
                        match header.checked_sub(len_bytes) {
                            Some(v) => v,
                            None => {
                                self.buf.clear();
                                break;
                            }
                        }
                    } else {
                        header
                    };
                    let total = len_bytes + payload_len;
                    if self.buf.len() < total {
                        break;
                    }
                    frames.push(self.buf[..total].to_vec());
                    self.buf.drain(..total);
                }
                frames
            }
        }
    }

    /// timeout 模式：检查是否因空闲超时需要吐出一帧。
    pub fn check_idle(&mut self) -> Vec<Vec<u8>> {
        if let ReasmMode::Timeout { idle_ms } = self.mode
            && !self.buf.is_empty()
            && self.is_idle(idle_ms)
        {
            return self.flush();
        }
        Vec::new()
    }

    /// 取出缓冲区残留（连接关闭时调用）。
    pub fn flush(&mut self) -> Vec<Vec<u8>> {
        self.last_recv = None;
        if self.buf.is_empty() {
            Vec::new()
        } else {
            vec![std::mem::take(&mut self.buf)]
        }
    }

    pub fn reset(&mut self) {
        self.buf.clear();
        self.last_recv = None;
    }

    pub fn pending_len(&self) -> usize {
        self.buf.len()
    }

    fn is_idle(&self, idle_ms: u64) -> bool {
        self.last_recv
            .map(|t| t.elapsed() >= Duration::from_millis(idle_ms))
            .unwrap_or(false)
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_mode_passes_through() {
        let mut r = PacketReassembler::new(ReasmMode::None);
        assert_eq!(r.on_data(b"abc"), vec![b"abc".to_vec()]);
    }

    #[test]
    fn delimiter_splits_and_optionally_keeps_delimiter() {
        let mut r = PacketReassembler::new(ReasmMode::Delimiter {
            delimiter: b"\r\n".to_vec(),
            include: false,
        });
        assert_eq!(r.on_data(b"a\r"), Vec::<Vec<u8>>::new());
        assert_eq!(r.on_data(b"\nb\r\nc"), vec![b"a".to_vec(), b"b".to_vec()]);
        assert_eq!(r.flush(), vec![b"c".to_vec()]);

        let mut keep = PacketReassembler::new(ReasmMode::Delimiter {
            delimiter: b"\n".to_vec(),
            include: true,
        });
        assert_eq!(
            keep.on_data(b"x\ny\n"),
            vec![b"x\n".to_vec(), b"y\n".to_vec()]
        );
    }

    #[test]
    fn length_prefix_handles_partial_frames() {
        let mut r = PacketReassembler::new(ReasmMode::LengthPrefix {
            len_bytes: 1,
            little_endian: false,
            includes_header: false,
        });
        assert!(r.on_data(&[3, 1]).is_empty());
        // 长度头 3，帧总长 4：缓冲 [3,1,2,3,9] -> 帧 [3,1,2,3]，余 [9]
        assert_eq!(r.on_data(&[2, 3, 9]), vec![vec![3, 1, 2, 3]]);
        assert_eq!(r.flush(), vec![vec![9]]);
    }

    #[test]
    fn length_prefix_includes_header() {
        let mut r = PacketReassembler::new(ReasmMode::LengthPrefix {
            len_bytes: 2,
            little_endian: false,
            includes_header: true,
        });
        // 长度头 0x0005 表示整帧 5 字节（含 2 字节头）
        assert_eq!(
            r.on_data(&[0, 5, 0xAA, 0xBB, 0xCC]),
            vec![vec![0, 5, 0xAA, 0xBB, 0xCC]]
        );
    }
}
