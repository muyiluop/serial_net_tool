//! CRC 计算（对应 Python 版 tools/crc.py）。

fn reflect(mut data: u32, width: u32) -> u32 {
    let mut res = 0u32;
    for i in 0..width {
        if data & (1 << i) != 0 {
            res |= 1 << (width - 1 - i);
        }
    }
    data = 0;
    let _ = data;
    res
}

/// 通用 CRC：任意位宽/多项式/初值/反转/异或。
pub fn crc_generic(
    data: &[u8],
    width: u32,
    poly: u32,
    init: u32,
    refin: bool,
    refout: bool,
    xorout: u32,
) -> u32 {
    assert!((8..=32).contains(&width), "CRC width must be 8..=32");
    let topbit = 1u32 << (width - 1);
    let mask = if width == 32 {
        u32::MAX
    } else {
        (1u32 << width) - 1
    };
    let mut crc = init & mask;
    for &byte in data {
        let mut b = byte as u32;
        if refin {
            b = reflect(b, 8);
        }
        crc ^= (b << (width - 8)) & mask;
        for _ in 0..8 {
            if crc & topbit != 0 {
                crc = ((crc << 1) ^ poly) & mask;
            } else {
                crc = (crc << 1) & mask;
            }
        }
    }
    if refout {
        crc = reflect(crc, width);
    }
    (crc ^ xorout) & mask
}

/// 预置算法表：(poly, init, refin, refout, xorout, width)
pub const PRESETS: &[(&str, u32, u32, bool, bool, u32, u32)] = &[
    ("CRC-8", 0x07, 0x00, false, false, 0x00, 8),
    ("CRC-8/MAXIM", 0x31, 0x00, true, true, 0x00, 8),
    ("CRC-16/MODBUS", 0x8005, 0xFFFF, true, true, 0x0000, 16),
    (
        "CRC-16/CCITT-FALSE",
        0x1021,
        0xFFFF,
        false,
        false,
        0x0000,
        16,
    ),
    ("CRC-16/USB", 0x8005, 0xFFFF, true, true, 0xFFFF, 16),
    ("CRC-32", 0x04C11DB7, 0xFFFFFFFF, true, true, 0xFFFFFFFF, 32),
];

pub fn preset_names() -> Vec<&'static str> {
    PRESETS.iter().map(|p| p.0).collect()
}

pub fn preset(name: &str) -> Option<&'static (&'static str, u32, u32, bool, bool, u32, u32)> {
    PRESETS.iter().find(|p| p.0 == name)
}

pub fn crc(name: &str, data: &[u8]) -> Result<u32, String> {
    let (_, poly, init, refin, refout, xorout, width) =
        preset(name).ok_or_else(|| format!("unknown crc preset: {name}"))?;
    Ok(crc_generic(
        data, *width, *poly, *init, *refin, *refout, *xorout,
    ))
}

/// 按位宽输出定长大写十六进制。
pub fn crc_hex(name: &str, data: &[u8]) -> Result<String, String> {
    let (_, _, _, _, _, _, width) =
        preset(name).ok_or_else(|| format!("unknown crc preset: {name}"))?;
    let value = crc(name, data)?;
    Ok(format!("{:0width$X}", value, width = (*width / 4) as usize))
}

pub fn crc_custom(
    data: &[u8],
    width: u32,
    poly: u32,
    init: u32,
    refin: bool,
    refout: bool,
    xorout: u32,
) -> u32 {
    crc_generic(data, width, poly, init, refin, refout, xorout)
}

pub fn crc_hex_custom(
    data: &[u8],
    width: u32,
    poly: u32,
    init: u32,
    refin: bool,
    refout: bool,
    xorout: u32,
) -> String {
    format!(
        "{:0width$X}",
        crc_custom(data, width, poly, init, refin, refout, xorout),
        width = (width / 4) as usize
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modbus_crc_matches_reference_vector() {
        // "123456789" -> 0x4B37 (CRC-16/MODBUS)
        assert_eq!(crc("CRC-16/MODBUS", b"123456789").unwrap(), 0x4B37);
        assert_eq!(crc_hex("CRC-16/MODBUS", b"123456789").unwrap(), "4B37");
    }

    #[test]
    fn crc32_matches_reference_vector() {
        assert_eq!(crc("CRC-32", b"123456789").unwrap(), 0xCBF43926);
    }

    #[test]
    fn crc8_and_ccitt_match_reference_vectors() {
        assert_eq!(crc("CRC-8", b"123456789").unwrap(), 0xF4);
        assert_eq!(crc("CRC-16/CCITT-FALSE", b"123456789").unwrap(), 0x29B1);
    }

    #[test]
    fn modbus_frame_crc_known_sample() {
        // 01 03 00 00 00 01 -> CRC 84 0A
        let frame = [0x01, 0x03, 0x00, 0x00, 0x00, 0x01];
        assert_eq!(crc("CRC-16/MODBUS", &frame).unwrap(), 0x0A84);
    }
}
