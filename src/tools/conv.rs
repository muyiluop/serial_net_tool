//! 进制与字节工具（对应 Python 版 tools/conv.py）。

use crate::util;

pub fn to_bin(value: i64, bits: u32) -> String {
    let mask = if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    };
    format!("{:0width$b}", (value as u64) & mask, width = bits as usize)
}

pub fn to_oct(value: i64) -> String {
    format!("{:o}", value as u64)
}

pub fn to_dec(value: i64) -> String {
    value.to_string()
}

pub fn to_hex(value: i64) -> String {
    format!("{:02X}", value as u64)
}

/// 16 位大端/小端互换（按 2 字节分组，奇数长度前补 0）。
pub fn swap_endian(data: &[u8]) -> Vec<u8> {
    let mut input = data.to_vec();
    if input.len() % 2 != 0 {
        input.insert(0, 0);
    }
    let mut out = Vec::with_capacity(input.len());
    for pair in input.chunks(2) {
        out.push(pair[1]);
        out.push(pair[0]);
    }
    out
}

pub fn str_to_hex(s: &str, encoding: &str) -> Result<String, String> {
    let bytes = util::text_to_bytes(s, "ascii", encoding)?;
    Ok(util::hex_upper(&bytes))
}

pub fn hex_to_str(h: &str, encoding: &str) -> Result<String, String> {
    let bytes = util::hex_to_bytes(h)?;
    Ok(util::bytes_to_text(&bytes, "ascii", encoding))
}

pub fn int_to_base(value: i64, base: u32) -> String {
    match base {
        2 => to_bin(value, 8),
        8 => to_oct(value),
        10 => to_dec(value),
        16 => to_hex(value),
        _ => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endian_swap_pairs_and_pads() {
        assert_eq!(
            swap_endian(&[0x01, 0x02, 0x03, 0x04]),
            vec![0x02, 0x01, 0x04, 0x03]
        );
        // 奇数长度在头部补 0 后两两交换（与 Python 版一致）
        assert_eq!(
            swap_endian(&[0x01, 0x02, 0x03]),
            vec![0x01, 0x00, 0x03, 0x02]
        );
    }

    #[test]
    fn string_hex_roundtrip() {
        assert_eq!(str_to_hex("Hi", "utf-8").unwrap(), "48 69");
        assert_eq!(hex_to_str("48 69", "utf-8").unwrap(), "Hi");
    }
}
