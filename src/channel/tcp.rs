//! TCP 客户端 / 服务端通道（对应 Python 版 core/tcpudp_channel.py 的 TCP 部分）。

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded};

use super::{Channel, ChannelCommand, ChannelEvent, LogLevel, cfg_bool, cfg_str, cfg_u64};
use crate::model::{ChannelKind, ChannelStatus};
use crate::packet::PacketReassembler;

pub struct TcpClientOptions {
    pub host: String,
    pub port: u16,
    pub reasm: PacketReassembler,
    pub reuse_addr: bool,
}

impl TcpClientOptions {
    pub fn from_cfg(cfg: &serde_json::Map<String, serde_json::Value>) -> Self {
        Self {
            host: cfg_str(cfg, "host", "127.0.0.1"),
            port: cfg_u64(cfg, "port", 8080) as u16,
            reasm: PacketReassembler::from_cfg(cfg),
            reuse_addr: cfg_bool(cfg, "reuse_addr", true),
        }
    }
}

pub fn open_client(options: TcpClientOptions) -> Channel {
    let (cmd_tx, cmd_rx) = bounded(64);
    let (evt_tx, evt_rx) = bounded(1024);
    let handle = std::thread::Builder::new()
        .name("tcp-client".into())
        .spawn(move || run_client(options, cmd_rx, evt_tx))
        .expect("spawn tcp client thread");

    Channel {
        kind: ChannelKind::TcpClient,
        commands: cmd_tx,
        events: evt_rx,
        supports_peers: false,
        supports_subscriptions: false,
        handles: vec![handle],
    }
}

fn run_client(
    options: TcpClientOptions,
    cmd_rx: Receiver<ChannelCommand>,
    evt: Sender<ChannelEvent>,
) {
    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Connecting));
    let addr = format!("{}:{}", options.host, options.port);
    let stream = match TcpStream::connect(&addr) {
        Ok(s) => s,
        Err(e) => {
            let _ = evt.send(ChannelEvent::Error(format!("connect {addr} failed: {e}")));
            let _ = evt.send(ChannelEvent::Status(ChannelStatus::Error));
            let _ = evt.send(ChannelEvent::Closed);
            return;
        }
    };
    let _ = stream.set_nodelay(true);
    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Connected));
    let _ = evt.send(ChannelEvent::Log {
        level: LogLevel::Info,
        message: format!("connected {addr}"),
    });

    let mut reasm = options.reasm;
    let mut stream = stream;
    let mut buf = [0u8; 65536];
    let mut closed = false;

    'outer: loop {
        // 命令
        loop {
            match cmd_rx.try_recv() {
                Ok(ChannelCommand::Send { data, .. }) => {
                    if let Err(e) = stream.write_all(&data) {
                        let _ = evt.send(ChannelEvent::Error(format!("send failed: {e}")));
                    }
                }
                Ok(ChannelCommand::Close) | Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    break 'outer;
                }
                Ok(_) => {}
                Err(crossbeam_channel::TryRecvError::Empty) => break,
            }
        }

        match read_with_timeout(&mut stream, &mut buf) {
            ReadOutcome::Data(n) => {
                for frame in reasm.on_data(&buf[..n]) {
                    let _ = evt.send(ChannelEvent::Data {
                        data: frame,
                        peer: None,
                        topic: None,
                    });
                }
            }
            ReadOutcome::Timeout => {
                for frame in reasm.check_idle() {
                    let _ = evt.send(ChannelEvent::Data {
                        data: frame,
                        peer: None,
                        topic: None,
                    });
                }
            }
            ReadOutcome::Closed => {
                for frame in reasm.flush() {
                    let _ = evt.send(ChannelEvent::Data {
                        data: frame,
                        peer: None,
                        topic: None,
                    });
                }
                closed = true;
                break;
            }
            ReadOutcome::Error(e) => {
                let _ = evt.send(ChannelEvent::Error(format!("read failed: {e}")));
                let _ = evt.send(ChannelEvent::Status(ChannelStatus::Error));
                break;
            }
        }
    }

    let _ = stream.shutdown(Shutdown::Both);
    if closed {
        let _ = evt.send(ChannelEvent::Log {
            level: LogLevel::Warn,
            message: "peer closed the connection".into(),
        });
    }
    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Disconnected));
    let _ = evt.send(ChannelEvent::Closed);
}

enum ReadOutcome {
    Data(usize),
    Timeout,
    Closed,
    Error(String),
}

fn read_with_timeout(stream: &mut TcpStream, buf: &mut [u8]) -> ReadOutcome {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    match stream.read(buf) {
        Ok(0) => ReadOutcome::Closed,
        Ok(n) => ReadOutcome::Data(n),
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            ReadOutcome::Timeout
        }
        Err(e) => ReadOutcome::Error(e.to_string()),
    }
}

// ==================== TCP 服务端 ====================

pub fn open_server(options: TcpClientOptions) -> Channel {
    let (cmd_tx, cmd_rx) = bounded(64);
    let (evt_tx, evt_rx) = bounded(2048);
    let handle = std::thread::Builder::new()
        .name("tcp-server".into())
        .spawn(move || run_server(options, cmd_rx, evt_tx))
        .expect("spawn tcp server thread");

    Channel {
        kind: ChannelKind::TcpServer,
        commands: cmd_tx,
        events: evt_rx,
        supports_peers: true,
        supports_subscriptions: false,
        handles: vec![handle],
    }
}

type PeerMap = Arc<Mutex<HashMap<String, TcpStream>>>;

fn peer_names(peers: &PeerMap) -> Vec<String> {
    let mut names: Vec<String> = peers
        .lock()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    names.sort();
    names
}

fn run_server(
    options: TcpClientOptions,
    cmd_rx: Receiver<ChannelCommand>,
    evt: Sender<ChannelEvent>,
) {
    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Connecting));
    let addr = format!("0.0.0.0:{}", options.port);
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            let _ = evt.send(ChannelEvent::Error(format!("bind {addr} failed: {e}")));
            let _ = evt.send(ChannelEvent::Status(ChannelStatus::Error));
            let _ = evt.send(ChannelEvent::Closed);
            return;
        }
    };
    let _ = listener.set_nonblocking(true);
    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Listening));
    let _ = evt.send(ChannelEvent::Log {
        level: LogLevel::Info,
        message: format!("listening on {addr}"),
    });

    let peers: PeerMap = Arc::new(Mutex::new(HashMap::new()));
    let mut last_peers = Vec::new();

    'outer: loop {
        loop {
            match cmd_rx.try_recv() {
                Ok(ChannelCommand::Send { data, target }) => {
                    let targets: Vec<(String, TcpStream)> = {
                        match peers.lock() {
                            Ok(map) => map
                                .iter()
                                .filter(|(name, _)| {
                                    target
                                        .as_deref()
                                        .map(|t| t == name.as_str())
                                        .unwrap_or(true)
                                })
                                .filter_map(|(name, s)| {
                                    s.try_clone().ok().map(|c| (name.clone(), c))
                                })
                                .collect(),
                            Err(_) => Vec::new(),
                        }
                    };
                    for (name, mut stream) in targets {
                        if let Err(e) = stream.write_all(&data) {
                            let _ = evt.send(ChannelEvent::Log {
                                level: LogLevel::Warn,
                                message: format!("send to {name} failed: {e}"),
                            });
                        }
                    }
                }
                Ok(ChannelCommand::Close) | Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    break 'outer;
                }
                Ok(_) => {}
                Err(crossbeam_channel::TryRecvError::Empty) => break,
            }
        }

        match listener.accept() {
            Ok((stream, addr)) => {
                let tag = format!("{}:{}", addr.ip(), addr.port());
                let _ = stream.set_nodelay(true);
                let reader = stream.try_clone();
                if let Ok(writer) = stream.try_clone()
                    && let Ok(mut map) = peers.lock()
                {
                    map.insert(tag.clone(), writer);
                }
                match reader {
                    Ok(reader) => {
                        let peers_for_thread = peers.clone();
                        let evt_for_thread = evt.clone();
                        let tag_for_thread = tag.clone();
                        let reasm = PacketReassembler::from_cfg(&options.as_cfg_map());
                        std::thread::Builder::new()
                            .name(format!("tcp-peer-{tag}"))
                            .spawn(move || {
                                client_loop(
                                    reader,
                                    tag_for_thread,
                                    reasm,
                                    peers_for_thread,
                                    evt_for_thread,
                                );
                            })
                            .ok();
                    }
                    Err(e) => {
                        let _ = evt.send(ChannelEvent::Error(format!("accept {tag} failed: {e}")));
                    }
                }
                let _ = evt.send(ChannelEvent::Log {
                    level: LogLevel::Info,
                    message: format!("client connected: {tag}"),
                });
            }
            Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = evt.send(ChannelEvent::Error(format!("accept failed: {e}")));
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        let current = peer_names(&peers);
        if current != last_peers {
            last_peers = current.clone();
            let _ = evt.send(ChannelEvent::Peers(current));
        }
    }

    // 关闭所有客户端
    if let Ok(mut map) = peers.lock() {
        for (_, stream) in map.iter() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        map.clear();
    }
    drop(listener);
    let _ = evt.send(ChannelEvent::Peers(Vec::new()));
    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Disconnected));
    let _ = evt.send(ChannelEvent::Closed);
}

impl TcpClientOptions {
    /// 供子线程重建重组器（复用同一套粘包配置）。
    fn as_cfg_map(&self) -> serde_json::Map<String, serde_json::Value> {
        let mut map = serde_json::Map::new();
        match &self.reasm.mode {
            crate::packet::ReasmMode::None => {
                map.insert("pkt_mode".into(), serde_json::Value::String("none".into()));
            }
            crate::packet::ReasmMode::Timeout { idle_ms } => {
                map.insert(
                    "pkt_mode".into(),
                    serde_json::Value::String("timeout".into()),
                );
                map.insert("pkt_idle_ms".into(), serde_json::Value::from(*idle_ms));
            }
            crate::packet::ReasmMode::Delimiter { delimiter, include } => {
                map.insert(
                    "pkt_mode".into(),
                    serde_json::Value::String("delimiter".into()),
                );
                map.insert(
                    "pkt_delimiter".into(),
                    serde_json::Value::String(crate::util::hex_upper(delimiter)),
                );
                map.insert(
                    "pkt_keep_delimiter".into(),
                    serde_json::Value::Bool(*include),
                );
            }
            crate::packet::ReasmMode::LengthPrefix {
                len_bytes,
                little_endian,
                includes_header,
            } => {
                map.insert(
                    "pkt_mode".into(),
                    serde_json::Value::String("length_prefix".into()),
                );
                map.insert("pkt_len_bytes".into(), serde_json::Value::from(*len_bytes));
                map.insert(
                    "pkt_len_endian".into(),
                    serde_json::Value::String(if *little_endian {
                        "little".into()
                    } else {
                        "big".into()
                    }),
                );
                map.insert(
                    "pkt_len_includes_header".into(),
                    serde_json::Value::Bool(*includes_header),
                );
            }
        }
        map
    }
}

fn client_loop(
    mut stream: TcpStream,
    tag: String,
    mut reasm: PacketReassembler,
    peers: PeerMap,
    evt: Sender<ChannelEvent>,
) {
    let mut buf = [0u8; 65536];
    loop {
        match read_with_timeout(&mut stream, &mut buf) {
            ReadOutcome::Data(n) => {
                for frame in reasm.on_data(&buf[..n]) {
                    let _ = evt.send(ChannelEvent::Data {
                        data: frame,
                        peer: Some(tag.clone()),
                        topic: None,
                    });
                }
            }
            ReadOutcome::Timeout => {
                for frame in reasm.check_idle() {
                    let _ = evt.send(ChannelEvent::Data {
                        data: frame,
                        peer: Some(tag.clone()),
                        topic: None,
                    });
                }
            }
            ReadOutcome::Closed | ReadOutcome::Error(_) => {
                for frame in reasm.flush() {
                    let _ = evt.send(ChannelEvent::Data {
                        data: frame,
                        peer: Some(tag.clone()),
                        topic: None,
                    });
                }
                break;
            }
        }
    }
    if let Ok(mut map) = peers.lock() {
        map.remove(&tag);
    }
    let _ = stream.shutdown(Shutdown::Both);
    let _ = evt.send(ChannelEvent::Log {
        level: LogLevel::Warn,
        message: format!("client disconnected: {tag}"),
    });
    let mut names: Vec<String> = peers
        .lock()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    names.sort();
    let _ = evt.send(ChannelEvent::Peers(names));
}
