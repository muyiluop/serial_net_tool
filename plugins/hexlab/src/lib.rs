//! Hex 字节工具（工具类插件示例）：一个插件注册两个工具。
//!
//! - `reverse`：字节反转 / 16 位字节序交换 / 位反转
//! - `codec`：Base64、URL、JSON 的编码解码
//!
//! 与 `checks` 插件一样：界面用 JSON 描述，宿主负责渲染，状态留在插件里。

use std::sync::{Mutex, OnceLock};

use base64::Engine;
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use snp_plugin_sdk::{host, json, pack_json, ui};

snp_plugin_sdk::export_abi!();

#[derive(Clone, Default)]
struct RevState {
    input: String,
    output: String,
}

#[derive(Clone, Default)]
struct CodecState {
    input: String,
    output: String,
}

fn rev_state() -> &'static Mutex<RevState> {
    static S: OnceLock<Mutex<RevState>> = OnceLock::new();
    S.get_or_init(|| {
        Mutex::new(RevState {
            input: "01 02 03 04".into(),
            output: String::new(),
        })
    })
}

fn codec_state() -> &'static Mutex<CodecState> {
    static S: OnceLock<Mutex<CodecState>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(CodecState::default()))
}

// ==================== 注册 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_register() -> u64 {
    pack_json(json!({
        "tools": [
            {
                "id": "reverse",
                "name_zh": "字节反转",
                "name_en": "Byte Reverse",
                "description_zh": "字节反转 / 16 位字节序交换 / 位反转",
                "description_en": "Reverse bytes, swap 16-bit words, flip bits"
            },
            {
                "id": "codec",
                "name_zh": "编解码",
                "name_en": "Codec",
                "description_zh": "Base64、URL、JSON 编解码",
                "description_en": "Base64 / URL / JSON codecs"
            }
        ]
    }))
}

// ==================== 工具函数 ====================

fn hex_to_bytes(text: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = text.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if cleaned.len() % 2 != 0 {
        return Err("HEX 字符个数必须是偶数".into());
    }
    let bytes = cleaned.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let s = std::str::from_utf8(pair).map_err(|e| e.to_string())?;
        out.push(u8::from_str_radix(s, 16).map_err(|e| e.to_string())?);
    }
    Ok(out)
}

fn hex_upper(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn swap_words(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let pairs = out.len() / 2 * 2;
    let mut i = 0;
    while i < pairs {
        out.swap(i, i + 1);
        i += 2;
    }
    out
}

// ==================== 界面 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_tool_ui(tool: u32, _ctx_ptr: u32, _ctx_len: u32) -> u64 {
    match tool {
        0 => reverse_ui(),
        1 => codec_ui(),
        _ => pack_json(ui::label("未知工具")),
    }
}

fn reverse_ui() -> u64 {
    let st = rev_state().lock().unwrap().clone();
    let tree = ui::vstack(vec![
        ui::dim("输入 HEX（空格/逗号可有可无）"),
        json!({"type": "text_area", "id": "input", "value": st.input, "rows": 4}),
        ui::hstack(vec![
            ui::button("rev_bytes", "字节反转"),
            ui::button("rev_words", "16 位字节序交换"),
            ui::button("rev_bits", "位反转"),
        ]),
        ui::separator(),
        ui::label("结果"),
        json!({"type": "text_area", "id": "out", "value": st.output, "rows": 4, "readonly": true}),
        ui::hstack(vec![ui::button("fill", "填入发送区")]),
    ]);
    pack_json(tree)
}

fn codec_ui() -> u64 {
    let st = codec_state().lock().unwrap().clone();
    let tree = ui::vstack(vec![
        json!({"type": "text_area", "id": "input", "value": st.input, "rows": 4}),
        ui::hstack(vec![
            ui::button("b64e", "Base64 编码"),
            ui::button("b64d", "Base64 解码"),
            ui::button("urle", "URL 编码"),
            ui::button("urld", "URL 解码"),
        ]),
        ui::hstack(vec![
            ui::button("jsonp", "JSON 美化"),
            ui::button("jsonm", "JSON 压缩"),
        ]),
        ui::separator(),
        json!({"type": "text_area", "id": "out", "value": st.output, "rows": 8, "readonly": true}),
        ui::hstack(vec![ui::button("fill", "填入发送区")]),
    ]);
    pack_json(tree)
}

// ==================== 事件 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_tool_event(tool: u32, _ctx_ptr: u32, _ctx_len: u32, ptr: u32, len: u32) {
    let text = unsafe { snp_plugin_sdk::read_str(ptr, len) };
    let Ok(ev) = serde_json::from_str::<snp_plugin_abi::UiEvent>(text) else {
        return;
    };
    match tool {
        0 => reverse_event(&ev),
        1 => codec_event(&ev),
        _ => {}
    }
}

fn reverse_event(ev: &snp_plugin_abi::UiEvent) {
    let mut st = rev_state().lock().unwrap();
    match ev.id.as_str() {
        "input" => {
            st.input = ev
                .value
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
        }
        "rev_bytes" | "rev_words" | "rev_bits" => {
            st.output = match hex_to_bytes(&st.input) {
                Ok(mut bytes) => {
                    match ev.id.as_str() {
                        "rev_bytes" => bytes.reverse(),
                        "rev_words" => bytes = swap_words(&bytes),
                        _ => {
                            bytes = bytes.iter().map(|b| b.reverse_bits()).collect();
                        }
                    }
                    hex_upper(&bytes)
                }
                Err(e) => format!("ERR: {e}"),
            };
        }
        "fill" => {
            if !st.output.is_empty() && !st.output.starts_with("ERR") {
                host::fill_send(&st.output);
            }
        }
        _ => return,
    }
    host::repaint();
}

fn codec_event(ev: &snp_plugin_abi::UiEvent) {
    let mut st = codec_state().lock().unwrap();
    match ev.id.as_str() {
        "input" => {
            st.input = ev
                .value
                .as_ref()
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
        }
        id => {
            let input = st.input.clone();
            st.output = match id {
                "b64e" => base64::engine::general_purpose::STANDARD.encode(input.as_bytes()),
                "b64d" => match base64::engine::general_purpose::STANDARD.decode(input.trim()) {
                    Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                    Err(e) => format!("ERR: {e}"),
                },
                "urle" => utf8_percent_encode(&input, NON_ALPHANUMERIC).to_string(),
                "urld" => percent_decode_str(&input).decode_utf8_lossy().into_owned(),
                "jsonp" => match serde_json::from_str::<serde_json::Value>(&input) {
                    Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_default(),
                    Err(e) => format!("ERR: {e}"),
                },
                "jsonm" => match serde_json::from_str::<serde_json::Value>(&input) {
                    Ok(v) => serde_json::to_string(&v).unwrap_or_default(),
                    Err(e) => format!("ERR: {e}"),
                },
                "fill" => {
                    if !st.output.is_empty() {
                        host::fill_send(&st.output);
                    }
                    String::new()
                }
                _ => return,
            };
        }
    }
    host::repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_and_swap() {
        assert_eq!(hex_to_bytes("01 02 03").unwrap(), vec![1, 2, 3]);
        assert_eq!(swap_words(&[1, 2, 3, 4]), vec![2, 1, 4, 3]);
        assert_eq!(hex_upper(&[0xAB, 0x0C]), "AB 0C");
    }
}
