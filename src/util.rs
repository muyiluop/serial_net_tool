//! 编码与字节工具（对应 Python 版 core/utils.py）。
//!
//! 纯逻辑、无 UI 依赖，供通道、工具面板与测试复用。

use std::time::{SystemTime, UNIX_EPOCH};

/// 解析十进制或带 `0x` / `0o` / `0b` 前缀的整数。
pub fn parse_int(text: &str) -> Result<i64, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("empty".into());
    }
    let (neg, body) = match t.strip_prefix('-') {
        Some(rest) => (true, rest.trim()),
        None => (false, t.strip_prefix('+').unwrap_or(t).trim()),
    };
    let parsed = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i64::from_str_radix(h, 16)
    } else if let Some(o) = body.strip_prefix("0o").or_else(|| body.strip_prefix("0O")) {
        i64::from_str_radix(o, 8)
    } else if let Some(b) = body.strip_prefix("0b").or_else(|| body.strip_prefix("0B")) {
        i64::from_str_radix(b, 2)
    } else {
        body.parse::<i64>()
    };
    parsed
        .map(|v| if neg { -v } else { v })
        .map_err(|e| format!("invalid integer '{text}': {e}"))
}

/// Hex 文本 -> 字节：忽略空白，奇数长度前补 0（与 Python 版一致）。
pub fn hex_to_bytes(text: &str) -> Result<Vec<u8>, String> {
    let clean: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    if !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid hex digits".into());
    }
    let padded = if clean.len() % 2 == 1 {
        format!("0{clean}")
    } else {
        clean
    };
    let bytes = padded
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).unwrap_or("00"), 16)
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<u8>, String>>()?;
    Ok(bytes)
}

/// 文本 -> 字节（ASCII 模式按当前编码，HEX 模式按十六进制解析）。
pub fn text_to_bytes(text: &str, mode: &str, encoding: &str) -> Result<Vec<u8>, String> {
    if mode == "hex" {
        return hex_to_bytes(text);
    }
    match encoding.to_ascii_lowercase().as_str() {
        "gbk" | "gb2312" | "gb18030" => {
            let (out, _, had_errors) = encoding_rs::GBK.encode(text);
            if had_errors {
                return Err("text cannot be represented in GBK".into());
            }
            Ok(out.into_owned())
        }
        "utf-8" | "utf8" => Ok(text.as_bytes().to_vec()),
        "ascii" => {
            if let Some((idx, ch)) = text.char_indices().find(|(_, c)| !c.is_ascii()) {
                Err(format!("non-ASCII character '{ch}' at byte {idx}"))
            } else {
                Ok(text.as_bytes().to_vec())
            }
        }
        _ => Ok(text.as_bytes().to_vec()),
    }
}

/// 字节 -> 展示文本。
pub fn bytes_to_text(data: &[u8], mode: &str, encoding: &str) -> String {
    if mode == "hex" {
        return hex_upper(data);
    }
    match encoding.to_ascii_lowercase().as_str() {
        "gbk" | "gb2312" | "gb18030" => {
            let (cow, _, _) = encoding_rs::GBK.decode(data);
            cow.into_owned()
        }
        "ascii" => data
            .iter()
            .map(|&b| if b < 0x80 { b as char } else { '?' })
            .collect(),
        _ => String::from_utf8_lossy(data).into_owned(),
    }
}

/// 大写、空格分隔的十六进制文本。
pub fn hex_upper(data: &[u8]) -> String {
    data.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// 增量解码：数据块可能在多字节字符中间被截断。
///
/// 返回 (本块可解码文本, 需要留到下一块的尾部字节)。
pub fn decode_incremental(data: &[u8], encoding: &str) -> (String, Vec<u8>) {
    match encoding.to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" => match std::str::from_utf8(data) {
            Ok(text) => (text.to_owned(), Vec::new()),
            Err(err) => {
                let valid = err.valid_up_to();
                let mut text = String::from_utf8_lossy(&data[..valid]).into_owned();
                if err.error_len().is_none() {
                    // 尾部是不完整的多字节序列：留到下一块
                    (text, data[valid..].to_vec())
                } else {
                    // 真正的非法字节：用替换符展示，继续解码后续内容
                    text.push_str(&String::from_utf8_lossy(&data[valid..]));
                    (text, Vec::new())
                }
            }
        },
        "gbk" | "gb2312" | "gb18030" => {
            // GBK 双字节：扫描到最后一个完整字符的边界
            let mut i = 0;
            while i < data.len() {
                if data[i] < 0x80 {
                    i += 1;
                } else if i + 1 < data.len() {
                    i += 2;
                } else {
                    break;
                }
            }
            let (cow, _, _) = encoding_rs::GBK.decode(&data[..i]);
            (cow.into_owned(), data[i..].to_vec())
        }
        _ => (bytes_to_text(data, "ascii", encoding), Vec::new()),
    }
}

/// 统计文本对应的字节数；非法输入返回 0（用于发送区字节计数）。
pub fn count_bytes(text: &str, mode: &str, encoding: &str) -> usize {
    text_to_bytes(text, mode, encoding)
        .map(|v| v.len())
        .unwrap_or(0)
}

/// `HH:MM:SS.mmm` 时间戳。
pub fn format_hms(ts: &chrono::DateTime<chrono::Local>) -> String {
    ts.format("%H:%M:%S%.3f").to_string()
}

/// 完整时间戳（导出用，毫秒精度）。
pub fn format_full(ts: &chrono::DateTime<chrono::Local>) -> String {
    ts.format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

/// 现在（本地时区）。
pub fn now() -> chrono::DateTime<chrono::Local> {
    chrono::Local::now()
}

/// 单调时钟秒（用于限频/超时）。
pub fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// 8 位进制字符串（用于 CRC/BIN 展示）。
pub fn bin_string(value: u64) -> String {
    format!("{value:b}")
}

/// 生成 8 位会话 id（与 Python `str(uuid4())[:8]` 风格一致）。
pub fn short_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "{:08x}",
        (nanos as u64) ^ ((nanos >> 32) as u64).rotate_left(7)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parsing_tolerates_spaces_and_odd_length() {
        assert_eq!(hex_to_bytes("01 0A ff").unwrap(), vec![0x01, 0x0A, 0xFF]);
        assert_eq!(hex_to_bytes("ABC").unwrap(), vec![0x0A, 0xBC]);
        assert!(hex_to_bytes("zz").is_err());
    }

    #[test]
    fn int_parsing_supports_prefixes() {
        assert_eq!(parse_int("255").unwrap(), 255);
        assert_eq!(parse_int("0x10").unwrap(), 16);
        assert_eq!(parse_int("0b101").unwrap(), 5);
        assert_eq!(parse_int("0o17").unwrap(), 15);
        assert_eq!(parse_int("-0x10").unwrap(), -16);
        assert!(parse_int("nope").is_err());
    }

    #[test]
    fn incremental_utf8_keeps_split_characters() {
        let bytes = "A你好B".as_bytes();
        // 在“你”中间切开
        let (first, rest) = decode_incremental(&bytes[..2], "utf-8");
        assert_eq!(first, "A");
        assert_eq!(rest.len(), 1);
        let mut next = rest;
        next.extend_from_slice(&bytes[2..]);
        let (text, rest) = decode_incremental(&next, "utf-8");
        assert_eq!(text, "你好B");
        assert!(rest.is_empty());
    }

    #[test]
    fn incremental_gbk_keeps_trailing_lead_byte() {
        let gbk = encoding_rs::GBK.encode("你好").0;
        let (text, rest) = decode_incremental(&gbk[..3], "gbk");
        assert_eq!(text, "你");
        assert_eq!(rest.len(), 1);
        let mut next = rest;
        next.extend_from_slice(&gbk[3..]);
        let (text, rest) = decode_incremental(&next, "gbk");
        assert_eq!(text, "好");
        assert!(rest.is_empty());
    }

    #[test]
    fn text_roundtrip_utf8_and_hex() {
        assert_eq!(
            text_to_bytes("你好", "ascii", "utf-8").unwrap(),
            "你好".as_bytes()
        );
        assert_eq!(bytes_to_text("你好".as_bytes(), "ascii", "utf-8"), "你好");
        assert_eq!(hex_upper(&[0x01, 0xAB]), "01 AB");
    }
}
