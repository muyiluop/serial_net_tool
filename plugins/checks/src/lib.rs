//! 校验工具（工具类插件示例）：一个插件注册两个工具。
//!
//! - `crc`：6 种常用 CRC（含 CRC-16/MODBUS），支持 ASCII / HEX 输入
//! - `checksum`：SUM8 / SUM16 / XOR / LRC
//!
//! 两个工具共享同一份 wasm 实例，各自在插件内维护状态；界面由宿主渲染，
//! 点「填入发送区」走 `host::fill_send`。

use std::sync::{Mutex, OnceLock};

use snp_plugin_sdk::{Value, host, json, pack_json, ui};

snp_plugin_sdk::export_abi!();

#[derive(Clone)]
struct CrcState {
    hex: bool,
    algo: String,
    input: String,
}

#[derive(Clone)]
struct SumState {
    hex: bool,
    input: String,
}

fn crc_state() -> &'static Mutex<CrcState> {
    static S: OnceLock<Mutex<CrcState>> = OnceLock::new();
    S.get_or_init(|| {
        Mutex::new(CrcState {
            hex: true,
            algo: "CRC-16/MODBUS".into(),
            input: String::new(),
        })
    })
}

fn sum_state() -> &'static Mutex<SumState> {
    static S: OnceLock<Mutex<SumState>> = OnceLock::new();
    S.get_or_init(|| {
        Mutex::new(SumState {
            hex: true,
            input: String::new(),
        })
    })
}

// ==================== 注册 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_register() -> u64 {
    pack_json(json!({
        "tools": [
            {
                "id": "crc",
                "name_zh": "CRC 计算",
                "name_en": "CRC",
                "description_zh": "常用 CRC 与自定义输入",
                "description_en": "Common CRC algorithms"
            },
            {
                "id": "checksum",
                "name_zh": "校验和",
                "name_en": "Checksum",
                "description_zh": "SUM8 / SUM16 / XOR / LRC",
                "description_en": "SUM8 / SUM16 / XOR / LRC"
            }
        ]
    }))
}

// ==================== CRC 算法 ====================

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

fn crc_generic(
    data: &[u8],
    width: u32,
    poly: u32,
    init: u32,
    refin: bool,
    refout: bool,
    xorout: u32,
) -> u32 {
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

/// (名字, poly, init, refin, refout, xorout, width)
const PRESETS: &[(&str, u32, u32, bool, bool, u32, u32)] = &[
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

fn preset(name: &str) -> Option<&'static (&'static str, u32, u32, bool, bool, u32, u32)> {
    PRESETS.iter().find(|p| p.0 == name)
}

fn crc_value(name: &str, data: &[u8]) -> Result<(u32, String), String> {
    let (_, poly, init, refin, refout, xorout, width) =
        preset(name).ok_or_else(|| format!("未知算法 {name}"))?;
    let value = crc_generic(data, *width, *poly, *init, *refin, *refout, *xorout);
    Ok((
        value,
        format!("{:0width$X}", value, width = (*width / 4) as usize),
    ))
}

// ==================== 输入解析 ====================

/// 解析输入：HEX 模式下忽略空格/逗号/`0x`，ASCII 模式按 UTF-8 取字节。
fn parse_input(text: &str, hex: bool) -> Result<Vec<u8>, String> {
    if !hex {
        return Ok(text.as_bytes().to_vec());
    }
    let cleaned: String = text.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if cleaned.len() % 2 != 0 {
        return Err("HEX 字符个数必须是偶数".into());
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    let bytes = cleaned.as_bytes();
    for pair in bytes.chunks(2) {
        let s = std::str::from_utf8(pair).map_err(|e| e.to_string())?;
        out.push(u8::from_str_radix(s, 16).map_err(|e| e.to_string())?);
    }
    Ok(out)
}

// ==================== 界面 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_tool_ui(tool: u32, _ctx_ptr: u32, _ctx_len: u32) -> u64 {
    match tool {
        0 => crc_ui(),
        1 => checksum_ui(),
        _ => pack_json(ui::label("未知工具")),
    }
}

fn crc_ui() -> u64 {
    let st = crc_state().lock().unwrap().clone();
    let names: Vec<String> = PRESETS.iter().map(|p| p.0.to_owned()).collect();
    let result = parse_input(&st.input, st.hex)
        .and_then(|data| crc_value(&st.algo, &data))
        .map(|(v, hex)| (hex, format!("DEC: {v}"), format!("BIN: {v:b}")));
    let (hex_text, dec_text, bin_text) = match &result {
        Ok((hex, dec, bin)) => (hex.clone(), dec.clone(), bin.clone()),
        Err(e) => (format!("ERR: {e}"), String::new(), String::new()),
    };

    let tree = ui::vstack(vec![
        ui::hstack(vec![
            ui::dim("输入"),
            ui::combo(
                "mode",
                if st.hex { "HEX" } else { "ASCII" },
                vec!["ASCII".into(), "HEX".into()],
            ),
        ]),
        json!({"type": "text_area", "id": "input", "value": st.input, "rows": 4}),
        ui::hstack(vec![
            ui::dim("算法"),
            ui::combo("algo", st.algo.clone(), names),
        ]),
        ui::separator(),
        ui::label("结果"),
        json!({"type": "text_area", "id": "out", "value": hex_text, "rows": 1, "readonly": true}),
        ui::dim(dec_text),
        ui::dim(bin_text),
        ui::hstack(vec![ui::button("fill", "填入发送区")]),
    ]);
    pack_json(tree)
}

fn checksum_ui() -> u64 {
    let st = sum_state().lock().unwrap().clone();
    let parsed = parse_input(&st.input, st.hex);
    let (sum8, sum16, xor, lrc) = match &parsed {
        Ok(data) => {
            let mut s8: u32 = 0;
            let mut s16: u32 = 0;
            let mut x: u8 = 0;
            for (i, b) in data.iter().enumerate() {
                s8 = (s8 + *b as u32) & 0xFF;
                x ^= b;
                if i % 2 == 0 {
                    s16 = (s16 + ((*b as u32) << 8)) & 0xFFFF;
                } else {
                    s16 = (s16 + *b as u32) & 0xFFFF;
                }
            }
            let lrc = ((!s8 + 1) & 0xFF) as u8;
            (s8, s16, x, lrc)
        }
        Err(_) => (0, 0, 0, 0),
    };

    let mut rows: Vec<Value> = vec![
        json!({"type": "label", "text": format!("SUM8     {:02X}", sum8)}),
        json!({"type": "label", "text": format!("SUM16    {:04X}", sum16)}),
        json!({"type": "label", "text": format!("XOR      {:02X}", xor)}),
        json!({"type": "label", "text": format!("LRC      {:02X}", lrc)}),
    ];
    if let Err(e) = &parsed {
        rows.push(ui::status(format!("输入有误：{e}"), "err"));
    }

    let mut children = vec![
        ui::hstack(vec![
            ui::dim("输入"),
            ui::combo(
                "mode",
                if st.hex { "HEX" } else { "ASCII" },
                vec!["ASCII".into(), "HEX".into()],
            ),
        ]),
        json!({"type": "text_area", "id": "input", "value": st.input, "rows": 4}),
        ui::separator(),
        ui::label("结果"),
    ];
    children.extend(rows);
    pack_json(ui::vstack(children))
}

// ==================== 事件 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_tool_event(tool: u32, _ctx_ptr: u32, _ctx_len: u32, ptr: u32, len: u32) {
    let text = unsafe { snp_plugin_sdk::read_str(ptr, len) };
    let Ok(ev) = serde_json::from_str::<snp_plugin_abi::UiEvent>(text) else {
        return;
    };
    match tool {
        0 => crc_event(&ev),
        1 => sum_event(&ev),
        _ => {}
    }
}

fn crc_event(ev: &snp_plugin_abi::UiEvent) {
    let mut st = crc_state().lock().unwrap();
    match ev.id.as_str() {
        "mode" => st.hex = ev.value.as_ref().and_then(|v| v.as_str()) == Some("HEX"),
        "algo" => {
            st.algo = ev
                .value
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or("CRC-16/MODBUS")
                .to_owned()
        }
        "input" => {
            st.input = ev
                .value
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned()
        }
        "fill" => {
            let out = parse_input(&st.input, st.hex)
                .and_then(|data| crc_value(&st.algo, &data))
                .map(|(_, hex)| hex)
                .unwrap_or_default();
            if !out.is_empty() {
                host::fill_send(&out);
            }
        }
        _ => return,
    }
    host::repaint();
}

fn sum_event(ev: &snp_plugin_abi::UiEvent) {
    let mut st = sum_state().lock().unwrap();
    match ev.id.as_str() {
        "mode" => st.hex = ev.value.as_ref().and_then(|v| v.as_str()) == Some("HEX"),
        "input" => {
            st.input = ev
                .value
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned()
        }
        _ => return,
    }
    host::repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modbus_crc_reference() {
        let (v, hex) = crc_value("CRC-16/MODBUS", &[0x01, 0x03, 0x00, 0x00, 0x00, 0x0A]).unwrap();
        assert_eq!(hex, "CDC5");
        assert_eq!(v, 0xCDC5);
    }

    #[test]
    fn parse_hex_with_spaces() {
        assert_eq!(parse_input("01 02 0A", true).unwrap(), vec![1, 2, 10]);
        assert!(parse_input("012", true).is_err());
        assert_eq!(parse_input("AB", false).unwrap(), b"AB".to_vec());
    }

    #[test]
    fn checksum_math() {
        let data = [0x01, 0x02, 0x03];
        let sum8: u32 = data.iter().map(|b| *b as u32).sum::<u32>() & 0xFF;
        assert_eq!(sum8, 6);
        assert_eq!(data.iter().fold(0u8, |a, b| a ^ b), 0);
    }
}
