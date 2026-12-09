//! 串口通道（对应 Python 版 core/serial_channel.py），基于 `serialport` crate。

use std::io::{Read, Write};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded};
use serialport::{DataBits, FlowControl, Parity, StopBits};

use super::{Channel, ChannelCommand, ChannelEvent, LogLevel, cfg_bool, cfg_str, cfg_u64};
use crate::model::{ChannelKind, ChannelStatus};

pub struct SerialOptions {
    pub port: String,
    pub baud: u32,
    pub data_bits: u8,
    pub parity: String,
    pub stop_bits: String,
    pub xonxoff: bool,
    pub rtscts: bool,
}

impl SerialOptions {
    pub fn from_cfg(cfg: &serde_json::Map<String, serde_json::Value>) -> Self {
        Self {
            port: cfg_str(cfg, "port", ""),
            baud: cfg_u64(cfg, "baud", 9600) as u32,
            data_bits: cfg_u64(cfg, "bytesize", 8) as u8,
            parity: cfg_str(cfg, "parity", "N"),
            stop_bits: cfg_str(cfg, "stopbits", "1"),
            xonxoff: cfg_bool(cfg, "xonxoff", false),
            rtscts: cfg_bool(cfg, "rtscts", false),
        }
    }
}

/// 枚举系统可用串口：[(端口名, 描述)]
pub fn list_ports() -> Vec<(String, String)> {
    serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .map(|p| {
            let desc = match p.port_type {
                serialport::SerialPortType::UsbPort(info) => {
                    info.product.unwrap_or_else(|| "USB".into())
                }
                serialport::SerialPortType::PciPort => "PCI".into(),
                serialport::SerialPortType::BluetoothPort => "Bluetooth".into(),
                _ => String::new(),
            };
            (p.port_name, desc)
        })
        .collect()
}

pub fn open(options: SerialOptions) -> Channel {
    let (cmd_tx, cmd_rx): (Sender<ChannelCommand>, Receiver<ChannelCommand>) = bounded(64);
    let (evt_tx, evt_rx) = bounded(1024);

    let handle = std::thread::Builder::new()
        .name("serial-io".into())
        .spawn(move || run(options, cmd_rx, evt_tx))
        .expect("spawn serial thread");

    Channel {
        kind: ChannelKind::Serial,
        commands: cmd_tx,
        events: evt_rx,
        supports_peers: false,
        supports_subscriptions: false,
        handles: vec![handle],
    }
}

fn run(options: SerialOptions, cmd_rx: Receiver<ChannelCommand>, evt: Sender<ChannelEvent>) {
    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Connecting));
    let mut builder = serialport::new(&options.port, options.baud)
        .data_bits(match options.data_bits {
            5 => DataBits::Five,
            6 => DataBits::Six,
            7 => DataBits::Seven,
            _ => DataBits::Eight,
        })
        .parity(match options.parity.as_str() {
            "E" => Parity::Even,
            "O" => Parity::Odd,
            // serialport (Rust) 仅支持 None/Odd/Even；M/S 退化为 None 并在 UI 中保留选项
            "M" | "S" => Parity::None,
            _ => Parity::None,
        })
        .stop_bits(match options.stop_bits.as_str() {
            // serialport 不支持 1.5 停止位，按 1 位处理
            "2" => StopBits::Two,
            _ => StopBits::One,
        })
        .timeout(Duration::from_millis(50));

    builder = if options.rtscts {
        builder.flow_control(FlowControl::Hardware)
    } else if options.xonxoff {
        builder.flow_control(FlowControl::Software)
    } else {
        builder.flow_control(FlowControl::None)
    };

    let mut port = match builder.open() {
        Ok(p) => p,
        Err(e) => {
            let _ = evt.send(ChannelEvent::Error(format!(
                "open {} failed: {e}",
                if options.port.is_empty() {
                    "<no port>"
                } else {
                    &options.port
                }
            )));
            let _ = evt.send(ChannelEvent::Status(ChannelStatus::Error));
            let _ = evt.send(ChannelEvent::Closed);
            return;
        }
    };

    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Connected));
    let _ = evt.send(ChannelEvent::Log {
        level: LogLevel::Info,
        message: format!("serial opened: {} @ {}", options.port, options.baud),
    });

    let mut buf = [0u8; 4096];
    'outer: loop {
        // 命令优先处理，避免写操作被读阻塞
        loop {
            match cmd_rx.try_recv() {
                Ok(ChannelCommand::Send { data, .. }) => {
                    if let Err(e) = port.write_all(&data).and_then(|_| port.flush()) {
                        let _ = evt.send(ChannelEvent::Error(format!("serial write failed: {e}")));
                    }
                }
                Ok(ChannelCommand::Close) | Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    break 'outer;
                }
                Ok(_) => {}
                Err(crossbeam_channel::TryRecvError::Empty) => break,
            }
        }

        match port.read(&mut buf) {
            Ok(0) => {}
            Ok(n) => {
                let _ = evt.send(ChannelEvent::Data {
                    data: buf[..n].to_vec(),
                    peer: None,
                    topic: None,
                });
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) => {
                let _ = evt.send(ChannelEvent::Error(format!("serial read failed: {e}")));
                let _ = evt.send(ChannelEvent::Status(ChannelStatus::Error));
                break;
            }
        }
    }

    let _ = port.clear(serialport::ClearBuffer::All);
    drop(port);
    let _ = evt.send(ChannelEvent::Log {
        level: LogLevel::Info,
        message: "serial closed".into(),
    });
    let _ = evt.send(ChannelEvent::Status(ChannelStatus::Disconnected));
    let _ = evt.send(ChannelEvent::Closed);
}
