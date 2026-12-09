//! UDP 通道：单播 / 广播 / 组播（对应 Python 版 core/tcpudp_channel.py 的 UDP 部分）。

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded};

use super::{Channel, ChannelCommand, ChannelEvent, LogLevel, cfg_bool, cfg_str, cfg_u64};
use crate::model::{ChannelKind, ChannelStatus};

pub struct UdpOptions {
    pub host: String,
    pub port: u16,
    pub local_port: u16,
    pub broadcast: bool,
    pub multicast: bool,
    pub multicast_group: String,
    pub multicast_iface: String,
}

impl UdpOptions {
    pub fn from_cfg(cfg: &serde_json::Map<String, serde_json::Value>) -> Self {
        Self {
            host: cfg_str(cfg, "host", "127.0.0.1"),
            port: cfg_u64(cfg, "port", 8080) as u16,
            local_port: cfg_u64(cfg, "local_port", 0) as u16,
            broadcast: cfg_bool(cfg, "broadcast", false),
            multicast: cfg_bool(cfg, "multicast", false),
            multicast_group: cfg_str(cfg, "multicast_group", ""),
            multicast_iface: cfg_str(cfg, "multicast_iface", "0.0.0.0"),
        }
    }
}

pub fn open(options: UdpOptions) -> Channel {
    let (cmd_tx, cmd_rx) = bounded(64);
    let (evt_tx, evt_rx) = bounded(1024);
    let handle = std::thread::Builder::new()
        .name("udp-io".into())
        .spawn(move || run(options, cmd_rx, evt_tx))
        .expect("spawn udp thread");

    Channel {
        kind: ChannelKind::Udp,
        commands: cmd_tx,
        events: evt_rx,
        supports_peers: false,
        supports_subscriptions: false,
        handles: vec![handle],
    }
}

fn run(options: UdpOptions, cmd_rx: Receiver<ChannelCommand>, evt: Sender<ChannelEvent>) {
    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Connecting));

    // 组播：绑定 (local_port 或 组播端口)；单播/广播：仅当指定了本地端口才绑定固定端口
    let bind_port = if options.multicast {
        if options.local_port > 0 {
            options.local_port
        } else {
            options.port
        }
    } else {
        options.local_port
    };
    let socket = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, bind_port)) {
        Ok(s) => s,
        Err(e) => {
            let _ = evt.send(ChannelEvent::Error(format!(
                "udp bind :{bind_port} failed: {e}"
            )));
            let _ = evt.send(ChannelEvent::Status(ChannelStatus::Error));
            let _ = evt.send(ChannelEvent::Closed);
            return;
        }
    };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(100)));

    if options.broadcast
        && let Err(e) = socket.set_broadcast(true)
    {
        let _ = evt.send(ChannelEvent::Error(format!("enable broadcast failed: {e}")));
    }

    let target_ip = if options.multicast {
        match options.multicast_group.parse::<Ipv4Addr>() {
            Ok(ip) => {
                let iface: Ipv4Addr = options
                    .multicast_iface
                    .parse()
                    .unwrap_or(Ipv4Addr::UNSPECIFIED);
                if let Err(e) = socket.join_multicast_v4(&ip, &iface) {
                    let _ = evt.send(ChannelEvent::Error(format!(
                        "join multicast {ip} failed: {e}"
                    )));
                    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Error));
                    let _ = evt.send(ChannelEvent::Closed);
                    return;
                }
                let _ = socket.set_multicast_loop_v4(true);
                ip
            }
            Err(e) => {
                let _ = evt.send(ChannelEvent::Error(format!("invalid multicast group: {e}")));
                let _ = evt.send(ChannelEvent::Status(ChannelStatus::Error));
                let _ = evt.send(ChannelEvent::Closed);
                return;
            }
        }
    } else {
        match options.host.parse::<Ipv4Addr>() {
            Ok(ip) => ip,
            Err(_) => {
                // 不是 IP 时尝试域名解析
                match std::net::ToSocketAddrs::to_socket_addrs(&(
                    options.host.as_str(),
                    options.port,
                )) {
                    Ok(addrs) => match addrs.into_iter().find(|a| a.is_ipv4()) {
                        Some(SocketAddr::V4(v4)) => *v4.ip(),
                        _ => {
                            let _ = evt.send(ChannelEvent::Error(format!(
                                "cannot resolve host: {}",
                                options.host
                            )));
                            let _ = evt.send(ChannelEvent::Status(ChannelStatus::Error));
                            let _ = evt.send(ChannelEvent::Closed);
                            return;
                        }
                    },
                    Err(e) => {
                        let _ = evt.send(ChannelEvent::Error(format!("resolve host failed: {e}")));
                        let _ = evt.send(ChannelEvent::Status(ChannelStatus::Error));
                        let _ = evt.send(ChannelEvent::Closed);
                        return;
                    }
                }
            }
        }
    };
    let target = SocketAddrV4::new(target_ip, options.port);

    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Connected));
    let _ = evt.send(ChannelEvent::Log {
        level: LogLevel::Info,
        message: format!("udp ready, target {target}"),
    });

    let mut buf = [0u8; 65536];
    'outer: loop {
        loop {
            match cmd_rx.try_recv() {
                Ok(ChannelCommand::Send { data, .. }) => {
                    if let Err(e) = socket.send_to(&data, target) {
                        let _ = evt.send(ChannelEvent::Error(format!("udp send failed: {e}")));
                    }
                }
                Ok(ChannelCommand::Close) | Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    break 'outer;
                }
                Ok(_) => {}
                Err(crossbeam_channel::TryRecvError::Empty) => break,
            }
        }

        match socket.recv_from(&mut buf) {
            Ok((n, addr)) => {
                let _ = evt.send(ChannelEvent::Data {
                    data: buf[..n].to_vec(),
                    peer: Some(addr.ip().to_string()),
                    topic: None,
                });
            }
            Err(ref e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) => {
                let _ = evt.send(ChannelEvent::Error(format!("udp recv failed: {e}")));
                break;
            }
        }
    }

    drop(socket);
    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Disconnected));
    let _ = evt.send(ChannelEvent::Closed);
}
