//! Modbus RTU / TCP 帧编解码（对应 Python 版 plugins/modbus_tool/frame.py）。
//!
//! RTU: `[Slave(1)][FC(1)][Data(N)][CRC(2)]`
//! TCP: `[TxnID(2)][ProtoID(2)=0][Length(2)][UnitID(1)][FC(1)][Data(N)]`

use crate::tools::crc;

/// Modbus CRC16（小端追加）。
pub fn crc16_modbus(data: &[u8]) -> Vec<u8> {
    let value = crc::crc("CRC-16/MODBUS", data).unwrap_or(0) as u16;
    value.to_le_bytes().to_vec()
}

pub fn verify_crc(frame: &[u8]) -> bool {
    if frame.len() < 4 {
        return false;
    }
    let payload = &frame[..frame.len() - 2];
    let expected = crc16_modbus(payload);
    frame[frame.len() - 2..] == expected[..]
}

pub fn build_rtu_request(slave_id: u8, func_code: u8, data: &[u8]) -> Vec<u8> {
    let mut payload = vec![slave_id, func_code];
    payload.extend_from_slice(data);
    let crc = crc16_modbus(&payload);
    payload.extend_from_slice(&crc);
    payload
}

pub fn build_rtu_exception(slave_id: u8, func_code: u8, exc_code: u8) -> Vec<u8> {
    let payload = vec![slave_id, func_code | 0x80, exc_code];
    let crc = crc16_modbus(&payload);
    [payload, crc].concat()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedFrame {
    pub unit_id: u8,
    pub func_code: u8,
    pub data: Vec<u8>,
    pub is_exception: bool,
    pub exc_code: u8,
    pub txn_id: Option<u16>,
    pub raw: Vec<u8>,
}

/// 依据功能码推断 RTU 帧总长度（含 CRC）。
pub fn rtu_frame_length(func_code: u8, data: &[u8]) -> Option<usize> {
    if func_code & 0x80 != 0 {
        return Some(5);
    }
    let fc = func_code & 0x7F;
    match fc {
        0x01..=0x04 => {
            if data.len() >= 3 {
                let byte_count = data[2] as usize;
                let expected = 3 + byte_count + 2;
                if (2..=250).contains(&byte_count) && data.len() >= expected {
                    return Some(expected);
                }
            }
            Some(8)
        }
        0x05 | 0x06 => Some(8),
        0x0F | 0x10 => {
            if data.len() >= 7 {
                let byte_count = data[6] as usize;
                if byte_count > 0 {
                    return Some(7 + byte_count + 2);
                }
            }
            Some(8)
        }
        _ => None,
    }
}

pub fn parse_rtu_frame(data: &[u8]) -> Option<ParsedFrame> {
    if data.len() < 4 {
        return None;
    }
    let slave_id = data[0];
    let func_code = data[1];
    if func_code & 0x80 != 0 {
        if data.len() < 5 || !verify_crc(&data[..5]) {
            return None;
        }
        return Some(ParsedFrame {
            unit_id: slave_id,
            func_code: func_code & 0x7F,
            data: Vec::new(),
            is_exception: true,
            exc_code: data[2],
            txn_id: None,
            raw: data[..5].to_vec(),
        });
    }
    let expected = rtu_frame_length(func_code, data)?;
    if data.len() < expected {
        return None;
    }
    let frame = &data[..expected];
    if !verify_crc(frame) {
        return None;
    }
    Some(ParsedFrame {
        unit_id: slave_id,
        func_code,
        data: frame[2..expected - 2].to_vec(),
        is_exception: false,
        exc_code: 0,
        txn_id: None,
        raw: frame.to_vec(),
    })
}

pub fn build_tcp_request(unit_id: u8, func_code: u8, data: &[u8], txn_id: u16) -> Vec<u8> {
    let length = (2 + data.len()) as u16;
    let mut frame = Vec::with_capacity(7 + data.len());
    frame.extend_from_slice(&txn_id.to_be_bytes());
    frame.extend_from_slice(&0u16.to_be_bytes());
    frame.extend_from_slice(&length.to_be_bytes());
    frame.push(unit_id);
    frame.push(func_code);
    frame.extend_from_slice(data);
    frame
}

pub fn build_tcp_exception(unit_id: u8, func_code: u8, exc_code: u8, txn_id: u16) -> Vec<u8> {
    let mut frame = Vec::with_capacity(9);
    frame.extend_from_slice(&txn_id.to_be_bytes());
    frame.extend_from_slice(&0u16.to_be_bytes());
    frame.extend_from_slice(&3u16.to_be_bytes());
    frame.push(unit_id);
    frame.push(func_code | 0x80);
    frame.push(exc_code);
    frame
}

/// 返回 TCP 帧预期总长度；0 表示数据不足或非法。
pub fn tcp_frame_length(data: &[u8]) -> usize {
    if data.len() < 7 {
        return 0;
    }
    let proto_id = u16::from_be_bytes([data[2], data[3]]);
    let length = u16::from_be_bytes([data[4], data[5]]);
    if proto_id != 0 || length < 2 {
        return 0;
    }
    6 + length as usize
}

pub fn parse_tcp_frame(data: &[u8]) -> Option<ParsedFrame> {
    if data.len() < 7 {
        return None;
    }
    let txn_id = u16::from_be_bytes([data[0], data[1]]);
    let total = tcp_frame_length(data);
    if total == 0 || data.len() < total {
        return None;
    }
    let unit_id = data[6];
    let func_code = data[7];
    let pdu = &data[8..total];
    let (fc, is_exception, exc_code) = if func_code & 0x80 != 0 {
        (func_code & 0x7F, true, pdu.first().copied().unwrap_or(0))
    } else {
        (func_code, false, 0)
    };
    Some(ParsedFrame {
        unit_id,
        func_code: fc,
        data: if is_exception {
            Vec::new()
        } else {
            pdu.to_vec()
        },
        is_exception,
        exc_code,
        txn_id: Some(txn_id),
        raw: data[..total].to_vec(),
    })
}

// ==================== PDU 构建 ====================

pub fn make_read_pdu(start_addr: u16, quantity: u16) -> Vec<u8> {
    [start_addr.to_be_bytes(), quantity.to_be_bytes()].concat()
}

pub fn make_write_single_coil_pdu(addr: u16, on: bool) -> Vec<u8> {
    let value: u16 = if on { 0xFF00 } else { 0x0000 };
    [addr.to_be_bytes(), value.to_be_bytes()].concat()
}

pub fn make_write_single_reg_pdu(addr: u16, value: u16) -> Vec<u8> {
    [addr.to_be_bytes(), value.to_be_bytes()].concat()
}

pub fn make_write_multiple_regs_pdu(addr: u16, values: &[u16]) -> Vec<u8> {
    let byte_count = (values.len() * 2) as u8;
    let mut out = Vec::with_capacity(5 + values.len() * 2);
    out.extend_from_slice(&addr.to_be_bytes());
    out.extend_from_slice(&(values.len() as u16).to_be_bytes());
    out.push(byte_count);
    for v in values {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out
}

pub fn make_write_multiple_coils_pdu(addr: u16, values: &[bool]) -> Vec<u8> {
    let qty = values.len() as u16;
    let byte_count = values.len().div_ceil(8) as u8;
    let mut packed = vec![0u8; byte_count as usize];
    for (i, &on) in values.iter().enumerate() {
        if on {
            packed[i / 8] |= 1 << (i % 8);
        }
    }
    let mut out = Vec::with_capacity(5 + packed.len());
    out.extend_from_slice(&addr.to_be_bytes());
    out.extend_from_slice(&qty.to_be_bytes());
    out.push(byte_count);
    out.extend_from_slice(&packed);
    out
}

/// 按功能码构建请求 PDU。
pub fn build_pdu_for_fc(
    func_code: u8,
    address: u16,
    quantity: u16,
    value: u16,
    coil_on: bool,
    multi_values: &[u16],
) -> Result<Vec<u8>, String> {
    match func_code {
        0x01..=0x04 => Ok(make_read_pdu(address, quantity)),
        0x05 => Ok(make_write_single_coil_pdu(address, coil_on)),
        0x06 => Ok(make_write_single_reg_pdu(address, value)),
        0x0F => {
            if multi_values.is_empty() {
                return Err("FC 0x0F requires multi_values".into());
            }
            let bools: Vec<bool> = multi_values.iter().map(|&v| v != 0).collect();
            Ok(make_write_multiple_coils_pdu(address, &bools))
        }
        0x10 => {
            if multi_values.is_empty() {
                return Err("FC 0x10 requires multi_values".into());
            }
            Ok(make_write_multiple_regs_pdu(address, multi_values))
        }
        other => Err(format!("unsupported function code: 0x{other:02X}")),
    }
}

/// 解析读响应 PDU。
pub fn parse_read_response(data: &[u8], func_code: u8) -> Vec<u16> {
    if data.is_empty() {
        return Vec::new();
    }
    let byte_count = data[0] as usize;
    let payload = &data[1..(1 + byte_count).min(data.len())];
    match func_code {
        0x03 | 0x04 => payload
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect(),
        0x01 | 0x02 => {
            let mut bits = Vec::new();
            for &byte in payload {
                for bit in 0..8 {
                    bits.push(((byte >> bit) & 1) as u16);
                }
            }
            bits
        }
        _ => Vec::new(),
    }
}

pub fn exception_text(code: u8, zh: bool) -> String {
    let entry = match code {
        1 => ("Illegal Function", "非法功能码"),
        2 => ("Illegal Data Address", "非法数据地址"),
        3 => ("Illegal Data Value", "非法数据值"),
        4 => ("Slave Device Failure", "从站设备故障"),
        5 => ("Acknowledge", "已确认"),
        6 => ("Slave Device Busy", "从站设备忙"),
        8 => ("Memory Parity Error", "内存奇偶校验错误"),
        10 => ("Gateway Path Unavailable", "网关路径不可用"),
        11 => ("Gateway No Response", "网关无响应"),
        _ => return format!("Exception 0x{code:02X} (Unknown)"),
    };
    // 与 Python 版一致：同时展示英文与中文语义
    let _ = zh;
    format!("Exception 0x{code:02X} ({} / {})", entry.0, entry.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_known_rtu_read_request() {
        // 01 03 00 00 00 01 + CRC 84 0A
        let frame = build_rtu_request(0x01, 0x03, &make_read_pdu(0, 1));
        assert_eq!(frame, vec![0x01, 0x03, 0x00, 0x00, 0x00, 0x01, 0x84, 0x0A]);
        let parsed = parse_rtu_frame(&frame).unwrap();
        assert_eq!(parsed.unit_id, 1);
        assert_eq!(parsed.func_code, 3);
        assert_eq!(parsed.data, vec![0x00, 0x00, 0x00, 0x01]);
        assert!(!parsed.is_exception);
    }

    #[test]
    fn parses_rtu_exception() {
        let frame = build_rtu_exception(1, 0x03, 2);
        let parsed = parse_rtu_frame(&frame).unwrap();
        assert!(parsed.is_exception);
        assert_eq!(parsed.exc_code, 2);
        assert_eq!(parsed.func_code, 3);
    }

    #[test]
    fn tcp_frame_roundtrip() {
        let frame = build_tcp_request(1, 0x03, &make_read_pdu(0, 1), 7);
        assert_eq!(tcp_frame_length(&frame), frame.len());
        let parsed = parse_tcp_frame(&frame).unwrap();
        assert_eq!(parsed.txn_id, Some(7));
        assert_eq!(parsed.func_code, 3);
        assert_eq!(parsed.data, vec![0, 0, 0, 1]);
    }

    #[test]
    fn multi_register_pdu_layout() {
        let pdu = build_pdu_for_fc(0x10, 0x10, 0, 0, false, &[0x0001, 0x0002]).unwrap();
        assert_eq!(
            pdu,
            vec![0x00, 0x10, 0x00, 0x02, 0x04, 0x00, 0x01, 0x00, 0x02]
        );
        assert!(build_pdu_for_fc(0x10, 0, 0, 0, false, &[]).is_err());
    }
}
