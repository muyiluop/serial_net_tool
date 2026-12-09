//! 校验和计算（对应 Python 版 tools/check.py）。

pub fn sum8(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b))
}

pub fn sum16(data: &[u8]) -> u16 {
    data.iter().fold(0u16, |acc, &b| acc.wrapping_add(b as u16))
}

pub fn xor8(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |acc, &b| acc ^ b)
}

/// Modbus LRC：`0x100 - (sum mod 0x100)`，取低 8 位。
pub fn lrc(data: &[u8]) -> u8 {
    (0x100u16.wrapping_sub(sum8(data) as u16) & 0xFF) as u8
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checksums {
    pub sum8: String,
    pub sum16: String,
    pub xor: String,
    pub lrc: String,
}

pub fn all_checksums(data: &[u8]) -> Checksums {
    Checksums {
        sum8: format!("{:02X}", sum8(data)),
        sum16: format!("{:04X}", sum16(data)),
        xor: format!("{:02X}", xor8(data)),
        lrc: format!("{:02X}", lrc(data)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_samples() {
        assert_eq!(sum8(&[0xFF, 0x02]), 0x01);
        assert_eq!(sum16(&[0xFF, 0xFF]), 0x01FE);
        assert_eq!(xor8(&[0x0F, 0xF0, 0xFF]), 0x00);
        // Modbus LRC for 01 03 00 00 00 01 -> 0xFB
        assert_eq!(lrc(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x01]), 0xFB);
    }

    #[test]
    fn formatted_output() {
        let c = all_checksums(&[0x01, 0x02]);
        assert_eq!(c.sum8, "03");
        assert_eq!(c.sum16, "0003");
        assert_eq!(c.xor, "03");
    }
}
