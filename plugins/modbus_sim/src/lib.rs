//! Modbus RTU / MBAP 从站模拟器（wasm 插件）。
//!
//! 绑定到任意串口 / TCP / UDP 会话，自动识别 RTU 与 MBAP 帧，按寄存器表应答
//! 读、写请求；寄存器值可在面板里直接修改。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use snp_plugin_abi as abi;
use snp_plugin_sdk::{Value, host, json, pack_json, ui};

snp_plugin_sdk::export_abi!();

const REG_COUNT: usize = 32;
const COIL_COUNT: usize = 32;

#[derive(Clone)]
struct State {
    kind: String,
    unit: u8,
    holding: Vec<u16>,
    input: Vec<u16>,
    coils: Vec<bool>,
    discrete: Vec<bool>,
    rx: Vec<u8>,
    requests: u64,
    writes: u64,
    errors: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            kind: String::new(),
            unit: 1,
            holding: vec![0; REG_COUNT],
            input: vec![0; REG_COUNT],
            coils: vec![false; COIL_COUNT],
            discrete: vec![false; COIL_COUNT],
            rx: Vec::new(),
            requests: 0,
            writes: 0,
            errors: 0,
        }
    }
}

impl State {
    fn is_tcp(&self) -> bool {
        self.kind.starts_with("tcp")
    }

    fn to_json(&self) -> Value {
        json!({
            "unit": self.unit,
            "holding": self.holding,
            "input": self.input,
            "coils": self.coils,
            "discrete": self.discrete,
        })
    }

    fn apply(&mut self, cfg: &str) {
        let Ok(v) = serde_json::from_str::<Value>(cfg) else {
            return;
        };
        if let Some(unit) = v.get("unit").and_then(|x| x.as_u64()) {
            self.unit = unit.clamp(1, 247) as u8;
        }
        if let Some(arr) = v.get("holding").and_then(|x| x.as_array()) {
            for (i, item) in arr.iter().take(self.holding.len()).enumerate() {
                if let Some(n) = item.as_u64() {
                    self.holding[i] = n as u16;
                }
            }
        }
        if let Some(arr) = v.get("input").and_then(|x| x.as_array()) {
            for (i, item) in arr.iter().take(self.input.len()).enumerate() {
                if let Some(n) = item.as_u64() {
                    self.input[i] = n as u16;
                }
            }
        }
        if let Some(arr) = v.get("coils").and_then(|x| x.as_array()) {
            for (i, item) in arr.iter().take(self.coils.len()).enumerate() {
                self.coils[i] = item.as_bool().unwrap_or(false);
            }
        }
        if let Some(arr) = v.get("discrete").and_then(|x| x.as_array()) {
            for (i, item) in arr.iter().take(self.discrete.len()).enumerate() {
                self.discrete[i] = item.as_bool().unwrap_or(false);
            }
        }
    }
}

fn state() -> &'static Mutex<HashMap<u64, State>> {
    static STATE: OnceLock<Mutex<HashMap<u64, State>>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(HashMap::new()))
}

// ==================== 注册 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_register() -> u64 {
    pack_json(json!({
        "protocols": [{
            "id": "modbus",
            "name_zh": "Modbus 从站",
            "name_en": "Modbus Slave",
            "kinds": ["serial", "tcp_client", "tcp_server", "udp"]
        }]
    }))
}

// ==================== 生命周期 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_attach(
    _idx: u32,
    session: u64,
    kind_ptr: u32,
    kind_len: u32,
    cfg_ptr: u32,
    cfg_len: u32,
) -> i32 {
    let kind = unsafe { snp_plugin_sdk::read_str(kind_ptr, kind_len) }.to_owned();
    let cfg = unsafe { snp_plugin_sdk::read_str(cfg_ptr, cfg_len) };
    let mut st = State {
        kind,
        ..State::default()
    };
    st.apply(cfg);
    let unit = st.unit;
    state().lock().unwrap().insert(session, st);
    host::info(&format!("Modbus 从站已绑定（unit {unit}）"));
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_detach(_idx: u32, session: u64) {
    state().lock().unwrap().remove(&session);
}

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_save(_idx: u32, session: u64) -> u64 {
    let map = state().lock().unwrap();
    match map.get(&session) {
        Some(st) => pack_json(st.to_json()),
        None => pack_json(Value::Null),
    }
}

// ==================== 收发 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_rx(
    _idx: u32,
    session: u64,
    data_ptr: u32,
    data_len: u32,
    _peer_ptr: u32,
    _peer_len: u32,
) {
    if data_len == 0 {
        return;
    }
    let data = unsafe { std::slice::from_raw_parts(data_ptr as *const u8, data_len as usize) };
    let mut map = state().lock().unwrap();
    let Some(st) = map.get_mut(&session) else {
        return;
    };
    st.rx.extend_from_slice(data);
    if st.rx.len() > 8192 {
        st.rx.clear();
        st.errors += 1;
        return;
    }
    // TCP 上既可能是 MBAP，也可能是 RTU over TCP：先看是不是完整合法的 RTU 帧
    let rtu_ready = rtu_len(&st.rx)
        .filter(|&n| st.rx.len() >= n)
        .map(|n| {
            crc16(&st.rx[..n - 2]) == u16::from_le_bytes([st.rx[n - 2], st.rx[n - 1]])
        })
        .unwrap_or(false);
    if st.is_tcp() && !rtu_ready {
        process_tcp(st, session);
    } else {
        process_rtu(st, session);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_tx(_idx: u32, _session: u64, _ptr: u32, _len: u32) {}

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_tick(_idx: u32, _session: u64, _now_ms: u64) {}

// ==================== 界面 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_ui(_idx: u32, session: u64) -> u64 {
    let map = state().lock().unwrap();
    let Some(st) = map.get(&session) else {
        return pack_json(ui::label("会话未绑定"));
    };

    // 可编辑表格：值列用数字控件
    let mut rows = Vec::with_capacity(st.holding.len());
    for (i, value) in st.holding.iter().enumerate() {
        rows.push(json!({
            "cells": [
                { "text": format!("0x{i:04X}") },
                { "number": value, "id": format!("hr_{i}") }
            ]
        }));
    }

    let coil_rows: Vec<Value> = st
        .coils
        .iter()
        .enumerate()
        .map(|(i, v)| {
            json!([
                format!("0x{i:04X}"),
                if *v { "ON" } else { "OFF" }
            ])
        })
        .collect();

    let panel = ui::vstack(vec![
        ui::hstack(vec![
            ui::label("从站地址"),
            ui::number("unit", st.unit as i64, 1, 247),
            ui::dim(if st.is_tcp() { "MBAP" } else { "RTU" }),
        ]),
        ui::status(
            format!(
                "请求 {} · 写入 {} · 错误 {}",
                st.requests, st.writes, st.errors
            ),
            "ok",
        ),
        ui::separator(),
        ui::label("保持寄存器（拖动或双击输入）"),
        json!({
            "type": "table",
            "id": "holding",
            "columns": ["地址", "值"],
            "rows": rows,
            "scroll": true,
        }),
        ui::separator(),
        ui::label("线圈"),
        json!({
            "type": "table",
            "id": "coils",
            "columns": ["地址", "状态"],
            "rows": coil_rows,
            "scroll": true,
        }),
    ]);
    pack_json(panel)
}

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_event(_idx: u32, session: u64, ptr: u32, len: u32) {
    let text = unsafe { snp_plugin_sdk::read_str(ptr, len) };
    let Ok(ev) = serde_json::from_str::<abi::UiEvent>(text) else {
        return;
    };
    let mut map = state().lock().unwrap();
    let Some(st) = map.get_mut(&session) else {
        return;
    };
    let mut changed = false;
    match ev.id.as_str() {
        "unit" => {
            if let Some(v) = ev.value.as_ref().and_then(|v| v.as_i64()) {
                st.unit = v.clamp(1, 247) as u8;
                changed = true;
            }
        }
        id if id.starts_with("hr_") => {
            if let (Some(v), Ok(i)) = (
                ev.value.as_ref().and_then(|v| v.as_i64()),
                id[3..].parse::<usize>(),
            ) && i < st.holding.len()
            {
                st.holding[i] = v.clamp(0, 65535) as u16;
                changed = true;
            }
        }
        _ => {}
    }
    if changed {
        let cfg = serde_json::to_string(&st.to_json()).unwrap_or_default();
        host::save_config(session, &cfg);
        host::repaint();
    }
}

// ==================== Modbus 帧处理 ====================

fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= b as u16;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

fn rtu_len(buf: &[u8]) -> Option<usize> {
    if buf.len() < 2 {
        return None;
    }
    let fc = buf[1];
    let n = match fc {
        0x01..=0x06 => 8,
        0x0F | 0x10 => {
            if buf.len() < 7 {
                return None;
            }
            9 + buf[6] as usize
        }
        _ => 8,
    };
    Some(n)
}

fn process_rtu(st: &mut State, session: u64) {
    while let Some(need) = rtu_len(&st.rx).filter(|n| st.rx.len() >= *n) {
        let ok = crc16(&st.rx[..need - 2]) == u16::from_le_bytes([st.rx[need - 2], st.rx[need - 1]]);
        if !ok {
            st.errors += 1;
            st.rx.drain(..1);
            continue;
        }
        let frame: Vec<u8> = st.rx.drain(..need).collect();
        let unit = frame[0];
        if unit != 0 && unit != st.unit {
            continue;
        }
        st.requests += 1;
        if let Some(pdu) = handle_pdu(st, &frame[1..need - 2]) {
            let mut out = Vec::with_capacity(pdu.len() + 3);
            out.push(st.unit);
            out.extend_from_slice(&pdu);
            let crc = crc16(&out);
            out.extend_from_slice(&crc.to_le_bytes());
            host::send(session, &out);
        }
    }
}

fn process_tcp(st: &mut State, session: u64) {
    loop {
        if st.rx.len() < 8 {
            break;
        }
        let len = u16::from_be_bytes([st.rx[4], st.rx[5]]) as usize;
        if !(2..=260).contains(&len) {
            st.rx.clear();
            st.errors += 1;
            break;
        }
        let total = 6 + len;
        if st.rx.len() < total {
            break;
        }
        let frame: Vec<u8> = st.rx.drain(..total).collect();
        let unit = frame[6];
        if unit != 0 && unit != st.unit {
            continue;
        }
        st.requests += 1;
        if let Some(pdu) = handle_pdu(st, &frame[7..]) {
            let mut out = Vec::with_capacity(pdu.len() + 7);
            out.extend_from_slice(&frame[..4]);
            let l = (pdu.len() + 1) as u16;
            out.extend_from_slice(&l.to_be_bytes());
            out.push(st.unit);
            out.extend_from_slice(&pdu);
            host::send(session, &out);
        }
    }
}

fn exception(fc: u8, code: u8) -> Vec<u8> {
    vec![fc | 0x80, code]
}

fn handle_pdu(st: &mut State, pdu: &[u8]) -> Option<Vec<u8>> {
    let fc = *pdu.first()?;
    match fc {
        0x03 => Some(read_regs(&st.holding, pdu, fc)),
        0x04 => Some(read_regs(&st.input, pdu, fc)),
        0x01 => Some(read_bits(&st.coils, pdu, fc)),
        0x02 => Some(read_bits(&st.discrete, pdu, fc)),
        0x06 => Some(write_single_reg(st, pdu)),
        0x05 => Some(write_single_coil(st, pdu)),
        0x10 => Some(write_multi_regs(st, pdu)),
        0x0F => Some(write_multi_coils(st, pdu)),
        _ => Some(exception(fc, 0x01)),
    }
}

fn read_regs(regs: &[u16], pdu: &[u8], fc: u8) -> Vec<u8> {
    if pdu.len() != 5 {
        return exception(fc, 0x03);
    }
    let start = u16::from_be_bytes([pdu[1], pdu[2]]) as usize;
    let qty = u16::from_be_bytes([pdu[3], pdu[4]]) as usize;
    if qty == 0 || qty > 125 {
        return exception(fc, 0x03);
    }
    if start + qty > regs.len() {
        return exception(fc, 0x02);
    }
    let mut out = Vec::with_capacity(2 + qty * 2);
    out.push(fc);
    out.push((qty * 2) as u8);
    for v in &regs[start..start + qty] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    out
}

fn read_bits(bits: &[bool], pdu: &[u8], fc: u8) -> Vec<u8> {
    if pdu.len() != 5 {
        return exception(fc, 0x03);
    }
    let start = u16::from_be_bytes([pdu[1], pdu[2]]) as usize;
    let qty = u16::from_be_bytes([pdu[3], pdu[4]]) as usize;
    if qty == 0 || qty > 2000 {
        return exception(fc, 0x03);
    }
    if start + qty > bits.len() {
        return exception(fc, 0x02);
    }
    let count = qty.div_ceil(8);
    let mut out = vec![fc, count as u8];
    let mut bytes = vec![0u8; count];
    for (i, b) in bits[start..start + qty].iter().enumerate() {
        if *b {
            bytes[i / 8] |= 1 << (i % 8);
        }
    }
    out.extend_from_slice(&bytes);
    out
}

fn write_single_reg(st: &mut State, pdu: &[u8]) -> Vec<u8> {
    if pdu.len() != 5 {
        return exception(0x06, 0x03);
    }
    let addr = u16::from_be_bytes([pdu[1], pdu[2]]) as usize;
    let value = u16::from_be_bytes([pdu[3], pdu[4]]);
    if addr >= st.holding.len() {
        return exception(0x06, 0x02);
    }
    st.holding[addr] = value;
    st.writes += 1;
    pdu.to_vec()
}

fn write_single_coil(st: &mut State, pdu: &[u8]) -> Vec<u8> {
    if pdu.len() != 5 {
        return exception(0x05, 0x03);
    }
    let addr = u16::from_be_bytes([pdu[1], pdu[2]]) as usize;
    let raw = u16::from_be_bytes([pdu[3], pdu[4]]);
    let value = match raw {
        0xFF00 => true,
        0x0000 => false,
        _ => return exception(0x05, 0x03),
    };
    if addr >= st.coils.len() {
        return exception(0x05, 0x02);
    }
    st.coils[addr] = value;
    st.writes += 1;
    pdu.to_vec()
}

fn write_multi_regs(st: &mut State, pdu: &[u8]) -> Vec<u8> {
    if pdu.len() < 6 {
        return exception(0x10, 0x03);
    }
    let start = u16::from_be_bytes([pdu[1], pdu[2]]) as usize;
    let qty = u16::from_be_bytes([pdu[3], pdu[4]]) as usize;
    let count = pdu[5] as usize;
    if qty == 0 || qty > 123 || count != qty * 2 || pdu.len() != 6 + count {
        return exception(0x10, 0x03);
    }
    if start + qty > st.holding.len() {
        return exception(0x10, 0x02);
    }
    for i in 0..qty {
        let v = u16::from_be_bytes([pdu[6 + i * 2], pdu[7 + i * 2]]);
        st.holding[start + i] = v;
    }
    st.writes += 1;
    pdu[..5].to_vec()
}

fn write_multi_coils(st: &mut State, pdu: &[u8]) -> Vec<u8> {
    if pdu.len() < 6 {
        return exception(0x0F, 0x03);
    }
    let start = u16::from_be_bytes([pdu[1], pdu[2]]) as usize;
    let qty = u16::from_be_bytes([pdu[3], pdu[4]]) as usize;
    let count = pdu[5] as usize;
    if qty == 0 || qty > 1968 || count != qty.div_ceil(8) || pdu.len() != 6 + count {
        return exception(0x0F, 0x03);
    }
    if start + qty > st.coils.len() {
        return exception(0x0F, 0x02);
    }
    for i in 0..qty {
        let bit = (pdu[6 + i / 8] >> (i % 8)) & 1 == 1;
        st.coils[start + i] = bit;
    }
    st.writes += 1;
    pdu[..5].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_reference() {
        // 01 03 00 00 00 0A 的 CRC（参考值 C5 CD）
        let crc = crc16(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x0A]);
        assert_eq!(crc, 0xCDC5);
    }

    #[test]
    fn read_holding_response() {
        let mut st = State::default();
        st.holding[0] = 0x1234;
        let pdu = [0x03, 0x00, 0x00, 0x00, 0x02];
        let out = handle_pdu(&mut st, &pdu).unwrap();
        assert_eq!(out[0], 0x03);
        assert_eq!(out[1], 4);
        assert_eq!(&out[2..4], &[0x12, 0x34]);
    }

    #[test]
    fn illegal_address() {
        let mut st = State::default();
        let pdu = [0x03, 0x00, 0x7F, 0x00, 0x02];
        let out = handle_pdu(&mut st, &pdu).unwrap();
        assert_eq!(out, vec![0x83, 0x02]);
    }
}
