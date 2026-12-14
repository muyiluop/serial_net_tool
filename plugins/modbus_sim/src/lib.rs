//! Modbus RTU / MBAP 从站模拟器（wasm 插件，插件 ABI v1）。
//!
//! v3：不再固定 100 张寄存器表，改成**动态点表**——每个点带数据类型（Bool/Int16/Float32…）
//! 与字节序（AB/BA/ABCD/CDAB/BADC/DCBA），地址按点位映射，未定义地址读回 0。
//! 点位可以挂**值生成器**（积分/斜坡/正弦/随机/计数/跟随），再配合**事件规则**
//! （触发 + 表达式条件 + 动作）模拟真实设备的行为，例如"开泵→液位上涨→到上限自动停泵"。
//!
//! 报文日志不再由插件维护：宿主已有通信日志，重复记录没有意义。

mod expr;
mod model;

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

use expr::Expr;
use model::{Area, DType, Gen, Point, WordOrder, trim_num};
use snp_plugin_abi as abi;
use snp_plugin_sdk::{Value, host, json, pack_json, ui};

snp_plugin_sdk::export_abi!();

/// 配置格式版本（v2 的固定寄存器表不再迁移）。
const CONFIG_VERSION: u32 = 3;

// ==================== 规则 ====================

#[derive(Clone, Debug, PartialEq)]
enum Trigger {
    /// 每个模拟步都评估（靠条件过滤）
    Always,
    /// 主机写入某个点
    OnWrite(String),
    /// 某个点的值发生变化
    OnChange(String),
    /// 固定周期
    Every(u32),
}

#[derive(Clone, Debug)]
struct Rule {
    id: u32,
    name: String,
    enabled: bool,
    trigger: Trigger,
    /// 条件表达式（空 = 恒真）
    cond: String,
    /// 动作，一行一条：`set 点 = 表达式` / `toggle 点` / `gen 点 = 积分 20 0 1000` / `log "文本"`
    actions: String,
    cooldown_ms: u32,
    once: bool,
    // 运行期
    acc_ms: u32,
    last_fire: u64,
    fired: bool,
}

impl Rule {
    fn trigger_text(&self) -> String {
        match &self.trigger {
            Trigger::Always => "每步".into(),
            Trigger::OnWrite(name) => format!("写入 {name}"),
            Trigger::OnChange(name) => format!("{name} 变化"),
            Trigger::Every(ms) => format!("每 {ms}ms"),
        }
    }
}

// ==================== 编辑草稿 ====================

#[derive(Clone)]
struct PointDraft {
    id: u32,
    name: String,
    area: Area,
    addr: String,
    dtype: DType,
    order: WordOrder,
    scale: String,
    offset: String,
    value: String,
    writable: bool,
}

impl PointDraft {
    fn new() -> Self {
        Self {
            id: 0,
            name: String::new(),
            area: Area::Holding,
            addr: "0".into(),
            dtype: DType::U16,
            order: WordOrder::AB,
            scale: "1".into(),
            offset: "0".into(),
            value: "0".into(),
            writable: true,
        }
    }

    fn from_point(p: &Point) -> Self {
        Self {
            id: p.id,
            name: p.name.clone(),
            area: p.area,
            addr: p.addr.to_string(),
            dtype: p.dtype,
            order: p.order,
            scale: trim_num(p.scale),
            offset: trim_num(p.offset),
            value: trim_num(p.value),
            writable: p.writable,
        }
    }
}

#[derive(Clone)]
struct GenDraft {
    point: u32,
    kind: String,
    params: String,
    src: String,
}

#[derive(Clone)]
struct RuleDraft {
    id: u32,
    name: String,
    when: String,
    point: String,
    every: String,
    cond: String,
    actions: String,
    cooldown: String,
    once: bool,
}

impl RuleDraft {
    fn new(points: &[Point]) -> Self {
        Self {
            id: 0,
            name: String::new(),
            when: "always".into(),
            point: points.first().map(|p| p.name.clone()).unwrap_or_default(),
            every: "1000".into(),
            cond: String::new(),
            actions: String::new(),
            cooldown: "0".into(),
            once: false,
        }
    }

    fn from_rule(r: &Rule) -> Self {
        let (when, point, every) = match &r.trigger {
            Trigger::Always => ("always", String::new(), "1000".to_owned()),
            Trigger::OnWrite(n) => ("write", n.clone(), "1000".to_owned()),
            Trigger::OnChange(n) => ("change", n.clone(), "1000".to_owned()),
            Trigger::Every(ms) => ("every", String::new(), ms.to_string()),
        };
        Self {
            id: r.id,
            name: r.name.clone(),
            when: when.into(),
            point,
            every,
            cond: r.cond.clone(),
            actions: r.actions.clone(),
            cooldown: r.cooldown_ms.to_string(),
            once: r.once,
        }
    }
}

#[derive(Clone)]
enum Edit {
    None,
    Point(PointDraft),
    Gen(GenDraft),
    Rule(RuleDraft),
}

// ==================== 状态 ====================

struct State {
    kind: String,
    unit: u8,
    /// auto / rtu / tcp
    mode: String,
    respond: bool,
    delay: u16,
    /// 模拟运行（暂停后点位不再自己变化，但仍应答请求）
    running: bool,
    tick_ms: u32,
    points: Vec<Point>,
    rules: Vec<Rule>,
    next_id: u32,
    rx: Vec<u8>,
    pending: VecDeque<(u64, Vec<u8>)>,
    requests: u64,
    writes: u64,
    exceptions: u64,
    crc_errors: u64,
    /// 本拍被主机写入的点名
    written: Vec<String>,
    /// 上一拍结束时的值快照
    prev: HashMap<String, f64>,
    edit: Edit,
    message: String,
    /// 提示是错误（红）还是普通说明（绿）
    message_err: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            kind: String::new(),
            unit: 1,
            mode: "auto".into(),
            respond: true,
            delay: 0,
            running: true,
            tick_ms: 100,
            points: Vec::new(),
            rules: Vec::new(),
            next_id: 1,
            rx: Vec::new(),
            pending: VecDeque::new(),
            requests: 0,
            writes: 0,
            exceptions: 0,
            crc_errors: 0,
            written: Vec::new(),
            prev: HashMap::new(),
            edit: Edit::None,
            message: String::new(),
            message_err: false,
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

    fn point(&self, name: &str) -> Option<&Point> {
        self.points.iter().find(|p| p.name == name)
    }

    fn point_mut(&mut self, name: &str) -> Option<&mut Point> {
        self.points.iter_mut().find(|p| p.name == name)
    }

    fn value_of(&self, name: &str) -> Option<f64> {
        self.point(name).map(|p| p.value)
    }

    fn changed_points(&self) -> Vec<String> {
        self.points
            .iter()
            .filter(|p| {
                self.prev
                    .get(&p.name)
                    .is_some_and(|old| (old - p.value).abs() > 1e-9)
            })
            .map(|p| p.name.clone())
            .collect()
    }

    fn snapshot(&mut self) {
        self.prev = self
            .points
            .iter()
            .map(|p| (p.name.clone(), p.value))
            .collect();
    }

    // ---- 点位读写映射 ----

    fn read_registers(&self, area: Area, start: u16, qty: u16) -> Vec<u16> {
        let mut out = vec![0u16; qty as usize];
        let begin = start as u32;
        let end = begin + qty as u32;
        for p in self.points.iter().filter(|p| p.area == area) {
            for (i, word) in p.encode().iter().enumerate() {
                let addr = p.addr as u32 + i as u32;
                if addr >= begin && addr < end {
                    out[(addr - begin) as usize] = *word;
                }
            }
        }
        out
    }

    fn read_bits(&self, area: Area, start: u16, qty: u16) -> Vec<bool> {
        let mut out = vec![false; qty as usize];
        let begin = start as u32;
        let end = begin + qty as u32;
        for p in self.points.iter().filter(|p| p.area == area) {
            let addr = p.addr as u32;
            if addr >= begin && addr < end {
                out[(addr - begin) as usize] = p.bit();
            }
        }
        out
    }

    fn write_registers(&mut self, area: Area, start: u16, values: &[u16]) -> Vec<String> {
        let mut written = Vec::new();
        let begin = start as u32;
        let end = begin + values.len() as u32;
        for p in self.points.iter_mut() {
            if p.area != area || !p.writable {
                continue;
            }
            let mut words = p.encode();
            let mut touched = false;
            for (i, word) in values.iter().enumerate() {
                let addr = begin + i as u32;
                if addr >= p.addr as u32 && addr <= p.end() {
                    let idx = (addr - p.addr as u32) as usize;
                    if idx < words.len() {
                        words[idx] = *word;
                        touched = true;
                    }
                }
            }
            if touched && (p.addr as u32) < end {
                p.decode(&words);
                // 主机写入后接管，生成器停手，避免下一拍被覆盖
                p.generator = Gen::Static;
                written.push(p.name.clone());
            }
        }
        written
    }

    fn write_bits(&mut self, area: Area, start: u16, bits: &[bool]) -> Vec<String> {
        let mut written = Vec::new();
        for p in self.points.iter_mut() {
            if p.area != area || !p.writable {
                continue;
            }
            for (i, bit) in bits.iter().enumerate() {
                if p.addr as u32 == start as u32 + i as u32 {
                    p.value = if *bit { 1.0 } else { 0.0 };
                    p.generator = Gen::Static;
                    written.push(p.name.clone());
                    break;
                }
            }
        }
        written
    }

    // ---- 序列化 ----

    fn to_json(&self) -> Value {
        json!({
            "version": CONFIG_VERSION,
            "unit": self.unit,
            "mode": self.mode,
            "respond": self.respond,
            "delay": self.delay,
            "running": self.running,
            "tick_ms": self.tick_ms,
            "points": self.points.iter().map(|p| json!({
                "id": p.id,
                "name": p.name,
                "area": p.area.code(),
                "addr": p.addr,
                "type": p.dtype.code(),
                "order": p.order.code(),
                "scale": p.scale,
                "offset": p.offset,
                "writable": p.writable,
                "value": p.value,
                "gen": { "kind": p.generator.kind(), "params": p.generator.params(), "src": match &p.generator {
                    Gen::Follow { src, .. } => *src,
                    _ => 0,
                }},
            })).collect::<Vec<_>>(),
            "rules": self.rules.iter().map(|r| json!({
                "id": r.id,
                "name": r.name,
                "enabled": r.enabled,
                "trigger": r.trigger_text_raw(),
                "cond": r.cond,
                "actions": r.actions,
                "cooldown": r.cooldown_ms,
                "once": r.once,
            })).collect::<Vec<_>>(),
        })
    }

    fn apply(&mut self, cfg: &str) {
        let Ok(v) = serde_json::from_str::<Value>(cfg) else {
            return;
        };
        if v.get("version").and_then(|x| x.as_u64()) != Some(CONFIG_VERSION as u64) {
            // v2 及更早的固定寄存器表不再迁移
            return;
        }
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
        if let Some(b) = v.get("running").and_then(|x| x.as_bool()) {
            self.running = b;
        }
        if let Some(t) = v.get("tick_ms").and_then(|x| x.as_u64()) {
            self.tick_ms = t.clamp(20, 2000) as u32;
        }
        self.points.clear();
        self.rules.clear();
        self.next_id = 1;
        if let Some(list) = v.get("points").and_then(|x| x.as_array()) {
            for item in list {
                let name = item
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_owned();
                let id = item.get("id").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let mut p = Point::new(
                    id.max(1),
                    name,
                    Area::from_code(item.get("area").and_then(|x| x.as_str()).unwrap_or("")),
                    item.get("addr").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
                    DType::from_code(item.get("type").and_then(|x| x.as_str()).unwrap_or("")),
                );
                p.order = WordOrder::from_code(
                    item.get("order").and_then(|x| x.as_str()).unwrap_or("AB"),
                );
                if p.area.is_bits() {
                    p.dtype = DType::Bool;
                    p.order = WordOrder::AB;
                }
                p.scale = item.get("scale").and_then(|x| x.as_f64()).unwrap_or(1.0);
                p.offset = item.get("offset").and_then(|x| x.as_f64()).unwrap_or(0.0);
                p.writable = item
                    .get("writable")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(p.area.writable());
                p.value = item.get("value").and_then(|x| x.as_f64()).unwrap_or(0.0);
                if let Some(g) = item.get("gen") {
                    let kind = g.get("kind").and_then(|x| x.as_str()).unwrap_or("static");
                    let params = g.get("params").and_then(|x| x.as_str()).unwrap_or("");
                    let src = g.get("src").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                    p.generator = Gen::parse(kind, params, src).unwrap_or(Gen::Static);
                }
                self.next_id = self.next_id.max(p.id + 1);
                self.points.push(p);
            }
        }
        if let Some(list) = v.get("rules").and_then(|x| x.as_array()) {
            for item in list {
                let id = item.get("id").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let trigger = parse_trigger(
                    item.get("trigger")
                        .and_then(|x| x.as_str())
                        .unwrap_or("always"),
                );
                let rule = Rule {
                    id: id.max(1),
                    name: item
                        .get("name")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_owned(),
                    enabled: item
                        .get("enabled")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(true),
                    trigger,
                    cond: item
                        .get("cond")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_owned(),
                    actions: item
                        .get("actions")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_owned(),
                    cooldown_ms: item.get("cooldown").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                    once: item.get("once").and_then(|x| x.as_bool()).unwrap_or(false),
                    acc_ms: 0,
                    last_fire: 0,
                    fired: false,
                };
                self.next_id = self.next_id.max(rule.id + 1);
                self.rules.push(rule);
            }
        }
        self.snapshot();
    }
}

impl Rule {
    /// 触发器的存储形式：`always` / `write:点名` / `change:点名` / `every:毫秒`
    fn trigger_text_raw(&self) -> String {
        match &self.trigger {
            Trigger::Always => "always".into(),
            Trigger::OnWrite(n) => format!("write:{n}"),
            Trigger::OnChange(n) => format!("change:{n}"),
            Trigger::Every(ms) => format!("every:{ms}"),
        }
    }
}

fn parse_trigger(text: &str) -> Trigger {
    if let Some(name) = text.strip_prefix("write:") {
        return Trigger::OnWrite(name.to_owned());
    }
    if let Some(name) = text.strip_prefix("change:") {
        return Trigger::OnChange(name.to_owned());
    }
    if let Some(ms) = text.strip_prefix("every:") {
        return Trigger::Every(ms.parse::<u32>().unwrap_or(1000).max(20));
    }
    Trigger::Always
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
    st.apply(cfg);
    st.snapshot();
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
    st.rx.extend_from_slice(data);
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
    // 延时应答
    while let Some((due, _)) = st.pending.front() {
        if *due > now_ms {
            break;
        }
        if let Some((_, frame)) = st.pending.pop_front() {
            host::send(session, &frame);
        }
    }
    if !st.running {
        st.snapshot();
        return;
    }
    let dt = st.tick_ms;
    // 1) 推进生成器（先算好跟随源，避免同时可变/不可变借用）
    let follow_src: Vec<Option<f64>> = st
        .points
        .iter()
        .map(|p| match &p.generator {
            Gen::Follow { src, .. } => st.points.iter().find(|x| x.id == *src).map(|x| x.value),
            _ => None,
        })
        .collect();
    let mut dirty = false;
    for (i, p) in st.points.iter_mut().enumerate() {
        if p.generator.step(&mut p.value, dt, follow_src[i]) {
            dirty = true;
        }
    }
    // 2) 跑规则
    if st.run_rules(now_ms, dt) {
        dirty = true;
    }
    // 3) 记录本拍的值，供下一拍判断"变化"
    st.snapshot();
    st.written.clear();
    // 只有真的动了才请求重绘，空闲时不空转
    if dirty {
        host::repaint();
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

/// 从站只收**请求**帧：按功能码推断总长度（含 CRC）。
fn rtu_len(buf: &[u8]) -> Option<usize> {
    if buf.len() < 4 {
        return None;
    }
    let fc = buf[1] & 0x7F;
    let len = match fc {
        0x01..=0x06 => 8,
        0x0F | 0x10 => {
            if buf.len() >= 7 {
                9 + buf[6] as usize
            } else {
                return None;
            }
        }
        _ => return None,
    };
    (buf.len() >= len).then_some(len)
}

fn mbap_len(buf: &[u8]) -> Option<usize> {
    if buf.len() < 6 {
        return None;
    }
    let proto = u16::from_be_bytes([buf[2], buf[3]]);
    if proto != 0 {
        return None;
    }
    let len = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let total = 6 + len;
    (len >= 2 && buf.len() >= total).then_some(total)
}

/// 从接收缓冲里切帧。
fn pump(st: &mut State, session: u64) {
    let tcp = st.is_tcp_like();
    loop {
        if st.rx.is_empty() {
            return;
        }
        if tcp {
            let Some(total) = mbap_len(&st.rx) else {
                if st.rx.len() > 260 {
                    st.rx.clear();
                }
                return;
            };
            let frame: Vec<u8> = st.rx.drain(..total).collect();
            apply_mbap(st, session, frame);
        } else {
            let Some(total) = rtu_len(&st.rx) else {
                if st.rx.len() > 260 {
                    st.crc_errors += 1;
                    st.rx.clear();
                }
                return;
            };
            let frame: Vec<u8> = st.rx.drain(..total).collect();
            let crc = crc16(&frame[..frame.len() - 2]);
            if frame[frame.len() - 2..] != crc.to_le_bytes() {
                st.crc_errors += 1;
                // CRC 不对就丢掉首字节重新找同步点
                if !st.rx.is_empty() {
                    st.rx.remove(0);
                }
                continue;
            }
            apply_rtu(st, session, frame);
        }
    }
}

fn apply_rtu(st: &mut State, session: u64, frame: Vec<u8>) {
    let unit = frame[0];
    let pdu = frame[1..frame.len() - 2].to_vec();
    handle_request(st, session, unit, &pdu, |_st, pdu| {
        let mut out = Vec::with_capacity(pdu.len() + 3);
        out.push(unit);
        out.extend_from_slice(pdu);
        let crc = crc16(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    });
}

fn apply_mbap(st: &mut State, session: u64, frame: Vec<u8>) {
    let txn = [frame[0], frame[1]];
    let unit = frame[6];
    let pdu = frame[7..].to_vec();
    handle_request(st, session, unit, &pdu, |_st, pdu| {
        let mut out = Vec::with_capacity(pdu.len() + 7);
        out.extend_from_slice(&txn);
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&((pdu.len() + 1) as u16).to_be_bytes());
        out.push(unit);
        out.extend_from_slice(pdu);
        out
    });
}

fn handle_request(
    st: &mut State,
    session: u64,
    unit: u8,
    pdu: &[u8],
    wrap: impl Fn(&mut State, &[u8]) -> Vec<u8>,
) {
    if pdu.is_empty() {
        return;
    }
    if unit != 0 && unit != st.unit {
        return;
    }
    st.requests += 1;
    let Some(reply) = handle_pdu(st, pdu) else {
        return;
    };
    if unit == 0 || !st.respond {
        return;
    }
    let frame = wrap(st, &reply);
    if st.delay == 0 {
        host::send(session, &frame);
    } else {
        let due = host::now_ms() + st.delay as u64;
        st.pending.push_back((due, frame));
    }
}

fn exception(fc: u8, code: u8) -> Vec<u8> {
    vec![fc | 0x80, code]
}

fn handle_pdu(st: &mut State, pdu: &[u8]) -> Option<Vec<u8>> {
    let fc = pdu[0];
    let out = match fc {
        0x01 | 0x02 => {
            if pdu.len() < 5 {
                return Some(exception(fc, 0x03));
            }
            let start = u16::from_be_bytes([pdu[1], pdu[2]]);
            let qty = u16::from_be_bytes([pdu[3], pdu[4]]);
            if qty == 0 || qty > 2000 {
                return Some(exception(fc, 0x03));
            }
            if start as u32 + qty as u32 > 65536 {
                return Some(exception(fc, 0x02));
            }
            let area = if fc == 0x01 {
                Area::Coil
            } else {
                Area::Discrete
            };
            let bits = st.read_bits(area, start, qty);
            let mut out = vec![fc, bits.len().div_ceil(8) as u8];
            let mut byte = 0u8;
            for (i, bit) in bits.iter().enumerate() {
                if *bit {
                    byte |= 1 << (i % 8);
                }
                if i % 8 == 7 {
                    out.push(byte);
                    byte = 0;
                }
            }
            if !bits.len().is_multiple_of(8) {
                out.push(byte);
            }
            out
        }
        0x03 | 0x04 => {
            if pdu.len() < 5 {
                return Some(exception(fc, 0x03));
            }
            let start = u16::from_be_bytes([pdu[1], pdu[2]]);
            let qty = u16::from_be_bytes([pdu[3], pdu[4]]);
            if qty == 0 || qty > 125 {
                return Some(exception(fc, 0x03));
            }
            if start as u32 + qty as u32 > 65536 {
                return Some(exception(fc, 0x02));
            }
            let area = if fc == 0x03 {
                Area::Holding
            } else {
                Area::Input
            };
            let words = st.read_registers(area, start, qty);
            let mut out = vec![fc, (words.len() * 2) as u8];
            for w in words {
                out.extend_from_slice(&w.to_be_bytes());
            }
            out
        }
        0x05 => {
            if pdu.len() < 5 {
                return Some(exception(fc, 0x03));
            }
            let addr = u16::from_be_bytes([pdu[1], pdu[2]]);
            let on = match u16::from_be_bytes([pdu[3], pdu[4]]) {
                0xFF00 => true,
                0x0000 => false,
                _ => return Some(exception(fc, 0x03)),
            };
            let written = st.write_bits(Area::Coil, addr, &[on]);
            st.writes += 1;
            st.written.extend(written);
            pdu[..5].to_vec()
        }
        0x06 => {
            if pdu.len() < 5 {
                return Some(exception(fc, 0x03));
            }
            let addr = u16::from_be_bytes([pdu[1], pdu[2]]);
            let value = u16::from_be_bytes([pdu[3], pdu[4]]);
            let written = st.write_registers(Area::Holding, addr, &[value]);
            st.writes += 1;
            st.written.extend(written);
            pdu[..5].to_vec()
        }
        0x0F => {
            if pdu.len() < 6 {
                return Some(exception(fc, 0x03));
            }
            let start = u16::from_be_bytes([pdu[1], pdu[2]]);
            let qty = u16::from_be_bytes([pdu[3], pdu[4]]) as usize;
            let count = pdu[5] as usize;
            if qty == 0 || qty > 1968 || count != qty.div_ceil(8) || pdu.len() != 6 + count {
                return Some(exception(fc, 0x03));
            }
            let bits: Vec<bool> = (0..qty)
                .map(|i| (pdu[6 + i / 8] >> (i % 8)) & 1 == 1)
                .collect();
            let written = st.write_bits(Area::Coil, start, &bits);
            st.writes += 1;
            st.written.extend(written);
            pdu[..5].to_vec()
        }
        0x10 => {
            if pdu.len() < 6 {
                return Some(exception(fc, 0x03));
            }
            let start = u16::from_be_bytes([pdu[1], pdu[2]]);
            let qty = u16::from_be_bytes([pdu[3], pdu[4]]) as usize;
            let count = pdu[5] as usize;
            if qty == 0 || qty > 123 || count != qty * 2 || pdu.len() != 6 + count {
                return Some(exception(fc, 0x03));
            }
            let words: Vec<u16> = (0..qty)
                .map(|i| u16::from_be_bytes([pdu[6 + i * 2], pdu[7 + i * 2]]))
                .collect();
            let written = st.write_registers(Area::Holding, start, &words);
            st.writes += 1;
            st.written.extend(written);
            pdu[..5].to_vec()
        }
        _ => exception(fc, 0x01),
    };
    if out[0] & 0x80 != 0 {
        st.exceptions += 1;
    }
    Some(out)
}

// ==================== 规则引擎 ====================

impl State {
    /// 返回是否有规则真正执行了动作（用于决定要不要重绘）。
    fn run_rules(&mut self, now_ms: u64, dt: u32) -> bool {
        let mut fired = false;
        let changed = self.changed_points();
        let written = self.written.clone();
        let count = self.rules.len();
        for i in 0..count {
            let rule = self.rules[i].clone();
            if !rule.enabled || (rule.once && rule.fired) {
                continue;
            }
            // 触发判定
            let hit = match &rule.trigger {
                Trigger::Always => true,
                Trigger::OnWrite(name) => written.iter().any(|w| w == name),
                Trigger::OnChange(name) => changed.iter().any(|w| w == name),
                Trigger::Every(ms) => {
                    let acc = self.rules[i].acc_ms + dt;
                    self.rules[i].acc_ms = if acc >= *ms { acc - *ms } else { acc };
                    acc >= *ms
                }
            };
            if !hit {
                continue;
            }
            // 冷却
            if rule.cooldown_ms > 0
                && now_ms.saturating_sub(rule.last_fire) < rule.cooldown_ms as u64
            {
                continue;
            }
            // 条件
            if !rule.cond.trim().is_empty() {
                match self.eval_expr(&rule.cond) {
                    Ok(v) if v != 0.0 => {}
                    Ok(_) => continue,
                    Err(e) => {
                        self.message_err = true;
                        self.message = format!("规则「{}」条件出错：{e}", rule.name);
                        continue;
                    }
                }
            }
            // 动作
            if let Err(e) = self.run_actions(&rule.actions) {
                self.message_err = true;
                self.message = format!("规则「{}」动作出错：{e}", rule.name);
            }
            self.rules[i].last_fire = now_ms;
            self.rules[i].fired = true;
            fired = true;
        }
        fired
    }

    fn eval_expr(&self, text: &str) -> Result<f64, String> {
        let expr = Expr::parse(text)?;
        expr.eval(&|name| self.value_of(name))
    }

    fn run_actions(&mut self, text: &str) -> Result<(), String> {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (verb, rest) = match line.split_once(char::is_whitespace) {
                Some((v, r)) => (v, r.trim()),
                None => (line, ""),
            };
            match verb {
                "set" => {
                    let (name, expr) = rest
                        .split_once('=')
                        .ok_or_else(|| format!("set 语法：set 点名 = 表达式（收到 {line}）"))?;
                    let name = name.trim();
                    let value = self.eval_expr(expr.trim())?;
                    self.set_value(name, value)?;
                }
                "toggle" => {
                    let name = rest.trim();
                    let value = self
                        .value_of(name)
                        .ok_or_else(|| format!("没有这个点：{name}"))?;
                    self.set_value(name, if value != 0.0 { 0.0 } else { 1.0 })?;
                }
                "gen" => {
                    let (name, spec) = rest.split_once('=').ok_or_else(|| {
                        format!("gen 语法：gen 点名 = 积分 20 0 1000（收到 {line}）")
                    })?;
                    let name = name.trim();
                    let mut parts = spec.trim().splitn(2, char::is_whitespace);
                    let kind = parts.next().unwrap_or("static").trim();
                    let params = parts.next().unwrap_or("").trim();
                    let src = self.point(name).map(|p| p.id).unwrap_or(0);
                    let generator = Gen::parse(kind, params, src)?;
                    let p = self
                        .point_mut(name)
                        .ok_or_else(|| format!("没有这个点：{name}"))?;
                    p.generator = generator;
                }
                "log" => {
                    let text = rest.trim().trim_matches('"');
                    host::info(text);
                }
                other => return Err(format!("不认识的动作：{other}")),
            }
        }
        Ok(())
    }

    fn set_value(&mut self, name: &str, value: f64) -> Result<(), String> {
        let p = self
            .point_mut(name)
            .ok_or_else(|| format!("没有这个点：{name}"))?;
        p.value = value;
        Ok(())
    }
}

// ==================== 水箱示例 ====================

/// 表台常见场景：开泵→液位上涨→到上限自动停泵（+ 低液位保护、状态回显）。
fn demo_state() -> (Vec<Point>, Vec<Rule>) {
    let mut level = Point::new(3, "液位", Area::Holding, 0, DType::U16);
    level.scale = 0.1;
    level.value = 600.0;
    let mut limit = Point::new(4, "液位上限", Area::Holding, 1, DType::U16);
    limit.scale = 0.1;
    limit.value = 950.0;
    let mut low = Point::new(5, "液位下限", Area::Holding, 2, DType::U16);
    low.scale = 0.1;
    low.value = 50.0;
    let points = vec![
        Point::new(1, "水泵运行", Area::Coil, 0, DType::Bool),
        Point::new(2, "排水阀", Area::Coil, 1, DType::Bool),
        level,
        limit,
        low,
        Point::new(6, "泵状态", Area::Input, 0, DType::Bool),
    ];
    let rule = |id: u32, name: &str, trigger: Trigger, cond: &str, actions: &str| Rule {
        id,
        name: name.into(),
        enabled: true,
        trigger,
        cond: cond.into(),
        actions: actions.into(),
        cooldown_ms: 0,
        once: false,
        acc_ms: 0,
        last_fire: 0,
        fired: false,
    };
    let rules = vec![
        rule(
            10,
            "开泵进水",
            Trigger::OnWrite("水泵运行".into()),
            "水泵运行 == 1",
            "gen 液位 = integrate 20 0 1000",
        ),
        rule(
            11,
            "到上限自动停泵",
            Trigger::OnChange("液位".into()),
            "液位 >= 液位上限",
            "set 水泵运行 = 0\ngen 液位 = static\nlog \"液位到上限，自动停泵\"",
        ),
        rule(
            12,
            "低液位保护",
            Trigger::OnChange("液位".into()),
            "液位 <= 液位下限",
            "set 水泵运行 = 0\ngen 液位 = static",
        ),
        rule(
            13,
            "状态回显",
            Trigger::Every(1000),
            "",
            "set 泵状态 = 水泵运行",
        ),
        rule(
            14,
            "停泵停水",
            Trigger::OnWrite("水泵运行".into()),
            "水泵运行 == 0",
            "gen 液位 = static",
        ),
    ];
    (points, rules)
}

// ==================== 界面 ====================

#[unsafe(no_mangle)]
pub extern "C" fn snp_protocol_ui(_idx: u32, session: u64) -> u64 {
    let map = state().lock().unwrap();
    let Some(st) = map.get(&session) else {
        return pack_json(ui::label("会话未绑定"));
    };
    pack_json(build_ui(st))
}

fn build_ui(st: &State) -> Value {
    let mut col: Vec<Value> = Vec::new();

    col.push(ui::hstack(vec![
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
        ui::label("延时"),
        ui::number("delay", st.delay as i64, 0, 10_000),
        ui::dim("ms"),
        ui::checkbox("running", "模拟运行", st.running),
        ui::button("pt_add", "＋ 新增点"),
        ui::button("rule_add", "＋ 新增规则"),
        ui::button("preset", "载入示例"),
        ui::button("clear", "清空"),
    ]));
    col.push(ui::status(
        format!(
            "点 {} · 规则 {} · 请求 {} · 写 {} · 异常 {} · CRC 错 {}",
            st.points.len(),
            st.rules.len(),
            st.requests,
            st.writes,
            st.exceptions,
            st.crc_errors
        ),
        if st.crc_errors > 0 { "warn" } else { "ok" },
    ));
    if !st.message.is_empty() {
        col.push(ui::status(
            st.message.clone(),
            if st.message_err { "err" } else { "ok" },
        ));
    }

    // 编辑弹框（同一时间只有一个）：浮在面板之上，不占布局
    match &st.edit {
        Edit::Point(d) => col.push(ui::modal(
            "edit_modal",
            if d.id == 0 {
                "新增点位"
            } else {
                "编辑点位"
            },
            520.0,
            "pe_cancel",
            point_editor(d),
        )),
        Edit::Gen(d) => {
            let name = st
                .points
                .iter()
                .find(|p| p.id == d.point)
                .map(|p| p.name.clone())
                .unwrap_or_default();
            col.push(ui::modal(
                "edit_modal",
                format!("值生成器 · {name}"),
                520.0,
                "ge_cancel",
                gen_editor(st, d),
            ))
        }
        Edit::Rule(d) => col.push(ui::modal(
            "edit_modal",
            if d.id == 0 {
                "新增规则"
            } else {
                "编辑规则"
            },
            640.0,
            "re_cancel",
            rule_editor(st, d),
        )),
        Edit::None => {}
    }

    // 点表：卡片横向排列、自动换行
    if st.points.is_empty() {
        col.push(ui::dim(
            "还没有点位。点「＋ 新增点」添加，例如：液位 / 保持寄存器 / 0 / UInt16",
        ));
    } else {
        let cards: Vec<Value> = st.points.iter().map(point_card).collect();
        col.push(json!({ "type": "flow", "id": "pt_flow", "width": 226.0, "children": cards }));
    }

    // 规则
    col.push(ui::separator());
    col.push(ui::label("事件规则"));
    if st.rules.is_empty() {
        col.push(ui::dim(
            "没有规则。示例：当「水泵运行」被写入 → 条件「水泵运行 == 1」→ 动作「gen 液位 = integrate 20 0 1000」",
        ));
    } else {
        let cards: Vec<Value> = st.rules.iter().map(rule_card).collect();
        col.push(json!({ "type": "flow", "id": "rule_flow", "width": 286.0, "children": cards }));
    }

    ui::vstack(col)
}

fn point_card(p: &Point) -> Value {
    let mut head = vec![ui::label(if p.name.is_empty() {
        "未命名".to_owned()
    } else {
        p.name.clone()
    })];
    if !p.writable {
        head.push(ui::dim("只读"));
    }
    let order = if p.dtype.regs() > 1 {
        format!(" · {}", p.order.code())
    } else {
        String::new()
    };
    let mut body = vec![
        ui::hstack(head),
        ui::dim(format!(
            "{} {:04} · {}{}",
            p.area.zh(),
            p.addr,
            p.dtype.zh(),
            order
        )),
        ui::label(format!("值 {}", p.display())),
        ui::dim(format!("{} {}", p.generator.zh(), p.generator.summary())),
    ];
    let mut buttons = vec![
        ui::button(&format!("pt_edit_{}", p.id), "编辑"),
        ui::button(&format!("pt_gen_{}", p.id), "生成器"),
        ui::button(&format!("pt_del_{}", p.id), "删除"),
    ];
    if p.is_bit() && p.writable {
        buttons.insert(
            0,
            ui::button(
                &format!("pt_tgl_{}", p.id),
                if p.bit() { "ON" } else { "OFF" },
            ),
        );
    }
    body.push(ui::hstack(buttons));
    json!({ "type": "card", "width": 226.0, "children": body })
}

fn rule_card(r: &Rule) -> Value {
    let body = vec![
        ui::hstack(vec![
            ui::label(if r.name.is_empty() {
                "未命名规则".to_owned()
            } else {
                r.name.clone()
            }),
            ui::dim(if r.enabled { "启用" } else { "停用" }),
        ]),
        ui::dim(format!("触发：{}", r.trigger_text())),
        ui::dim(if r.cond.trim().is_empty() {
            "条件：无".to_owned()
        } else {
            format!("条件：{}", r.cond)
        }),
        ui::hstack(vec![
            ui::button(&format!("rule_edit_{}", r.id), "编辑"),
            ui::checkbox(&format!("rule_en_{}", r.id), "启用", r.enabled),
            ui::button(&format!("rule_del_{}", r.id), "删除"),
        ]),
    ];
    json!({ "type": "card", "width": 286.0, "children": body })
}

fn point_editor(d: &PointDraft) -> Value {
    let bits = d.area.is_bits();
    let area_options: Vec<String> = [Area::Holding, Area::Input, Area::Coil, Area::Discrete]
        .iter()
        .map(|a| a.zh().to_owned())
        .collect();
    let type_options: Vec<String> = [
        DType::Bool,
        DType::I16,
        DType::U16,
        DType::I32,
        DType::U32,
        DType::F32,
        DType::F64,
    ]
    .iter()
    .map(|t| t.zh().to_owned())
    .collect();
    let order_options: Vec<String> = WordOrder::options(d.dtype)
        .iter()
        .map(|o| o.code().to_owned())
        .collect();

    let mut row2 = vec![
        ui::label("地址"),
        ui::text_edit("pe_addr", d.addr.clone()),
        ui::label("类型"),
    ];
    if bits {
        row2.push(ui::dim("Bool 位（线圈/离散输入按位编址）"));
    } else {
        row2.push(ui::combo("pe_type", d.dtype.zh(), type_options));
        if d.dtype.regs() > 1 {
            row2.push(ui::label("字节序"));
            row2.push(ui::combo("pe_order", d.order.code(), order_options));
        }
    }

    let mut row3 = vec![
        ui::label("当前值"),
        ui::text_edit("pe_value", d.value.clone()),
        ui::checkbox("pe_writable", "可写", d.writable),
    ];
    if !bits {
        row3.push(ui::label("系数"));
        row3.push(ui::text_edit("pe_scale", d.scale.clone()));
        row3.push(ui::label("偏移"));
        row3.push(ui::text_edit("pe_offset", d.offset.clone()));
    }

    json!({ "type": "vstack", "children": [
        ui::hstack(vec![
            ui::label("名称"), ui::text_edit("pe_name", d.name.clone()),
            ui::label("区"), ui::combo("pe_area", d.area.zh(), area_options),
        ]),
        ui::hstack(row2),
        ui::hstack(row3),
        if bits {
            ui::dim("位区按位编址：地址就是位序号，值 0/1")
        } else {
            ui::dim("系数/偏移只影响界面显示的工程值，不影响报文")
        },
        ui::separator(),
        ui::hstack(vec![
            ui::primary_button("pe_save", "保存"),
            ui::button("pe_cancel", "取消"),
        ]),
    ] })
}

fn gen_editor(st: &State, d: &GenDraft) -> Value {
    let kinds = vec![
        "固定".to_owned(),
        "积分".to_owned(),
        "斜坡".to_owned(),
        "正弦".to_owned(),
        "随机".to_owned(),
        "计数".to_owned(),
        "跟随".to_owned(),
    ];
    let kind_label = kind_zh(&d.kind);
    let mut row = vec![ui::label("类型"), ui::combo("ge_kind", kind_label, kinds)];
    // 固定值没有参数，填了也没用，干脆不显示输入框
    if d.kind != "static" {
        row.push(ui::label("参数"));
        row.push(ui::text_edit("ge_params", d.params.clone()));
    }
    let mut rows = vec![ui::hstack(row), ui::dim(Gen::params_hint(&d.kind))];
    if d.kind == "follow" {
        let names: Vec<String> = st.points.iter().map(|p| p.name.clone()).collect();
        rows.push(ui::hstack(vec![
            ui::label("跟随点"),
            ui::combo("ge_src", d.src.clone(), names),
        ]));
    }
    rows.push(ui::separator());
    rows.push(ui::hstack(vec![
        ui::primary_button("ge_save", "保存"),
        ui::button("ge_cancel", "取消"),
    ]));
    ui::vstack(rows)
}

fn kind_zh(kind: &str) -> &'static str {
    match kind {
        "integrate" => "积分",
        "ramp" => "斜坡",
        "sine" => "正弦",
        "random" => "随机",
        "counter" => "计数",
        "follow" => "跟随",
        _ => "固定",
    }
}

fn kind_code(label: &str) -> &'static str {
    match label {
        "积分" => "integrate",
        "斜坡" => "ramp",
        "正弦" => "sine",
        "随机" => "random",
        "计数" => "counter",
        "跟随" => "follow",
        _ => "static",
    }
}

fn rule_editor(st: &State, d: &RuleDraft) -> Value {
    let names: Vec<String> = st.points.iter().map(|p| p.name.clone()).collect();
    let when_label = match d.when.as_str() {
        "write" => "点被写入",
        "change" => "点变化",
        "every" => "定时",
        _ => "每步",
    };
    let mut rows = vec![ui::hstack(vec![
        ui::label("名称"),
        ui::text_edit("re_name", d.name.clone()),
        ui::label("触发"),
        ui::combo(
            "re_when",
            when_label,
            vec![
                "每步".to_owned(),
                "点被写入".to_owned(),
                "点变化".to_owned(),
                "定时".to_owned(),
            ],
        ),
    ])];
    match d.when.as_str() {
        "write" | "change" => rows.push(ui::hstack(vec![
            ui::label("点"),
            ui::combo("re_point", d.point.clone(), names),
        ])),
        "every" => rows.push(ui::hstack(vec![
            ui::label("间隔"),
            ui::text_edit("re_every", d.every.clone()),
            ui::dim("ms"),
        ])),
        _ => {}
    }
    rows.push(ui::hstack(vec![
        ui::label("条件"),
        ui::text_edit("re_cond", d.cond.clone()),
        ui::dim("例：液位 >= 液位上限（留空=总是执行）"),
    ]));
    rows.push(json!({
        "type": "text_area", "id": "re_actions", "rows": 4,
        "value": d.actions,
        "hint": "set 水泵运行 = 0 / toggle 排水阀 / gen 液位 = integrate 20 0 1000 / log \"已停泵\"",
    }));
    rows.push(ui::hstack(vec![
        ui::label("冷却"),
        ui::text_edit("re_cool", d.cooldown.clone()),
        ui::dim("ms"),
        ui::checkbox("re_once", "只触发一次", d.once),
    ]));
    rows.push(ui::separator());
    rows.push(ui::hstack(vec![
        ui::primary_button("re_save", "保存"),
        ui::button("re_cancel", "取消"),
    ]));
    ui::vstack(rows)
}

// ==================== 事件 ====================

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
    if handle_event(st, &ev) {
        let cfg = serde_json::to_string(&st.to_json()).unwrap_or_default();
        host::save_config(session, &cfg);
        host::repaint();
    }
}

/// 处理一个界面事件，返回值表示是否需要把配置写回宿主。
fn handle_event(st: &mut State, ev: &abi::UiEvent) -> bool {
    let value = ev.value.clone().unwrap_or(Value::Null);
    let mut persist = true;
    match ev.id.as_str() {
        "unit" => st.unit = value.as_i64().unwrap_or(1).clamp(1, 247) as u8,
        "mode" => {
            st.mode = match value.as_str().unwrap_or("自动") {
                "RTU" => "rtu".into(),
                "TCP" => "tcp".into(),
                _ => "auto".into(),
            }
        }
        "respond" => st.respond = value.as_bool().unwrap_or(true),
        "running" => st.running = value.as_bool().unwrap_or(true),
        "delay" => st.delay = value.as_i64().unwrap_or(0).clamp(0, 10_000) as u16,
        "preset" => {
            let (points, rules) = demo_state();
            st.next_id = points
                .iter()
                .map(|p| p.id)
                .chain(rules.iter().map(|r| r.id))
                .max()
                .unwrap_or(0)
                + 1;
            st.points = points;
            st.rules = rules;
            st.prev.clear();
            st.written.clear();
            st.edit = Edit::None;
            st.message_err = false;
            st.message = "已载入水箱示例：把「水泵运行」切到 ON，液位会涨到上限并自动停泵".into();
            st.snapshot();
        }
        "clear" => {
            st.points.clear();
            st.rules.clear();
            st.prev.clear();
            st.message.clear();
            st.edit = Edit::None;
        }
        "pt_add" => {
            st.edit = Edit::Point(PointDraft::new());
            st.message.clear();
        }
        "rule_add" => {
            st.edit = Edit::Rule(RuleDraft::new(&st.points));
            st.message.clear();
        }
        // ---- 点位编辑 ----
        "pe_name" => with_point(st, |d| d.name = value.as_str().unwrap_or("").to_owned()),
        "pe_addr" => with_point(st, |d| d.addr = value.as_str().unwrap_or("0").to_owned()),
        "pe_scale" => with_point(st, |d| d.scale = value.as_str().unwrap_or("1").to_owned()),
        "pe_offset" => with_point(st, |d| d.offset = value.as_str().unwrap_or("0").to_owned()),
        "pe_value" => with_point(st, |d| d.value = value.as_str().unwrap_or("0").to_owned()),
        "pe_writable" => with_point(st, |d| d.writable = value.as_bool().unwrap_or(true)),
        "pe_area" => {
            let area = match value.as_str().unwrap_or("") {
                "输入寄存器" => Area::Input,
                "线圈" => Area::Coil,
                "离散输入" => Area::Discrete,
                _ => Area::Holding,
            };
            with_point(st, |d| {
                d.area = area;
                d.writable = area.writable();
                // 位区只有 Bool 有意义
                if area.is_bits() {
                    d.dtype = DType::Bool;
                    d.order = WordOrder::AB;
                }
            });
        }
        "pe_type" => {
            let dtype = dtype_from_label(value.as_str().unwrap_or(""));
            with_point(st, |d| {
                d.dtype = dtype;
                if !WordOrder::options(dtype).contains(&d.order) {
                    d.order = WordOrder::options(dtype)[0];
                }
            });
        }
        "pe_order" => {
            let order = WordOrder::from_code(value.as_str().unwrap_or("AB"));
            with_point(st, |d| d.order = order);
        }
        "pe_save" => {
            if let Edit::Point(draft) = st.edit.clone() {
                let before = st.points.iter().find(|p| p.id == draft.id).map(|p| p.value);
                match save_point(st, &draft) {
                    Ok(()) => {
                        // 编辑器里改了值也当成一次写入，让事件规则能反应
                        if let Ok(value) = draft.value.trim().parse::<f64>()
                            && before != Some(value)
                        {
                            st.written.push(draft.name.trim().to_owned());
                        }
                        st.edit = Edit::None;
                        st.message.clear();
                        st.snapshot();
                    }
                    Err(e) => {
                        st.message_err = true;
                        st.message = e;
                    }
                }
            }
        }
        "pe_cancel" => {
            st.edit = Edit::None;
            st.message.clear();
        }
        // ---- 卡片按钮 ----
        id if id.starts_with("pt_edit_") => {
            let pid = parse_tail(id, "pt_edit_");
            if let Some(p) = st.points.iter().find(|p| p.id == pid) {
                st.edit = Edit::Point(PointDraft::from_point(p));
                st.message.clear();
            }
        }
        id if id.starts_with("pt_gen_") => {
            let pid = parse_tail(id, "pt_gen_");
            if let Some(p) = st.points.iter().find(|p| p.id == pid) {
                st.edit = Edit::Gen(GenDraft {
                    point: p.id,
                    kind: p.generator.kind().to_owned(),
                    params: p.generator.params(),
                    src: match &p.generator {
                        Gen::Follow { src, .. } => st
                            .points
                            .iter()
                            .find(|x| x.id == *src)
                            .map(|x| x.name.clone())
                            .unwrap_or_default(),
                        _ => String::new(),
                    },
                });
                st.message.clear();
            }
        }
        id if id.starts_with("pt_del_") => {
            let pid = parse_tail(id, "pt_del_");
            if let Some(pos) = st.points.iter().position(|p| p.id == pid) {
                let name = st.points.remove(pos).name;
                st.rules.retain(|r| {
                    !matches!(&r.trigger, Trigger::OnWrite(n) | Trigger::OnChange(n) if *n == name)
                });
                st.prev.remove(&name);
            }
        }
        id if id.starts_with("pt_tgl_") => {
            let pid = parse_tail(id, "pt_tgl_");
            let mut name = String::new();
            if let Some(p) = st.points.iter_mut().find(|p| p.id == pid) {
                p.value = if p.value != 0.0 { 0.0 } else { 1.0 };
                name = p.name.clone();
            }
            // 界面手动切换等同于主机写入，事件规则要能看到
            if !name.is_empty() {
                st.written.push(name);
            }
        }
        // ---- 生成器编辑 ----
        "ge_kind" => {
            let kind = kind_code(value.as_str().unwrap_or("固定")).to_owned();
            if let Edit::Gen(d) = &mut st.edit {
                d.kind = kind;
            }
        }
        "ge_params" => {
            let text = value.as_str().unwrap_or("").to_owned();
            if let Edit::Gen(d) = &mut st.edit {
                d.params = text;
            }
        }
        "ge_src" => {
            let text = value.as_str().unwrap_or("").to_owned();
            if let Edit::Gen(d) = &mut st.edit {
                d.src = text;
            }
        }
        "ge_save" => {
            if let Edit::Gen(d) = st.edit.clone() {
                let src = st
                    .points
                    .iter()
                    .find(|p| p.name == d.src)
                    .map(|p| p.id)
                    .unwrap_or(0);
                match Gen::parse(&d.kind, &d.params, src) {
                    Ok(generator) => {
                        if let Some(p) = st.points.iter_mut().find(|p| p.id == d.point) {
                            p.generator = generator;
                        }
                        st.edit = Edit::None;
                        st.message.clear();
                    }
                    Err(e) => {
                        st.message_err = true;
                        st.message = e;
                    }
                }
            }
        }
        "ge_cancel" => {
            st.edit = Edit::None;
            st.message.clear();
        }
        // ---- 规则编辑 ----
        "re_name" => with_rule(st, |d| d.name = value.as_str().unwrap_or("").to_owned()),
        "re_cond" => with_rule(st, |d| d.cond = value.as_str().unwrap_or("").to_owned()),
        "re_actions" => with_rule(st, |d| d.actions = value.as_str().unwrap_or("").to_owned()),
        "re_every" => with_rule(st, |d| {
            d.every = value.as_str().unwrap_or("1000").to_owned()
        }),
        "re_cool" => with_rule(st, |d| {
            d.cooldown = value.as_str().unwrap_or("0").to_owned()
        }),
        "re_once" => with_rule(st, |d| d.once = value.as_bool().unwrap_or(false)),
        "re_point" => with_rule(st, |d| d.point = value.as_str().unwrap_or("").to_owned()),
        "re_when" => {
            let when = match value.as_str().unwrap_or("") {
                "点被写入" => "write",
                "点变化" => "change",
                "定时" => "every",
                _ => "always",
            }
            .to_owned();
            with_rule(st, |d| d.when = when);
        }
        "re_save" => {
            if let Edit::Rule(draft) = st.edit.clone() {
                match save_rule(st, &draft) {
                    Ok(()) => {
                        st.edit = Edit::None;
                        st.message.clear();
                    }
                    Err(e) => {
                        st.message_err = true;
                        st.message = e;
                    }
                }
            }
        }
        "re_cancel" => {
            st.edit = Edit::None;
            st.message.clear();
        }
        id if id.starts_with("rule_edit_") => {
            let rid = parse_tail(id, "rule_edit_");
            if let Some(r) = st.rules.iter().find(|r| r.id == rid) {
                st.edit = Edit::Rule(RuleDraft::from_rule(r));
                st.message.clear();
            }
        }
        id if id.starts_with("rule_del_") => {
            let rid = parse_tail(id, "rule_del_");
            st.rules.retain(|r| r.id != rid);
        }
        id if id.starts_with("rule_en_") => {
            let rid = parse_tail(id, "rule_en_");
            if let Some(r) = st.rules.iter_mut().find(|r| r.id == rid) {
                r.enabled = value.as_bool().unwrap_or(true);
                r.fired = false;
            }
        }
        _ => persist = false,
    }
    persist
}

fn parse_tail(id: &str, prefix: &str) -> u32 {
    id.trim_start_matches(prefix).parse::<u32>().unwrap_or(0)
}

fn with_point(st: &mut State, f: impl FnOnce(&mut PointDraft)) {
    if let Edit::Point(d) = &mut st.edit {
        f(d);
    }
}

fn with_rule(st: &mut State, f: impl FnOnce(&mut RuleDraft)) {
    if let Edit::Rule(d) = &mut st.edit {
        f(d);
    }
}

fn dtype_from_label(label: &str) -> DType {
    match label {
        "Bool 位" => DType::Bool,
        "Int16" => DType::I16,
        "Int32 (2 寄存器)" => DType::I32,
        "UInt32 (2 寄存器)" => DType::U32,
        "Float32 (2 寄存器)" => DType::F32,
        "Float64 (4 寄存器)" => DType::F64,
        _ => DType::U16,
    }
}

/// 保存点位：校验名称、地址、区间重叠。
fn save_point(st: &mut State, d: &PointDraft) -> Result<(), String> {
    let name = d.name.trim();
    if name.is_empty() {
        return Err("点位名称不能为空".into());
    }
    if st.points.iter().any(|p| p.name == name && p.id != d.id) {
        return Err(format!("点位名称重复：{name}"));
    }
    let addr = d
        .addr
        .trim()
        .parse::<u32>()
        .map_err(|_| format!("地址不是数字：{}", d.addr))?;
    if addr > 65535 {
        return Err("地址超出 0–65535".into());
    }
    let scale = d
        .scale
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("系数不是数字：{}", d.scale))?;
    let offset = d
        .offset
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("偏移不是数字：{}", d.offset))?;
    let value = d
        .value
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("当前值不是数字：{}", d.value))?;

    // 位区只有 Bool 有意义
    let dtype = if d.area.is_bits() {
        DType::Bool
    } else {
        d.dtype
    };
    let mut point = Point::new(
        if d.id == 0 { st.next_id } else { d.id },
        name.to_owned(),
        d.area,
        addr as u16,
        dtype,
    );
    point.order = if WordOrder::options(d.dtype).contains(&d.order) {
        d.order
    } else {
        WordOrder::options(d.dtype)[0]
    };
    point.scale = scale;
    point.offset = offset;
    point.writable = d.writable && d.area.writable();
    point.value = value;

    // 区间重叠检测（同名除外）
    let (begin, end) = (point.addr as u32, point.end());
    for other in st.points.iter().filter(|p| p.id != point.id) {
        if other.area == point.area && begin <= other.end() && other.addr as u32 <= end {
            return Err(format!(
                "地址与点位「{}」重叠（{:04}–{:04}）",
                other.name,
                other.addr,
                other.end()
            ));
        }
    }

    match st.points.iter_mut().find(|p| p.id == point.id) {
        Some(existing) => {
            let old_name = existing.name.clone();
            point.generator = existing.generator.clone();
            *existing = point;
            if old_name != name {
                rename_in_rules(st, &old_name, name);
            }
        }
        None => {
            st.next_id = st.next_id.max(point.id + 1);
            st.points.push(point);
        }
    }
    Ok(())
}

/// 点名改了以后，把规则里引用旧名的地方一起改掉。
fn rename_in_rules(st: &mut State, old: &str, new: &str) {
    for r in st.rules.iter_mut() {
        match &mut r.trigger {
            Trigger::OnWrite(n) | Trigger::OnChange(n) if n == old => *n = new.to_owned(),
            _ => {}
        }
        r.cond = replace_word(&r.cond, old, new);
        r.actions = replace_word(&r.actions, old, new);
    }
}

/// 按「整词」替换，避免把 `液位上限` 里的 `液位` 也换掉。
fn replace_word(text: &str, old: &str, new: &str) -> String {
    if old.is_empty() {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find(old) {
        out.push_str(&rest[..pos]);
        let before = rest[..pos].chars().next_back();
        let after = rest[pos + old.len()..].chars().next();
        let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_');
        if boundary(before) && boundary(after) {
            out.push_str(new);
        } else {
            out.push_str(old);
        }
        rest = &rest[pos + old.len()..];
    }
    out.push_str(rest);
    out
}

fn save_rule(st: &mut State, d: &RuleDraft) -> Result<(), String> {
    let name = d.name.trim();
    if name.is_empty() {
        return Err("规则名称不能为空".into());
    }
    let trigger = match d.when.as_str() {
        "write" => {
            if d.point.trim().is_empty() {
                return Err("请选择触发点".into());
            }
            Trigger::OnWrite(d.point.clone())
        }
        "change" => {
            if d.point.trim().is_empty() {
                return Err("请选择触发点".into());
            }
            Trigger::OnChange(d.point.clone())
        }
        "every" => {
            let ms = d
                .every
                .trim()
                .parse::<u32>()
                .map_err(|_| format!("间隔不是数字：{}", d.every))?;
            Trigger::Every(ms.clamp(20, 3_600_000))
        }
        _ => Trigger::Always,
    };
    // 条件先编译一次，语法错了当场报
    if !d.cond.trim().is_empty() {
        Expr::parse(&d.cond).map_err(|e| format!("条件写错了：{e}"))?;
    }
    // 动作逐行预检
    for line in d.actions.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (verb, rest) = match line.split_once(char::is_whitespace) {
            Some((v, r)) => (v, r.trim()),
            None => (line, ""),
        };
        match verb {
            "set" => {
                let (point, expr) = rest
                    .split_once('=')
                    .ok_or_else(|| format!("set 语法：set 点名 = 表达式（{line}）"))?;
                if st.point(point.trim()).is_none() {
                    return Err(format!("没有这个点：{}", point.trim()));
                }
                Expr::parse(expr.trim()).map_err(|e| format!("表达式写错了：{e}"))?;
            }
            "toggle" => {
                if st.point(rest.trim()).is_none() {
                    return Err(format!("没有这个点：{}", rest.trim()));
                }
            }
            "gen" => {
                let (point, spec) = rest
                    .split_once('=')
                    .ok_or_else(|| format!("gen 语法：gen 点名 = 积分 20 0 1000（{line}）"))?;
                if st.point(point.trim()).is_none() {
                    return Err(format!("没有这个点：{}", point.trim()));
                }
                let mut parts = spec.trim().splitn(2, char::is_whitespace);
                let kind = parts.next().unwrap_or("static").trim();
                let params = parts.next().unwrap_or("").trim();
                Gen::parse(kind, params, 0).map_err(|e| format!("生成器参数写错了：{e}"))?;
            }
            "log" => {}
            other => return Err(format!("不认识的动作：{other}")),
        }
    }
    let cooldown = d.cooldown.trim().parse::<u32>().unwrap_or(0).min(3_600_000);

    let id = if d.id == 0 { st.next_id } else { d.id };
    let rule = Rule {
        id,
        name: name.to_owned(),
        enabled: true,
        trigger,
        cond: d.cond.clone(),
        actions: d.actions.clone(),
        cooldown_ms: cooldown,
        once: d.once,
        acc_ms: 0,
        last_fire: 0,
        fired: false,
    };
    match st.rules.iter_mut().find(|r| r.id == id) {
        Some(existing) => {
            let enabled = existing.enabled;
            *existing = Rule { enabled, ..rule };
        }
        None => {
            st.next_id = st.next_id.max(id + 1);
            st.rules.push(rule);
        }
    }
    Ok(())
}

// ==================== 测试 ====================

#[cfg(test)]
mod tests {
    use super::*;

    fn with_points() -> State {
        let mut st = State::default();
        let mut level = Point::new(1, "液位", Area::Holding, 0, DType::U16);
        level.value = 0.0;
        let mut pump = Point::new(2, "水泵运行", Area::Coil, 0, DType::Bool);
        pump.value = 0.0;
        let mut limit = Point::new(3, "液位上限", Area::Holding, 1, DType::U16);
        limit.value = 950.0;
        st.points = vec![level, pump, limit];
        st.next_id = 4;
        st.snapshot();
        st
    }

    #[test]
    fn crc_reference() {
        // 01 03 00 00 00 0A 的 CRC（参考值 C5 CD）
        let crc = crc16(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x0A]);
        assert_eq!(crc, 0xCDC5);
    }

    #[test]
    fn float32_byte_orders() {
        let mut p = Point::new(1, "f", Area::Holding, 0, DType::F32);
        p.value = 1.5; // 0x3FC00000
        p.order = WordOrder::ABCD;
        assert_eq!(p.encode(), vec![0x3FC0, 0x0000]);
        p.order = WordOrder::CDAB;
        assert_eq!(p.encode(), vec![0x0000, 0x3FC0]);
        p.order = WordOrder::BADC;
        assert_eq!(p.encode(), vec![0xC03F, 0x0000]);
        p.order = WordOrder::DCBA;
        assert_eq!(p.encode(), vec![0x0000, 0xC03F]);
        // 解回来还是 1.5
        let words = p.encode();
        p.decode(&words);
        assert!((p.value - 1.5).abs() < 1e-6);
    }

    #[test]
    fn int32_roundtrip_negative() {
        let mut p = Point::new(1, "i", Area::Holding, 10, DType::I32);
        p.value = -12345.0;
        p.order = WordOrder::CDAB;
        let words = p.encode();
        p.decode(&words);
        assert_eq!(p.value, -12345.0);
    }

    #[test]
    fn read_unmapped_is_zero() {
        let st = with_points();
        // 读保持寄存器 0..4：0=液位、1=上限、2/3 未定义
        let words = st.read_registers(Area::Holding, 0, 4);
        assert_eq!(words, vec![0, 950, 0, 0]);
    }

    #[test]
    fn write_single_register_updates_point() {
        let mut st = with_points();
        let pdu = [0x06, 0x00, 0x00, 0x01, 0x2C]; // 写 300 到地址 0
        let out = handle_pdu(&mut st, &pdu).unwrap();
        assert_eq!(out, pdu.to_vec());
        assert_eq!(st.point("液位").unwrap().value, 300.0);
        assert_eq!(st.written, vec!["液位".to_owned()]);
    }

    #[test]
    fn write_float_via_two_registers() {
        let mut st = State::default();
        let mut p = Point::new(1, "温度", Area::Holding, 0, DType::F32);
        p.order = WordOrder::CDAB;
        st.points.push(p);
        // CDAB：低字在前 → 0x0000 0x3FC0 表示 1.5
        let pdu = [0x10, 0x00, 0x00, 0x00, 0x02, 0x04, 0x00, 0x00, 0x3F, 0xC0];
        let out = handle_pdu(&mut st, &pdu).unwrap();
        assert_eq!(out, pdu[..5].to_vec());
        assert!((st.point("温度").unwrap().value - 1.5).abs() < 1e-6);
    }

    #[test]
    fn bad_quantity_is_exception_3() {
        let mut st = with_points();
        let pdu = [0x03, 0x00, 0x00, 0x00, 0x00];
        assert_eq!(handle_pdu(&mut st, &pdu).unwrap(), vec![0x83, 0x03]);
    }

    #[test]
    fn expression_eval() {
        let st = with_points();
        assert_eq!(st.eval_expr("液位上限 - 液位").unwrap(), 950.0);
        assert_eq!(st.eval_expr("液位 >= 0 and 水泵运行 == 0").unwrap(), 1.0);
        assert_eq!(st.eval_expr("not 水泵运行").unwrap(), 1.0);
        assert!(st.eval_expr("液位 >").is_err());
        assert!(st.eval_expr("不存在 > 1").is_err());
    }

    /// 内置的「载入示例」本身要能跑通：开泵 → 涨到上限 → 自动停泵。
    #[test]
    fn preset_water_tank_runs() {
        let (points, rules) = demo_state();
        let mut st = State {
            points,
            rules,
            next_id: 20,
            ..Default::default()
        };
        st.snapshot();
        assert_eq!(st.point("液位").unwrap().value, 600.0);

        // 主机写线圈 0 = ON
        handle_pdu(&mut st, &[0x05, 0x00, 0x00, 0xFF, 0x00]).unwrap();
        st.run_rules(1000, 100);
        st.written.clear();
        assert!(matches!(
            st.point("液位").unwrap().generator,
            Gen::Integrate { .. }
        ));

        let mut ticks = 0;
        while st.point("水泵运行").unwrap().value != 0.0 && ticks < 400 {
            st.tick_step(100);
            ticks += 1;
        }
        assert_eq!(st.point("水泵运行").unwrap().value, 0.0, "应自动停泵");
        assert_eq!(st.point("液位").unwrap().value, 950.0, "液位应停在上限");
        assert!(ticks < 200, "从 60% 到 95% 不该超过 200 拍（实际 {ticks}）");
    }

    #[test]
    fn water_tank_scenario() {
        let mut st = with_points();
        // 规则：泵被写入且为 ON → 液位以 20/s 上升
        st.rules.push(Rule {
            id: 10,
            name: "开泵进水".into(),
            enabled: true,
            trigger: Trigger::OnWrite("水泵运行".into()),
            cond: "水泵运行 == 1".into(),
            actions: "gen 液位 = integrate 20 0 1000".into(),
            cooldown_ms: 0,
            once: false,
            acc_ms: 0,
            last_fire: 0,
            fired: false,
        });
        // 规则：液位到上限 → 停泵
        st.rules.push(Rule {
            id: 11,
            name: "到上限停泵".into(),
            enabled: true,
            trigger: Trigger::OnChange("液位".into()),
            cond: "液位 >= 液位上限".into(),
            actions: "set 水泵运行 = 0\ngen 液位 = static".into(),
            cooldown_ms: 0,
            once: false,
            acc_ms: 0,
            last_fire: 0,
            fired: false,
        });

        // 主机开泵（写线圈 0 = ON）
        let pdu = [0x05, 0x00, 0x00, 0xFF, 0x00];
        handle_pdu(&mut st, &pdu).unwrap();
        assert_eq!(st.point("水泵运行").unwrap().value, 1.0);

        // 第 1 拍：规则命中，液位开始上涨
        st.run_rules(1000, 100);
        st.snapshot();
        st.written.clear();
        assert!(matches!(
            st.point("液位").unwrap().generator,
            Gen::Integrate { .. }
        ));
        st.tick_step(100);
        assert!((st.point("液位").unwrap().value - 2.0).abs() < 1e-6);

        // 一直跑，直到液位到上限后自动停泵
        for i in 0..1000 {
            st.tick_step(100);
            if st.point("水泵运行").unwrap().value == 0.0 {
                break;
            }
            assert!(i < 999, "液位应该到上限");
        }
        let level = st.point("液位").unwrap().value;
        assert!(level >= 950.0, "液位应到上限，实际 {level}");
        assert_eq!(st.point("水泵运行").unwrap().value, 0.0);
        assert!(matches!(st.point("液位").unwrap().generator, Gen::Static));
    }

    impl State {
        /// 测试用：推进一个模拟步。
        fn tick_step(&mut self, now: u64) {
            let dt = self.tick_ms;
            let follow_src: Vec<Option<f64>> = self
                .points
                .iter()
                .map(|p| match &p.generator {
                    Gen::Follow { src, .. } => {
                        self.points.iter().find(|x| x.id == *src).map(|x| x.value)
                    }
                    _ => None,
                })
                .collect();
            for (i, p) in self.points.iter_mut().enumerate() {
                p.generator.step(&mut p.value, dt, follow_src[i]);
            }
            self.run_rules(now, dt);
            self.snapshot();
            self.written.clear();
        }
    }

    #[test]
    fn rule_cooldown_and_once() {
        let mut st = with_points();
        st.rules.push(Rule {
            id: 20,
            name: "只跑一次".into(),
            enabled: true,
            trigger: Trigger::Always,
            cond: String::new(),
            actions: "set 液位 = 液位 + 1".into(),
            cooldown_ms: 0,
            once: true,
            acc_ms: 0,
            last_fire: 0,
            fired: false,
        });
        st.run_rules(0, 100);
        st.run_rules(100, 100);
        assert_eq!(st.point("液位").unwrap().value, 1.0);
    }

    #[test]
    fn rename_updates_rules() {
        let mut st = with_points();
        st.rules.push(Rule {
            id: 30,
            name: "r".into(),
            enabled: true,
            trigger: Trigger::OnChange("液位".into()),
            cond: "液位 >= 液位上限".into(),
            actions: "set 液位 = 0".into(),
            cooldown_ms: 0,
            once: false,
            acc_ms: 0,
            last_fire: 0,
            fired: false,
        });
        rename_in_rules(&mut st, "液位", "水箱液位");
        let r = &st.rules[0];
        assert_eq!(r.trigger, Trigger::OnChange("水箱液位".into()));
        assert_eq!(r.cond, "水箱液位 >= 液位上限");
        assert_eq!(r.actions, "set 水箱液位 = 0");
    }

    #[test]
    fn point_editor_is_a_modal() {
        let mut st = with_points();
        // 点卡片上的「编辑」→ 内容渲染成弹框，不再是顶部内联表单
        assert!(handle_event(&mut st, &abi::UiEvent::click("pt_edit_1")));
        let tree = build_ui(&st).to_string();
        assert!(tree.contains("\"modal\""), "编辑点位应渲染成弹框");
        assert!(tree.contains("编辑点位"), "弹框标题应带动作");
        assert!(tree.contains("pe_name"), "弹框里要有名称输入");
        // 关闭（标题栏 ×、点遮罩、取消按钮都是这个 id）→ 弹框消失
        assert!(handle_event(&mut st, &abi::UiEvent::click("pe_cancel")));
        assert!(!build_ui(&st).to_string().contains("\"modal\""));
    }

    #[test]
    fn generator_params_hidden_for_static() {
        let mut st = with_points();
        // 液位 的生成器默认是「固定」，没有参数可填
        handle_event(&mut st, &abi::UiEvent::click("pt_gen_1"));
        let tree = build_ui(&st).to_string();
        assert!(!tree.contains("ge_params"), "固定值不该有参数输入框");
        assert!(tree.contains("改值请回点位"), "{tree}");

        handle_event(
            &mut st,
            &abi::UiEvent {
                id: "ge_kind".into(),
                kind: "combo".into(),
                value: Some(Value::from("积分")),
            },
        );
        let tree = build_ui(&st).to_string();
        assert!(tree.contains("ge_params"), "积分需要填参数");
        assert!(tree.contains("速率/秒"), "应给出参数示例");
    }

    #[test]
    fn other_editors_are_modals_too() {
        let mut st = with_points();
        handle_event(&mut st, &abi::UiEvent::click("pt_gen_1"));
        let tree = build_ui(&st).to_string();
        assert!(tree.contains("\"modal\""));
        assert!(tree.contains("值生成器"), "{tree}");
        assert!(tree.contains("ge_kind"));

        handle_event(&mut st, &abi::UiEvent::click("ge_cancel"));
        assert!(!build_ui(&st).to_string().contains("\"modal\""));

        handle_event(&mut st, &abi::UiEvent::click("rule_add"));
        let tree = build_ui(&st).to_string();
        assert!(tree.contains("\"modal\""));
        assert!(tree.contains("新增规则"));
        assert!(tree.contains("re_actions"));
        handle_event(&mut st, &abi::UiEvent::click("re_cancel"));
        assert!(!build_ui(&st).to_string().contains("\"modal\""));
    }
}
