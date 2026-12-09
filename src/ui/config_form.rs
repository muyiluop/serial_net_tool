//! 会话配置表单（对应 Python 版 ui/session_config.py）。

use egui::{RichText, Ui};

use crate::i18n::{Lang, tr};
use crate::model::ChannelKind;

use super::params::Params;
use super::widgets::{dim_label, field};

const CTRL_W: f32 = 170.0;

fn combo(ui: &mut Ui, id: &str, value: &mut String, options: &[&str]) {
    egui::ComboBox::from_id_salt(id)
        .width(CTRL_W)
        .selected_text(value.clone())
        .show_ui(ui, |ui| {
            for opt in options {
                ui.selectable_value(value, (*opt).to_owned(), *opt);
            }
        });
}

fn text_field(ui: &mut Ui, value: &mut String, hint: &str) {
    ui.add_sized(
        [CTRL_W, 22.0],
        egui::TextEdit::singleline(value).hint_text(hint),
    );
}

fn spin_u16(ui: &mut Ui, value: &mut u16, range: std::ops::RangeInclusive<u16>) {
    ui.add_sized(
        [CTRL_W, 22.0],
        egui::DragValue::new(value).range(range).speed(1),
    );
}

/// 渲染表单；返回配置是否有改动。
pub fn show(
    ui: &mut Ui,
    lang: Lang,
    kind: ChannelKind,
    params: &mut Params,
    enabled: bool,
    ports: &[String],
) -> bool {
    let mut changed = false;
    ui.add_enabled_ui(enabled, |ui| {
        egui::Grid::new("session_cfg_grid")
            .num_columns(2)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                match kind {
                    ChannelKind::Serial => {
                        // 端口：文本可直接输入 + 下拉选择已枚举端口
                        field(ui, tr(lang, "port"), |ui| {
                            ui.horizontal(|ui| {
                                let before = params.port.clone();
                                ui.add_sized(
                                    [104.0, 22.0],
                                    egui::TextEdit::singleline(&mut params.port).hint_text("COM1"),
                                );
                                egui::ComboBox::from_id_salt("cfg_serial_port")
                                    .width(46.0)
                                    .selected_text("")
                                    .show_ui(ui, |ui| {
                                        if ports.is_empty() {
                                            ui.label("—");
                                        }
                                        for port in ports {
                                            ui.selectable_value(
                                                &mut params.port,
                                                port.clone(),
                                                port,
                                            );
                                        }
                                    });
                                changed |= before != params.port;
                            });
                        });
                        field(ui, tr(lang, "baud"), |ui| {
                            ui.horizontal(|ui| {
                                let before = params.baud.clone();
                                ui.add_sized(
                                    [104.0, 22.0],
                                    egui::TextEdit::singleline(&mut params.baud)
                                        .hint_text("115200"),
                                );
                                egui::ComboBox::from_id_salt("cfg_baud")
                                    .width(46.0)
                                    .selected_text("")
                                    .show_ui(ui, |ui| {
                                        for rate in [
                                            "9600", "19200", "38400", "57600", "115200", "230400",
                                            "460800", "921600",
                                        ] {
                                            ui.selectable_value(
                                                &mut params.baud,
                                                rate.to_owned(),
                                                rate,
                                            );
                                        }
                                    });
                                changed |= before != params.baud;
                            });
                        });
                        ui.end_row();

                        field(ui, tr(lang, "bytesize"), |ui| {
                            let before = params.bytesize.clone();
                            combo(
                                ui,
                                "cfg_bytesize",
                                &mut params.bytesize,
                                &["8", "7", "6", "5"],
                            );
                            changed |= before != params.bytesize;
                        });
                        field(ui, tr(lang, "parity"), |ui| {
                            let before = params.parity.clone();
                            combo(
                                ui,
                                "cfg_parity",
                                &mut params.parity,
                                &["N", "E", "O", "M", "S"],
                            );
                            changed |= before != params.parity;
                        });
                        ui.end_row();

                        field(ui, tr(lang, "stopbits"), |ui| {
                            let before = params.stopbits.clone();
                            combo(ui, "cfg_stopbits", &mut params.stopbits, &["1", "1.5", "2"]);
                            changed |= before != params.stopbits;
                        });
                        field(ui, tr(lang, "flow_control"), |ui| {
                            ui.horizontal(|ui| {
                                changed |= ui.checkbox(&mut params.xonxoff, "XON/XOFF").changed();
                                changed |= ui.checkbox(&mut params.rtscts, "RTS/CTS").changed();
                            });
                        });
                        ui.end_row();
                    }
                    ChannelKind::TcpClient => {
                        field(ui, tr(lang, "host"), |ui| {
                            let before = params.host.clone();
                            text_field(ui, &mut params.host, "127.0.0.1");
                            changed |= before != params.host;
                        });
                        field(ui, tr(lang, "port"), |ui| {
                            let before = params.net_port;
                            spin_u16(ui, &mut params.net_port, 0..=65535);
                            changed |= before != params.net_port;
                        });
                        ui.end_row();
                        changed |= pkt_fields(ui, lang, params);
                    }
                    ChannelKind::TcpServer => {
                        field(ui, tr(lang, "listen_port"), |ui| {
                            let before = params.net_port;
                            spin_u16(ui, &mut params.net_port, 0..=65535);
                            changed |= before != params.net_port;
                        });
                        ui.end_row();
                        changed |= pkt_fields(ui, lang, params);
                    }
                    ChannelKind::Udp => {
                        field(ui, tr(lang, "host"), |ui| {
                            let before = params.host.clone();
                            text_field(ui, &mut params.host, "127.0.0.1");
                            changed |= before != params.host;
                        });
                        field(ui, tr(lang, "port"), |ui| {
                            let before = params.net_port;
                            spin_u16(ui, &mut params.net_port, 0..=65535);
                            changed |= before != params.net_port;
                        });
                        ui.end_row();

                        field(ui, tr(lang, "local_port"), |ui| {
                            let before = params.local_port;
                            spin_u16(ui, &mut params.local_port, 0..=65535);
                            changed |= before != params.local_port;
                        });
                        field(ui, tr(lang, "options"), |ui| {
                            ui.horizontal(|ui| {
                                changed |= ui
                                    .checkbox(&mut params.broadcast, tr(lang, "broadcast"))
                                    .changed();
                                changed |= ui
                                    .checkbox(&mut params.multicast, tr(lang, "multicast"))
                                    .changed();
                            });
                        });
                        ui.end_row();

                        field(ui, tr(lang, "multicast_group"), |ui| {
                            ui.add_enabled_ui(params.multicast, |ui| {
                                let before = params.multicast_group.clone();
                                text_field(ui, &mut params.multicast_group, "239.0.0.1");
                                changed |= before != params.multicast_group;
                            });
                        });
                        field(ui, tr(lang, "multicast_iface"), |ui| {
                            ui.add_enabled_ui(params.multicast, |ui| {
                                let before = params.multicast_iface.clone();
                                text_field(ui, &mut params.multicast_iface, "0.0.0.0");
                                changed |= before != params.multicast_iface;
                            });
                        });
                        ui.end_row();
                    }
                    ChannelKind::Mqtt => {
                        field(ui, tr(lang, "broker_addr"), |ui| {
                            let before = params.host.clone();
                            text_field(ui, &mut params.host, "test.mosquitto.org");
                            changed |= before != params.host;
                        });
                        field(ui, tr(lang, "port"), |ui| {
                            let before = params.net_port;
                            spin_u16(ui, &mut params.net_port, 0..=65535);
                            changed |= before != params.net_port;
                        });
                        ui.end_row();

                        field(ui, tr(lang, "client_id"), |ui| {
                            let before = params.client_id.clone();
                            text_field(ui, &mut params.client_id, "serial_net_tool");
                            changed |= before != params.client_id;
                        });
                        field(ui, tr(lang, "keepalive"), |ui| {
                            let before = params.keepalive;
                            spin_u16(ui, &mut params.keepalive, 5..=3600);
                            changed |= before != params.keepalive;
                        });
                        ui.end_row();

                        field(ui, tr(lang, "username"), |ui| {
                            let before = params.username.clone();
                            text_field(ui, &mut params.username, "");
                            changed |= before != params.username;
                        });
                        field(ui, tr(lang, "password"), |ui| {
                            let before = params.password.clone();
                            ui.add_sized(
                                [CTRL_W, 22.0],
                                egui::TextEdit::singleline(&mut params.password).password(true),
                            );
                            changed |= before != params.password;
                        });
                        ui.end_row();

                        field(ui, tr(lang, "options"), |ui| {
                            changed |= ui
                                .checkbox(&mut params.use_tls, tr(lang, "use_tls"))
                                .changed();
                        });
                        ui.end_row();
                    }
                }
            });
    });
    changed
}

/// 粘包重组字段。
fn pkt_fields(ui: &mut Ui, lang: Lang, params: &mut Params) -> bool {
    let mut changed = false;
    ui.end_row();
    field(ui, tr(lang, "pkt_mode"), |ui| {
        let mut mode = params.pkt.mode.clone();
        combo(
            ui,
            "cfg_pkt_mode",
            &mut mode,
            &["none", "timeout", "delimiter", "length_prefix"],
        );
        if mode != params.pkt.mode {
            params.pkt.mode = mode;
            changed = true;
        }
    });
    field(ui, tr(lang, "pkt_idle_ms"), |ui| {
        ui.add_enabled_ui(params.pkt.mode == "timeout", |ui| {
            let before = params.pkt.idle_ms;
            ui.add_sized(
                [CTRL_W, 22.0],
                egui::DragValue::new(&mut params.pkt.idle_ms).range(1..=10000),
            );
            changed |= before != params.pkt.idle_ms;
        });
    });
    ui.end_row();

    field(ui, tr(lang, "pkt_delimiter"), |ui| {
        ui.add_enabled_ui(params.pkt.mode == "delimiter", |ui| {
            let before = params.pkt.delimiter.clone();
            text_field(ui, &mut params.pkt.delimiter, "0D 0A");
            changed |= before != params.pkt.delimiter;
        });
    });
    field(ui, tr(lang, "pkt_keep_delimiter"), |ui| {
        ui.add_enabled_ui(params.pkt.mode == "delimiter", |ui| {
            changed |= ui.checkbox(&mut params.pkt.keep_delimiter, "").changed();
        });
    });
    ui.end_row();

    field(ui, tr(lang, "pkt_len_bytes"), |ui| {
        ui.add_enabled_ui(params.pkt.mode == "length_prefix", |ui| {
            let mut s = params.pkt.len_bytes.to_string();
            combo(ui, "cfg_pkt_len_bytes", &mut s, &["1", "2", "4", "8"]);
            if let Ok(v) = s.parse::<u8>()
                && v != params.pkt.len_bytes
            {
                params.pkt.len_bytes = v;
                changed = true;
            }
        });
    });
    field(ui, tr(lang, "pkt_len_endian"), |ui| {
        ui.add_enabled_ui(params.pkt.mode == "length_prefix", |ui| {
            let before = params.pkt.len_endian.clone();
            combo(
                ui,
                "cfg_pkt_len_endian",
                &mut params.pkt.len_endian,
                &["big", "little"],
            );
            changed |= before != params.pkt.len_endian;
        });
    });
    ui.end_row();

    field(ui, tr(lang, "pkt_len_includes_header"), |ui| {
        ui.add_enabled_ui(params.pkt.mode == "length_prefix", |ui| {
            changed |= ui.checkbox(&mut params.pkt.includes_header, "").changed();
        });
    });
    ui.end_row();

    if params.pkt.mode != "none" {
        dim_label(
            ui,
            match params.pkt.mode.as_str() {
                "timeout" => "空闲超时后把缓冲区作为一帧",
                "delimiter" => "按分隔符切分数据流",
                "length_prefix" => "按长度头解析帧边界",
                _ => "",
            },
        );
        ui.end_row();
    }
    let _ = RichText::new("");
    changed
}
