//! Modbus RTU / MBAP 从站模拟器（wasm 插件，插件 ABI v1）。
//!
//! 绑定到串口 / TCP / UDP 会话后自动识别 RTU 与 MBAP 帧，按寄存器表应答
//! FC 01/02/03/04/05/06/0F/10，支持异常码、广播、应答延时与报文记录。
//! 界面嵌在会话面板里：保持寄存器 / 输入寄存器 / 线圈 / 离散输入 / 报文 五个页签。

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

use snp_plugin_abi as abi;
use snp_plugin_sdk::{Value, host, json, pack_json, ui};

snp_plugin_sdk::export_abi!();

/// 寄存器/线圈数量（地址从 0 开始）。
const REG_COUNT: usize = 100;
const COIL_COUNT: usize = 64;
/// 报文记录保留条数。
const LOG_LIMIT: usize = 60;

#[derive(Clone)]
struct Entry {
    ms: u64,
    tx: bool,
    text: String,
}

#[derive(Clone)]
struct State {
    kind: String,
    /// 从站地址（1–247；0 表示只写不应答的广播地址，仅用于收）
    unit: u8,
    /// RTU / TCP / 自动
    mode: String,
    /// 是否应答（关闭后只统计不回复）
    respond: bool,
    /// 应答延时（ms）
    delay: u16,
    holding: Vec<u16>,
    input: Vec<u16>,
    coils: Vec<bool>,
    discrete: Vec<bool>,
    names: Vec<String>,
    rx: Vec<u8>,
    pending: VecDeque<(u64, Vec<u8>)>,
    log: VecDeque<Entry>,
    requests: u64,
    writes: u64,
    exceptions: u64,
    crc_errors: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            kind: String::new(),
            unit: 1,
            mode: "auto".into(),
            respond: true,
            delay: 0,
            holding: vec![0; REG_COUNT],
            input: vec![0; REG_COUNT],
            coils: vec![false; COIL_COUNT],
            discrete: vec![false; COIL_COUNT],
            names: vec![String::new(); REG_COUNT],
            rx: Vec::new(),
            pending: VecDeque::new(),
            log: VecDeque::new(),
            requests: 0,
            writes: 0,
            exceptions: 0,
            crc_errors: 0,
        }
    }
}

impl State {
    fn is_tcp_like(&self) -> bool {
        match self.mode.as_str() {
            "tcp" => true,
            "rtu" => false,
            _ => self.kind.starts_with("tcp"),
        }
    }

    fn log(&mut self, tx: bool, text: impl Into<String>) {
        let ms = host::now_ms();
        self.log.push_back(Entry {
            ms,
            tx,
            text: text.into(),
        });
        while self.log.len() > LOG_LIMIT {
            self.log.pop_front();
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "unit": self.unit,
            "mode": self.mode,
            "respond": self.respond,
            "delay": self.delay,
            "holding": self.holding,
            "input": self.input,
            "coils": self.coils,
            "discrete": self.discrete,
            "names": self.names,
        })
    }

    fn apply(&mut self, cfg: &str) {
        let Ok(v) = serde_json::from_str::<Value>(cfg) else {
            return;
        };
        if let Some(unit) = v.get("unit").and_then(|x| x.as_u64()) {
            self.unit = unit.clamp(1, 247) as u8;
        }
        if let Some(mode) = v.get("mode").and_then(|x| x.as_str()) {
            self.mode = mode.to_owned();
        }
        if let Some(b) = v.get("respond").and_then(|x| x.as_bool()) {
            self.respond = b;
        }
        if let Some(d) = v.get("delay").and_then(|x| x.as_u64()) {
            self.delay = d.min(10_000) as u16;
        }
        for (key, target) in [("holding", &mut self.holding), ("input", &mut self.input)] {
            if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
                for (i, item) in arr.iter().take(target.len()).enumerate() {
                    if let Some(n) = item.as_u64() {
                        target[i] = n as u16;
                    }
                }
            }
        }
        for (key, target) in [("coils", &mut self.coils), ("discrete", &mut self.discrete)] {
            if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
                for (i, item) in arr.iter().take(target.len()).enumerate() {
                    target[i] = item.as_bool().unwrap_or(false);
                }
            }
        }
        if let Some(arr) = v.get("names").and_then(|x| x.as_array()) {
            for (i, item) in arr.iter().take(self.names.len()).enumerate() {
                if let Some(s) = item.as_str() {
                    self.names[i] = s.to_owned();
                }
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
) {
    let kind = unsafe { snp_plugin_sdk::read_str(kind_ptr, kind_len) };
    let cfg = unsafe { snp_plugin_sdk::read_str(cfg_ptr, cfg_len) };
    let mut map = state().lock().unwrap();
    let mut st = State {
        kind: kind.to_owned(),
        ..Default::default()
    };
    st.apply(&cfg);
    map.insert(session, st);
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
    ptr: u32,
    len: u32,
    _peer_ptr: u32,
    _peer_len: u32,
) {
    let data = unsafe { snp_plugin_sdk::read_bytes(ptr, len) };
    let mut map = state().lock().unwrap();
    let Some(st) = map.get_mut(&session) else {
        return;
    };
    st.rx.extend_from_slice(&data);
    if st.rx.len() > 4096 {
        let keep = st.rx.len() - 512;
        st.rx.drain(..keep);
        st.crc_errors += 1;
    }
    pump(st, session);
}

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_tx(_idx: u32, _session: u64, _ptr: u32, _len: u32) {}

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_tick(_idx: u32, session: u64, now_ms: u64) {
    let mut map = state().lock().unwrap();
    let Some(st) = map.get_mut(&session) else {
        return;
    };
    while let Some((due, _)) = st.pending.front() {
        if *due > now_ms {
            break;
        }
        if let Some((_, frame)) = st.pending.pop_front() {
            host::send(session, &frame);
        }
    }
}

// ==================== 帧处理 ====================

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

/// RTU 帧总长（含地址、功能码、数据和 2 字节 CRC）。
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
        _ => return None,
    };
    Some(n)
}

/// MBAP 帧总长：6 字节头 + 长度字段。
fn mbap_len(buf: &[u8]) -> Option<usize> {
    if buf.len() < 6 {
        return None;
    }
    if buf[2] != 0 || buf[3] != 0 {
        return None;
    }
    let len = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    if !(2..=260).contains(&len) {
        return None;
    }
    Some(6 + len)
}

fn pump(st: &mut State, session: u64) {
    loop {
        if st.rx.len() < 4 {
            break;
        }
        // 1) 完整且 CRC 正确的 RTU 帧（TCP 上的 RTU over TCP 也走这里）
        if let Some(need) = rtu_len(&st.rx).filter(|n| st.rx.len() >= *n) {
            let good =
                crc16(&st.rx[..need - 2]) == u16::from_le_bytes([st.rx[need - 2], st.rx[need - 1]]);
            if good {
                let frame: Vec<u8> = st.rx.drain(..need).collect();
                apply_rtu(st, session, frame);
                continue;
            }
            // 完整但 CRC 不对：丢一个字节重新同步
            st.rx.drain(..1);
            st.crc_errors += 1;
            continue;
        }
        // 2) MBAP
        if st.is_tcp_like()
            && let Some(total) = mbap_len(&st.rx)
        {
            if st.rx.len() < total {
                break;
            }
            let frame: Vec<u8> = st.rx.drain(..total).collect();
            apply_mbap(st, session, frame);
            continue;
        }
        // 3) 既不是完整 RTU 也不是 MBAP：等更多数据
        break;
    }
}

fn apply_rtu(st: &mut State, session: u64, frame: Vec<u8>) {
    let need = frame.len();
    let unit = frame[0];
    let pdu = &frame[1..need - 2];
    if unit != 0 && unit != st.unit {
        return;
    }
    st.requests += 1;
    let Some(reply) = handle_pdu(st, pdu) else {
        return;
    };
    let fc = pdu.first().copied().unwrap_or(0);
    if reply.len() == 2 && reply[0] == fc | 0x80 {
        st.exceptions += 1;
        st.log(false, format!("{} 异常 0x{:02X}", fc_name(fc), reply[1]));
    } else {
        st.log(
            false,
            format!(
                "{} {}",
                fc_name(fc),
                if unit == 0 {
                    "（广播，不应答）"
                } else {
                    "应答"
                }
            ),
        );
    }
    if unit == 0 || !st.respond {
        return;
    }
    let mut out = Vec::with_capacity(reply.len() + 3);
    out.push(st.unit);
    out.extend_from_slice(&reply);
    let crc = crc16(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    send(st, session, out);
}

fn apply_mbap(st: &mut State, session: u64, frame: Vec<u8>) {
    let unit = frame[6];
    let pdu = &frame[7..];
    if unit != 0 && unit != st.unit {
        return;
    }
    st.requests += 1;
    let Some(reply) = handle_pdu(st, pdu) else {
        return;
    };
    let fc = pdu.first().copied().unwrap_or(0);
    if reply.len() == 2 && reply[0] == fc | 0x80 {
        st.exceptions += 1;
        st.log(false, format!("{} 异常 0x{:02X}", fc_name(fc), reply[1]));
    } else {
        st.log(
            false,
            format!(
                "{} {}",
                fc_name(fc),
                if unit == 0 {
                    "（广播，不应答）"
                } else {
                    "应答"
                }
            ),
        );
    }
    if unit == 0 || !st.respond {
        return;
    }
    let mut out = Vec::with_capacity(reply.len() + 7);
    out.extend_from_slice(&frame[..4]);
    out.extend_from_slice(&((reply.len() + 1) as u16).to_be_bytes());
    out.push(st.unit);
    out.extend_from_slice(&reply);
    send(st, session, out);
}

/// 直接发或按 `delay` 排队（在 tick 里发）。
fn send(st: &mut State, session: u64, frame: Vec<u8>) {
    if st.delay == 0 {
        host::send(session, &frame);
        return;
    }
    let due = host::now_ms() + st.delay as u64;
    st.pending.push_back((due, frame));
    if st.pending.len() > 32 {
        st.pending.pop_front();
    }
}

fn fc_name(fc: u8) -> &'static str {
    match fc {
        0x01 => "FC01 读线圈",
        0x02 => "FC02 读离散输入",
        0x03 => "FC03 读保持寄存器",
        0x04 => "FC04 读输入寄存器",
        0x05 => "FC05 写单线圈",
        0x06 => "FC06 写单寄存器",
        0x0F => "FC0F 写多线圈",
        0x10 => "FC10 写多寄存器",
        _ => "未知功能码",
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

// ==================== 界面 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_ui(_idx: u32, session: u64) -> u64 {
    let map = state().lock().unwrap();
    let Some(st) = map.get(&session) else {
        return pack_json(ui::label("会话未绑定"));
    };

    let mut holding_rows = Vec::with_capacity(st.holding.len());
    for (i, value) in st.holding.iter().enumerate() {
        holding_rows.push(json!({
            "cells": [
                { "text": format!("{i:04}") },
                { "text": st.names[i], "editable": true, "id": format!("n_h_{i}") },
                { "number": value, "id": format!("h_{i}") },
                { "text": format!("{value:04X}") },
            ]
        }));
    }
    let input_rows: Vec<Value> = st
        .input
        .iter()
        .enumerate()
        .map(|(i, v)| {
            json!({
                "cells": [
                    { "text": format!("{i:04}") },
                    { "text": format!("{v:04X}") },
                    { "text": v.to_string() },
                ]
            })
        })
        .collect();
    let coil_rows: Vec<Value> = st
        .coils
        .iter()
        .enumerate()
        .map(|(i, v)| {
            json!({
                "cells": [
                    { "text": format!("{i:04}") },
                    { "checked": v, "id": format!("c_{i}") },
                ]
            })
        })
        .collect();
    let discrete_rows: Vec<Value> = st
        .discrete
        .iter()
        .enumerate()
        .map(|(i, v)| {
            json!({
                "cells": [
                    { "text": format!("{i:04}") },
                    { "text": if *v { "ON" } else { "OFF" } },
                ]
            })
        })
        .collect();
    let log_rows: Vec<Value> = st
        .log
        .iter()
        .rev()
        .map(|e| {
            json!({
                "cells": [
                    { "text": format_time(e.ms) },
                    { "text": if e.tx { "TX" } else { "RX" } },
                    { "text": e.text },
                ]
            })
        })
        .collect();

    let panel = ui::vstack(vec![
        ui::hstack(vec![
            ui::label("从站地址"),
            ui::number("unit", st.unit as i64, 1, 247),
            ui::label("模式"),
            ui::combo(
                "mode",
                match st.mode.as_str() {
                    "rtu" => "RTU",
                    "tcp" => "TCP",
                    _ => "自动",
                },
                vec!["自动".into(), "RTU".into(), "TCP".into()],
            ),
            ui::checkbox("respond", "应答", st.respond),
            ui::label("延迟"),
            ui::number("delay", st.delay as i64, 0, 10_000),
            ui::dim("ms"),
            ui::button("clear", "清零"),
            ui::button("rand", "随机填充"),
        ]),
        ui::status(
            format!(
                "请求 {} · 写 {} · 异常 {} · CRC 错 {}",
                st.requests, st.writes, st.exceptions, st.crc_errors
            ),
            if st.crc_errors > 0 { "warn" } else { "ok" },
        ),
        json!({
            "type": "tabs",
            "id": "sect",
            "value": "hold",
            "items": [
                { "id": "hold", "label": format!("保持寄存器 {}", st.holding.len()), "content": {
                    "type": "table", "id": "hold",
                    "columns": ["地址", "名称", "值", "HEX"],
                    "rows": holding_rows,
                }},
                { "id": "input", "label": format!("输入寄存器 {}", st.input.len()), "content": {
                    "type": "table", "id": "input",
                    "columns": ["地址", "HEX", "值"],
                    "rows": input_rows,
                }},
                { "id": "coils", "label": format!("线圈 {}", st.coils.len()), "content": {
                    "type": "table", "id": "coils",
                    "columns": ["地址", "状态"],
                    "rows": coil_rows,
                }},
                { "id": "discrete", "label": format!("离散输入 {}", st.discrete.len()), "content": {
                    "type": "table", "id": "discrete",
                    "columns": ["地址", "状态"],
                    "rows": discrete_rows,
                }},
                { "id": "log", "label": "报文", "content": {
                    "type": "table", "id": "log",
                    "columns": ["时间", "方向", "说明"],
                    "rows": log_rows,
                }},
            ]
        }),
    ]);
    pack_json(panel)
}

fn format_time(ms: u64) -> String {
    let total = ms / 1000;
    let h = (total / 3600) % 24;
    let m = (total / 60) % 60;
    let s = total % 60;
    let frac = ms % 1000;
    format!("{h:02}:{m:02}:{s:02}.{frac:03}")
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
    let mut changed = true;
    let value = || ev.value.clone().unwrap_or(Value::Null);
    match ev.id.as_str() {
        "unit" => {
            if let Some(v) = value().as_i64() {
                st.unit = v.clamp(1, 247) as u8;
            }
        }
        "mode" => {
            st.mode = match value().as_str().unwrap_or("自动") {
                "RTU" => "rtu".into(),
                "TCP" => "tcp".into(),
                _ => "auto".into(),
            };
        }
        "respond" => st.respond = value().as_bool().unwrap_or(true),
        "delay" => {
            if let Some(v) = value().as_i64() {
                st.delay = v.clamp(0, 10_000) as u16;
            }
        }
        "clear" => {
            st.holding.iter_mut().for_each(|v| *v = 0);
            st.input.iter_mut().for_each(|v| *v = 0);
            st.coils.iter_mut().for_each(|v| *v = false);
            st.discrete.iter_mut().for_each(|v| *v = false);
            st.log.clear();
            st.requests = 0;
            st.writes = 0;
            st.exceptions = 0;
            st.crc_errors = 0;
        }
        "rand" => {
            let mut seed = host::now_ms() | 1;
            let mut next = || {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                (seed >> 33) as u16
            };
            for v in st.holding.iter_mut() {
                *v = next();
            }
            for v in st.input.iter_mut() {
                *v = next();
            }
            for c in st.coils.iter_mut() {
                *c = next() & 1 == 1;
            }
            for c in st.discrete.iter_mut() {
                *c = next() & 1 == 1;
            }
        }
        id if id.starts_with("h_") => {
            if let (Some(v), Ok(i)) = (value().as_i64(), id[2..].parse::<usize>())
                && i < st.holding.len()
            {
                st.holding[i] = v.clamp(0, 65535) as u16;
            }
        }
        id if id.starts_with("c_") => {
            if let (Some(v), Ok(i)) = (value().as_bool(), id[2..].parse::<usize>())
                && i < st.coils.len()
            {
                st.coils[i] = v;
            }
        }
        id if id.starts_with("n_h_") => {
            if let (Some(v), Ok(i)) = (
                value().as_str().map(str::to_owned),
                id[4..].parse::<usize>(),
            ) && i < st.names.len()
            {
                st.names[i] = v;
            }
        }
        _ => changed = false,
    }
    if changed {
        let cfg = serde_json::to_string(&st.to_json()).unwrap_or_default();
        host::save_config(session, &cfg);
        host::repaint();
    }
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

    #[test]
    fn bad_quantity_is_exception_3() {
        let mut st = State::default();
        let pdu = [0x03, 0x00, 0x00, 0x00, 0x00];
        assert_eq!(handle_pdu(&mut st, &pdu).unwrap(), vec![0x83, 0x03]);
    }

    #[test]
    fn write_multi_regs_boundary() {
        let mut st = State::default();
        // 起始 99、数量 2 → 越界（共 100 个寄存器）
        let pdu = [0x10, 0x00, 0x63, 0x00, 0x02, 0x04, 0x11, 0x22, 0x33, 0x44];
        assert_eq!(handle_pdu(&mut st, &pdu).unwrap(), vec![0x90, 0x02]);
    }

    #[test]
    fn mbap_length_parse() {
        // 事务 0x0001、协议 0、长度 6（unit + 5 字节 PDU）
        let buf = [
            0x00, 0x01, 0x00, 0x00, 0x00, 0x06, 0x01, 0x03, 0x00, 0x00, 0x00, 0x02,
        ];
        assert_eq!(mbap_len(&buf), Some(12));
        assert_eq!(mbap_len(&buf[..4]), None);
    }
}
