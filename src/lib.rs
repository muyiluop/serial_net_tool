//! 串口与网络调试工具（Rust / egui 重构版）库入口。
//!
//! 模块划分对应 Python 版：
//! - `channel`  ← core/serial_channel.py / tcpudp_channel.py / mqtt_channel.py
//! - `packet`   ← core/packet_reassembler.py
//! - `logs`     ← core/log_store.py
//! - `autoreply`← core/autoreply.py
//! - `records`  ← core/packet_records.py
//! - `config`   ← core/config.py
//! - `tools`    ← tools/*.py + plugins/modbus_tool/frame.py
//! - `ui`       ← main_window.py / ui/*.py

pub mod autoreply;
pub mod channel;
pub mod config;
pub mod i18n;
pub mod logs;
pub mod model;
pub mod net;
pub mod packet;
pub mod plugin;
pub mod records;
pub mod theme;
pub mod tools;
pub mod ui;
pub mod util;
