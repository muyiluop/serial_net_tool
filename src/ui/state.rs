//! 单会话运行时状态：通道、日志、收发面板与工具状态。

use std::time::{Duration, Instant};

use crate::autoreply::AutoReplyEngine;
use crate::channel::{Channel, ChannelEvent};
use crate::config::Config;
use crate::i18n::{Lang, tr};
use crate::logs::{Direction, LogRecord, LogStore};
use crate::model::{ChannelKind, ChannelStatus, Session, Subscription};
use crate::util;

use super::params::{Params, effective_cfg};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DataMode {
    Ascii,
    Hex,
}

impl DataMode {
    pub fn code(self) -> &'static str {
        match self {
            DataMode::Ascii => "ascii",
            DataMode::Hex => "hex",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DataMode::Ascii => "ASCII",
            DataMode::Hex => "HEX",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DirFilter {
    Both,
    Tx,
    Rx,
}

impl DirFilter {
    pub fn label_key(self) -> &'static str {
        match self {
            DirFilter::Both => "log_filter_all",
            DirFilter::Tx => "export_dir_tx",
            DirFilter::Rx => "export_dir_rx",
        }
    }

    pub fn passes(self, dir: Direction) -> bool {
        match self {
            DirFilter::Both => true,
            DirFilter::Tx => dir == Direction::Tx,
            DirFilter::Rx => dir == Direction::Rx,
        }
    }
}

/// MQTT 运行期面板状态。
#[derive(Clone, Debug, Default)]
pub struct MqttUi {
    pub publish_topic: String,
    pub publish_qos: u8,
    pub publish_retain: bool,
    pub sub_topic: String,
    pub sub_qos: u8,
    pub lwt_enable: bool,
    pub lwt_topic: String,
    pub lwt_payload: String,
    pub lwt_qos: u8,
    pub lwt_retain: bool,
    pub subscriptions: Vec<Subscription>,
}

impl MqttUi {
    pub fn from_cfg(cfg: &serde_json::Map<String, serde_json::Value>) -> Self {
        let s = |k: &str, d: &str| cfg.get(k).and_then(|v| v.as_str()).unwrap_or(d).to_owned();
        let b = |k: &str, d: bool| cfg.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
        let u = |k: &str, d: u64| cfg.get(k).and_then(|v| v.as_u64()).unwrap_or(d);
        Self {
            publish_topic: s("publish_topic", ""),
            publish_qos: u("publish_qos", 0) as u8,
            publish_retain: b("publish_retain", false),
            sub_topic: String::new(),
            sub_qos: 0,
            lwt_enable: b("lwt_enable", false),
            lwt_topic: s("lwt_topic", ""),
            lwt_payload: s("lwt_payload", ""),
            lwt_qos: u("lwt_qos", 0) as u8,
            lwt_retain: b("lwt_retain", false),
            subscriptions: cfg
                .get("subscriptions")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default(),
        }
    }
}

/// 文件发送状态。
#[derive(Default)]
pub struct FileSend {
    pub path: String,
    pub name: String,
    pub data: Option<Vec<u8>>,
    pub offset: usize,
    pub sending: bool,
    pub last_chunk: Option<Instant>,
    pub chunk_size: usize,
    pub chunk_delay_ms: u64,
    pub progress: Option<String>,
}

impl FileSend {
    pub fn new() -> Self {
        Self {
            chunk_size: 4096,
            chunk_delay_ms: 5,
            ..Default::default()
        }
    }

    pub fn total(&self) -> usize {
        self.data.as_ref().map(|d| d.len()).unwrap_or(0)
    }
}

/// 会话内嵌协议面板的状态（运行期，不落盘）。
#[derive(Clone, Debug)]
pub struct PluginPanelState {
    /// 是否展开插件内容区（收起时只留一行 tab）。
    pub open: bool,
    /// 内容区高度（像素）。
    pub height: f32,
    /// 当前选中的 tab，键为 `plugin/protocol`。
    pub tab: Option<String>,
}

impl Default for PluginPanelState {
    fn default() -> Self {
        Self {
            open: true,
            height: 240.0,
            tab: None,
        }
    }
}

/// 协议 tab 的键。
pub fn plugin_tab_key(plugin: &str, protocol: &str) -> String {
    format!("{plugin}/{protocol}")
}

pub struct SessionState {
    pub session: Session,
    pub params: Params,
    pub mqtt: MqttUi,
    pub status: ChannelStatus,
    pub channel: Option<Channel>,
    pub log: LogStore,

    // 接收合并缓冲：流式传输（串口/TCP）可能把一行/一帧拆成多次 read
    pub rx_pending: Vec<u8>,
    pub rx_pending_at: Option<Instant>,
    pub rx_pending_peer: Option<String>,
    /// 跨块未解码完的多字节字符尾部
    pub rx_decode_rest: Vec<u8>,

    // 收发面板 UI
    pub display_mode: DataMode,
    pub tx_mode: DataMode,
    pub show_timestamp: bool,
    pub autoscroll: bool,
    pub wrap: bool,
    pub max_lines: usize,
    pub filter: DirFilter,
    pub paused: bool,
    /// 暂停时快照的日志条数（暂停期间新到数据不进入视图）
    pub pause_snapshot: Option<usize>,
    pub pending_while_paused: usize,
    pub search: String,
    pub search_hits: Vec<usize>,
    pub search_cursor: usize,
    pub scroll_to_row: Option<usize>,

    pub send_text: String,
    pub periodic: bool,
    pub interval_ms: u64,
    pub timer_running: bool,
    pub next_tick: Option<Instant>,

    pub file: FileSend,
    pub delayed_replies: Vec<(Instant, Vec<u8>, Option<String>)>,

    pub peers: Vec<String>,
    pub target_peer: Option<String>,

    pub collapsed: bool,
    pub note: String,
    pub last_error: String,
    /// 待转发给插件协议的接收数据（宿主在轮询后取走）。
    pub plugin_rx: Vec<(Vec<u8>, Option<String>)>,
    /// 内嵌协议面板状态。
    pub plugin_panel: PluginPanelState,
}

impl SessionState {
    pub fn new(session: Session, config: &Config) -> Self {
        let params = Params::from_cfg(session.kind, &session.cfg);
        let mqtt = MqttUi::from_cfg(&session.cfg);
        Self {
            session,
            params,
            mqtt,
            status: ChannelStatus::Disconnected,
            channel: None,
            log: LogStore::new(config.get_u64("log_max_lines", 5000) as usize),
            rx_pending: Vec::new(),
            rx_pending_at: None,
            rx_pending_peer: None,
            rx_decode_rest: Vec::new(),
            display_mode: DataMode::Ascii,
            tx_mode: DataMode::Ascii,
            show_timestamp: config.get_bool("rx_timestamp", false),
            autoscroll: true,
            wrap: config.get_bool("log_wrap", true),
            max_lines: config.get_u64("log_max_lines", 5000) as usize,
            filter: match config.get_str("log_filter_dir", "both").as_str() {
                "tx" => DirFilter::Tx,
                "rx" => DirFilter::Rx,
                _ => DirFilter::Both,
            },
            paused: false,
            pause_snapshot: None,
            pending_while_paused: 0,
            search: String::new(),
            search_hits: Vec::new(),
            search_cursor: 0,
            scroll_to_row: None,
            send_text: String::new(),
            periodic: false,
            interval_ms: 1000,
            timer_running: false,
            next_tick: None,
            file: FileSend::new(),
            delayed_replies: Vec::new(),
            peers: Vec::new(),
            target_peer: None,
            collapsed: false,
            note: String::new(),
            last_error: String::new(),
            plugin_rx: Vec::new(),
            plugin_panel: PluginPanelState::default(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.channel.is_some()
    }

    /// 打开通道（参数 + MQTT 运行期字段合并为完整配置）。
    pub fn open(&mut self, encoding: &str) {
        if self.channel.is_some() {
            return;
        }
        let mut cfg = self.session.cfg.clone();
        self.params.apply_to(self.session.kind, &mut cfg);
        if self.session.kind == ChannelKind::Mqtt {
            cfg = effective_cfg(&self.session, &self.mqtt);
        }
        self.session.cfg = cfg.clone();
        self.status = ChannelStatus::Connecting;
        self.collapsed = true;
        self.note.clear();
        self.channel = Some(crate::channel::open(self.session.kind, &cfg));
        self.log.clear();
        let _ = encoding;
    }

    pub fn close(&mut self) {
        if let Some(channel) = self.channel.take() {
            channel.close();
            let mut channel = channel;
            channel.join();
        }
        self.status = ChannelStatus::Disconnected;
        self.collapsed = false;
        self.timer_running = false;
        self.next_tick = None;
        self.stop_file_send();
        self.peers.clear();
        self.target_peer = None;
        self.rx_pending.clear();
        self.rx_pending_at = None;
        self.rx_pending_peer = None;
        self.rx_decode_rest.clear();
        if self.session.kind == ChannelKind::Mqtt {
            // 关闭通道会清空运行期订阅，这里从会话配置恢复，便于下次打开
            self.mqtt = MqttUi::from_cfg(&self.session.cfg);
        }
    }

    /// 排空通道事件并更新状态/日志。
    pub fn poll_events(
        &mut self,
        autoreply: &mut AutoReplyEngine,
        lang: Lang,
        encoding: &str,
    ) -> bool {
        let Some(events) = self.channel.as_ref().map(|c| c.events.clone()) else {
            return false;
        };
        let mut received_any = false;
        while let Ok(event) = events.try_recv() {
            match event {
                ChannelEvent::Status(status) => {
                    self.status = status;
                    // 连接失败或断开后重新展开配置，便于修改参数
                    if matches!(status, ChannelStatus::Error | ChannelStatus::Disconnected) {
                        self.collapsed = false;
                    }
                }
                ChannelEvent::Data { data, peer, topic } => {
                    received_any = true;
                    if topic.is_none() && self.coalesce_stream() {
                        if self.rx_pending.is_empty() {
                            self.rx_pending_peer = peer;
                        }
                        self.rx_pending.extend_from_slice(&data);
                        self.rx_pending_at = Some(Instant::now());
                        if self.rx_pending.len() >= 16 * 1024 {
                            self.flush_rx(autoreply, encoding, true);
                        }
                    } else {
                        self.handle_rx(&data, peer, topic, autoreply, encoding);
                    }
                }
                ChannelEvent::Error(message) => {
                    self.last_error = message.clone();
                    self.append_record(LogRecord::new(
                        Direction::Sys,
                        format!("[ERROR] {message}"),
                        Vec::new(),
                    ));
                }
                ChannelEvent::Log { level, message } => {
                    self.append_record(LogRecord::new(
                        Direction::Sys,
                        format!("[{}] {message}", level.as_str()),
                        Vec::new(),
                    ));
                }
                ChannelEvent::Peers(peers) => {
                    self.peers = peers;
                    if let Some(target) = &self.target_peer
                        && !self.peers.contains(target)
                    {
                        self.target_peer = None;
                    }
                }
                ChannelEvent::Subscriptions(subs) => {
                    self.mqtt.subscriptions = subs;
                }
                ChannelEvent::Closed => {
                    self.status = ChannelStatus::Disconnected;
                    self.channel = None;
                    self.timer_running = false;
                    self.next_tick = None;
                }
            }
        }
        let _ = lang;
        self.flush_rx(autoreply, encoding, false);
        received_any
    }

    /// 串口 / TCP（未启用粘包重组时）按流处理，需要合并相邻 read 的碎片。
    fn coalesce_stream(&self) -> bool {
        match self.session.kind {
            ChannelKind::Serial => true,
            ChannelKind::TcpClient | ChannelKind::TcpServer => self.params.pkt.mode == "none",
            _ => false,
        }
    }

    /// 处理一块收到的数据：解码、写日志、触发自动回复。
    fn handle_rx(
        &mut self,
        data: &[u8],
        peer: Option<String>,
        topic: Option<String>,
        autoreply: &mut AutoReplyEngine,
        encoding: &str,
    ) {
        if data.is_empty() {
            return;
        }
        let text = if topic.is_some() || !self.coalesce_stream() {
            util::bytes_to_text(data, self.display_mode.code(), encoding)
        } else if self.display_mode == DataMode::Hex {
            util::bytes_to_text(data, "hex", encoding)
        } else {
            // 跨块保留不完整的多字节字符，避免中文被拆成方块
            let mut buf = std::mem::take(&mut self.rx_decode_rest);
            buf.extend_from_slice(data);
            let (text, rest) = util::decode_incremental(&buf, encoding);
            self.rx_decode_rest = rest;
            text
        };

        if !text.is_empty() {
            let mut rec = LogRecord::new(Direction::Rx, text, data.to_vec());
            if let Some(peer) = peer.clone() {
                rec.peer = peer;
            }
            if let Some(topic) = topic.clone() {
                rec.topic = topic;
            }
            self.append_record(rec);
        }

        // 交给绑定的插件协议（宿主在 poll 之后统一取走）
        if self.session.plugins.iter().any(|b| b.enabled) {
            self.plugin_rx.push((data.to_vec(), peer.clone()));
        }

        for (reply, delay_ms) in autoreply.match_data(data) {
            let send_at = Instant::now() + Duration::from_millis(delay_ms);
            let target = peer.clone();
            if delay_ms == 0 {
                self.send_bytes(&reply, target, encoding);
            } else {
                self.delayed_replies.push((send_at, reply, target));
            }
        }
    }

    /// 空闲 35ms（或缓冲过大）后把合并的接收数据作为一行写入日志。
    fn flush_rx(&mut self, autoreply: &mut AutoReplyEngine, encoding: &str, force: bool) {
        if self.rx_pending.is_empty() {
            return;
        }
        let due = force
            || self.rx_pending.len() >= 16 * 1024
            || self
                .rx_pending_at
                .map(|t| t.elapsed() >= Duration::from_millis(35))
                .unwrap_or(true);
        if !due {
            return;
        }
        let data = std::mem::take(&mut self.rx_pending);
        let peer = self.rx_pending_peer.take();
        self.rx_pending_at = None;
        self.handle_rx(&data, peer, None, autoreply, encoding);
    }

    /// 写入一条日志（暂停时仅计数）。
    pub fn push_log(&mut self, direction: Direction, text: String, raw: Vec<u8>, tag: &str) {
        let mut rec = LogRecord::new(direction, text, raw);
        rec.tag = tag.to_owned();
        self.append_record(rec);
    }

    fn append_record(&mut self, rec: LogRecord) {
        self.log.add(rec);
        if self.paused {
            self.pending_while_paused += 1;
        }
    }

    /// 发送字节并记录 TX。
    pub fn send_bytes(&mut self, data: &[u8], target: Option<String>, encoding: &str) {
        if data.is_empty() {
            return;
        }
        let Some(channel) = self.channel.as_ref() else {
            return;
        };
        let target = if channel.supports_peers {
            target.or_else(|| self.target_peer.clone())
        } else {
            None
        };
        channel.send(data.to_vec(), target);
        let text = util::bytes_to_text(data, self.tx_mode.code(), encoding);
        self.append_record(LogRecord::new(Direction::Tx, text, data.to_vec()));
    }

    /// 按当前发送区内容与模式发送。
    pub fn send_current(&mut self, encoding: &str) -> Result<(), String> {
        if self.channel.is_none() {
            return Err(tr(Lang::Zh, "disconnected").into());
        }
        let data = util::text_to_bytes(&self.send_text, self.tx_mode.code(), encoding)?;
        if data.is_empty() {
            return Ok(());
        }
        self.send_bytes(&data, None, encoding);
        Ok(())
    }

    pub fn set_send_text(&mut self, text: &str, mode: Option<DataMode>) {
        self.send_text = text.to_owned();
        if let Some(mode) = mode {
            self.tx_mode = mode;
        }
    }

    /// 定时发送 / 自动回复延时 / 文件分块的时钟驱动（每帧调用）。
    pub fn tick(&mut self, encoding: &str) {
        let now = Instant::now();

        // 延时自动回复
        let due: Vec<(Vec<u8>, Option<String>)> = {
            let mut keep = Vec::with_capacity(self.delayed_replies.len());
            let mut due = Vec::new();
            for (at, data, target) in self.delayed_replies.drain(..) {
                if at <= now {
                    due.push((data, target));
                } else {
                    keep.push((at, data, target));
                }
            }
            self.delayed_replies = keep;
            due
        };
        for (data, target) in due {
            self.send_bytes(&data, target, encoding);
        }

        // 定时发送
        if self.timer_running
            && let Some(next) = self.next_tick
            && now >= next
        {
            let _ = self.send_current(encoding);
            self.next_tick = Some(now + Duration::from_millis(self.interval_ms.max(100)));
        }

        // 文件分块发送
        if self.file.sending {
            let ready = self
                .file
                .last_chunk
                .map(|t| now.duration_since(t) >= Duration::from_millis(self.file.chunk_delay_ms))
                .unwrap_or(true);
            if ready {
                self.send_next_chunk(encoding);
                self.file.last_chunk = Some(now);
            }
        }
    }

    pub fn start_timer(&mut self) {
        if self.channel.is_none() {
            return;
        }
        self.timer_running = true;
        self.next_tick = Some(Instant::now() + Duration::from_millis(self.interval_ms.max(100)));
    }

    pub fn stop_timer(&mut self) {
        self.timer_running = false;
        self.next_tick = None;
    }

    pub fn start_file_send(&mut self, encoding: &str) {
        if self.file.data.is_none() || self.channel.is_none() {
            return;
        }
        self.file.sending = true;
        self.file.offset = 0;
        self.file.last_chunk = None;
        self.file.progress = Some(String::new());
        let name = self.file.name.clone();
        let total = self.file.total();
        self.push_log(
            Direction::Tx,
            format!("▶ start file send: {name} ({total} bytes)"),
            Vec::new(),
            "file",
        );
        let _ = encoding;
    }

    pub fn stop_file_send(&mut self) {
        self.file.sending = false;
        self.file.last_chunk = None;
        if self.file.data.is_some() {
            self.file.progress = None;
        }
    }

    fn send_next_chunk(&mut self, encoding: &str) {
        let Some(data) = self.file.data.as_ref() else {
            self.stop_file_send();
            return;
        };
        let total = data.len();
        let end = (self.file.offset + self.file.chunk_size.max(1)).min(total);
        let chunk = data[self.file.offset..end].to_vec();
        if self.channel.is_none() {
            self.stop_file_send();
            return;
        }
        self.send_bytes(&chunk, None, encoding);
        self.file.offset = end;
        let pct = if total == 0 { 100 } else { end * 100 / total };
        self.file.progress = Some(format!(
            "{}: {}/{} bytes ({}%)",
            self.file.name, end, total, pct
        ));
        if end >= total {
            let name = self.file.name.clone();
            self.push_log(
                Direction::Tx,
                format!("✔ file send complete: {name}"),
                Vec::new(),
                "file",
            );
            self.file.sending = false;
            self.file.offset = 0;
            self.file.progress = Some(format!("{name}: {total}/{total} bytes (100%)"));
        }
    }

    /// 清空日志。
    pub fn clear_log(&mut self) {
        self.log.clear();
        self.pause_snapshot = if self.paused { Some(0) } else { None };
        self.pending_while_paused = 0;
        self.search_hits.clear();
        self.search_cursor = 0;
    }

    /// 重新计算搜索命中行号。
    pub fn refresh_search(&mut self) {
        self.search_hits.clear();
        self.search_cursor = 0;
        if self.search.trim().is_empty() {
            return;
        }
        let needle = self.search.to_lowercase();
        for (idx, rec) in self.log.all().iter().enumerate() {
            if rec.text.to_lowercase().contains(&needle) {
                self.search_hits.push(idx);
            }
        }
        if let Some(&first) = self.search_hits.first() {
            self.scroll_to_row = Some(first);
        }
    }

    /// 只考虑方向筛选后可见的记录；暂停时冻结为快照，新数据不进入视图。
    pub fn visible_rows(&self) -> Vec<usize> {
        let limit = self.pause_snapshot.unwrap_or(self.log.len());
        self.log
            .all()
            .iter()
            .enumerate()
            .take(limit)
            .filter(|(_, r)| self.filter.passes(r.direction))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn could_send(&self) -> bool {
        self.channel.is_some()
    }
}

/// 会话标题（名称 + 类型）。
pub fn session_title(session: &Session, lang: Lang) -> String {
    format!(
        "{}   [{}]",
        session.name,
        tr(lang, session.kind.label_key())
    )
}
