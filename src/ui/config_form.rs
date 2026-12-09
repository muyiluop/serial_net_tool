//! 会话配置表单（对应 Python 版 ui/session_config.py）。
//!
//! 响应式：按可用宽度自动 1–5 列，控件宽度随列宽填充，大窗口不浪费、小窗口不堆叠。

use egui::{RichText, Ui};

use crate::i18n::{Lang, tr};
use crate::model::ChannelKind;

use super::layout::Metrics;
use super::params::Params;
use super::widgets::dim_label;

/// 表单字段类型（借用地引用参数，渲染后再统一写回）。
enum Field<'a> {
    Text {
        value: &'a mut String,
        hint: &'static str,
    },
    Password {
        value: &'a mut String,
    },
    Port {
        value: &'a mut String,
    },
    Baud {
        value: &'a mut String,
    },
    Combo {
        value: &'a mut String,
        options: &'static [&'static str],
    },
    ComboU8 {
        value: &'a mut u8,
        options: &'static [(u8, &'static str)],
    },
    Spin {
        value: &'a mut u16,
        range: std::ops::RangeInclusive<u16>,
    },
    SpinU64 {
        value: &'a mut u64,
        range: std::ops::RangeInclusive<u64>,
    },
    Options {
        a: (&'static str, &'a mut bool),
        b: (&'static str, &'a mut bool),
    },
    Check {
        label: &'static str,
        value: &'a mut bool,
    },
}

struct Row<'a> {
    label: &'static str,
    field: Field<'a>,
    enabled: bool,
}

impl<'a> Row<'a> {
    fn new(label: &'static str, field: Field<'a>) -> Self {
        Self {
            label,
            field,
            enabled: true,
        }
    }

    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

const PKT_MODES: &[&str] = &["none", "timeout", "delimiter", "length_prefix"];
const ENDIANS: &[&str] = &["big", "little"];
const DATA_BITS: &[&str] = &["8", "7", "6", "5"];
const PARITIES: &[&str] = &["N", "E", "O", "M", "S"];
const STOP_BITS: &[&str] = &["1", "1.5", "2"];
const BAUD_RATES: &[&str] = &[
    "9600", "19200", "38400", "57600", "115200", "230400", "460800", "921600",
];

/// 渲染表单；返回配置是否有改动。
pub fn show(
    ui: &mut Ui,
    lang: Lang,
    kind: ChannelKind,
    params: &mut Params,
    enabled: bool,
    ports: &[String],
    salt: &str,
) -> bool {
    let width = ui.available_width();
    let metrics = Metrics::from(ui.ctx().screen_rect().size());
    let columns = metrics.config_columns(width);
    let field_width = metrics.field_width(width, columns);

    let mut rows: Vec<Row> = Vec::new();
    match kind {
        ChannelKind::Serial => {
            rows.push(Row::new(
                tr(lang, "port"),
                Field::Port {
                    value: &mut params.port,
                },
            ));
            rows.push(Row::new(
                tr(lang, "baud"),
                Field::Baud {
                    value: &mut params.baud,
                },
            ));
            rows.push(Row::new(
                tr(lang, "bytesize"),
                Field::Combo {
                    value: &mut params.bytesize,
                    options: DATA_BITS,
                },
            ));
            rows.push(Row::new(
                tr(lang, "parity"),
                Field::Combo {
                    value: &mut params.parity,
                    options: PARITIES,
                },
            ));
            rows.push(Row::new(
                tr(lang, "stopbits"),
                Field::Combo {
                    value: &mut params.stopbits,
                    options: STOP_BITS,
                },
            ));
            rows.push(Row::new(
                tr(lang, "flow_control"),
                Field::Options {
                    a: ("XON/XOFF", &mut params.xonxoff),
                    b: ("RTS/CTS", &mut params.rtscts),
                },
            ));
        }
        ChannelKind::TcpClient => {
            rows.push(Row::new(
                tr(lang, "host"),
                Field::Text {
                    value: &mut params.host,
                    hint: "127.0.0.1",
                },
            ));
            rows.push(Row::new(
                tr(lang, "port"),
                Field::Spin {
                    value: &mut params.net_port,
                    range: 0..=65535,
                },
            ));
            rows.extend(pkt_rows(lang, &mut params.pkt));
        }
        ChannelKind::TcpServer => {
            rows.push(Row::new(
                tr(lang, "listen_port"),
                Field::Spin {
                    value: &mut params.net_port,
                    range: 0..=65535,
                },
            ));
            rows.extend(pkt_rows(lang, &mut params.pkt));
        }
        ChannelKind::Udp => {
            rows.push(Row::new(
                tr(lang, "host"),
                Field::Text {
                    value: &mut params.host,
                    hint: "127.0.0.1",
                },
            ));
            rows.push(Row::new(
                tr(lang, "port"),
                Field::Spin {
                    value: &mut params.net_port,
                    range: 0..=65535,
                },
            ));
            rows.push(Row::new(
                tr(lang, "local_port"),
                Field::Spin {
                    value: &mut params.local_port,
                    range: 0..=65535,
                },
            ));
            let multicast = params.multicast;
            rows.push(Row::new(
                tr(lang, "options"),
                Field::Options {
                    a: (tr(lang, "broadcast"), &mut params.broadcast),
                    b: (tr(lang, "multicast"), &mut params.multicast),
                },
            ));
            rows.push(
                Row::new(
                    tr(lang, "multicast_group"),
                    Field::Text {
                        value: &mut params.multicast_group,
                        hint: "239.0.0.1",
                    },
                )
                .enabled(multicast),
            );
            rows.push(
                Row::new(
                    tr(lang, "multicast_iface"),
                    Field::Text {
                        value: &mut params.multicast_iface,
                        hint: "0.0.0.0",
                    },
                )
                .enabled(multicast),
            );
        }
        ChannelKind::Mqtt => {
            rows.push(Row::new(
                tr(lang, "broker_addr"),
                Field::Text {
                    value: &mut params.host,
                    hint: "test.mosquitto.org",
                },
            ));
            rows.push(Row::new(
                tr(lang, "port"),
                Field::Spin {
                    value: &mut params.net_port,
                    range: 0..=65535,
                },
            ));
            rows.push(Row::new(
                tr(lang, "client_id"),
                Field::Text {
                    value: &mut params.client_id,
                    hint: "serial_net_tool",
                },
            ));
            rows.push(Row::new(
                tr(lang, "keepalive"),
                Field::Spin {
                    value: &mut params.keepalive,
                    range: 5..=3600,
                },
            ));
            rows.push(Row::new(
                tr(lang, "username"),
                Field::Text {
                    value: &mut params.username,
                    hint: "",
                },
            ));
            rows.push(Row::new(
                tr(lang, "password"),
                Field::Password {
                    value: &mut params.password,
                },
            ));
            rows.push(Row::new(
                tr(lang, "options"),
                Field::Check {
                    label: tr(lang, "use_tls"),
                    value: &mut params.use_tls,
                },
            ));
        }
    }

    let mut changed = false;
    egui::Grid::new(("session_cfg_grid", salt))
        .num_columns(columns)
        .spacing([16.0, 7.0])
        .show(ui, |ui| {
            for (index, row) in rows.iter_mut().enumerate() {
                ui.add_enabled_ui(enabled && row.enabled, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(field_width);
                        ui.add(
                            egui::Label::new(
                                RichText::new(row.label)
                                    .size(11.0)
                                    .color(ui.visuals().weak_text_color()),
                            )
                            .truncate(),
                        );
                        ui.add_space(2.0);
                        changed |=
                            render_field(ui, field_width, &mut row.field, salt, index, ports);
                    });
                });
                if (index + 1) % columns == 0 {
                    ui.end_row();
                }
            }
        });

    // 粘包模式说明
    if matches!(kind, ChannelKind::TcpClient | ChannelKind::TcpServer) && params.pkt.mode != "none"
    {
        dim_label(
            ui,
            match params.pkt.mode.as_str() {
                "timeout" => "空闲超时后把缓冲区作为一帧",
                "delimiter" => "按分隔符切分数据流",
                "length_prefix" => "按长度头解析帧边界",
                _ => "",
            },
        );
    }

    changed
}

/// 粘包重组相关字段。
fn pkt_rows(lang: Lang, pkt: &mut super::params::PktParams) -> Vec<Row<'_>> {
    let mode_timeout = pkt.mode == "timeout";
    let mode_delim = pkt.mode == "delimiter";
    let mode_len = pkt.mode == "length_prefix";

    vec![
        Row {
            label: tr(lang, "pkt_mode"),
            field: Field::Combo {
                value: &mut pkt.mode,
                options: PKT_MODES,
            },
            enabled: true,
        },
        Row {
            label: tr(lang, "pkt_idle_ms"),
            field: Field::SpinU64 {
                value: &mut pkt.idle_ms,
                range: 1..=10000,
            },
            enabled: mode_timeout,
        },
        Row {
            label: tr(lang, "pkt_delimiter"),
            field: Field::Text {
                value: &mut pkt.delimiter,
                hint: "0D 0A",
            },
            enabled: mode_delim,
        },
        Row {
            label: tr(lang, "pkt_keep_delimiter"),
            field: Field::Check {
                label: "",
                value: &mut pkt.keep_delimiter,
            },
            enabled: mode_delim,
        },
        Row {
            label: tr(lang, "pkt_len_bytes"),
            field: Field::ComboU8 {
                value: &mut pkt.len_bytes,
                options: &[(1, "1"), (2, "2"), (4, "4"), (8, "8")],
            },
            enabled: mode_len,
        },
        Row {
            label: tr(lang, "pkt_len_endian"),
            field: Field::Combo {
                value: &mut pkt.len_endian,
                options: ENDIANS,
            },
            enabled: mode_len,
        },
        Row {
            label: tr(lang, "pkt_len_includes_header"),
            field: Field::Check {
                label: "",
                value: &mut pkt.includes_header,
            },
            enabled: mode_len,
        },
    ]
}

fn render_field(
    ui: &mut Ui,
    width: f32,
    field: &mut Field,
    salt: &str,
    index: usize,
    ports: &[String],
) -> bool {
    let mut changed = false;
    match field {
        Field::Text { value, hint } => {
            changed |= ui
                .add_sized(
                    [width, 22.0],
                    egui::TextEdit::singleline(*value).hint_text(*hint),
                )
                .changed();
        }
        Field::Password { value } => {
            changed |= ui
                .add_sized(
                    [width, 22.0],
                    egui::TextEdit::singleline(*value).password(true),
                )
                .changed();
        }
        Field::Port { value } => {
            ui.horizontal(|ui| {
                let edit_w = (width - 50.0).max(70.0);
                changed |= ui
                    .add_sized(
                        [edit_w, 22.0],
                        egui::TextEdit::singleline(*value).hint_text("COM1"),
                    )
                    .changed();
                egui::ComboBox::from_id_salt((salt, index, "port"))
                    .width(44.0)
                    .selected_text("")
                    .show_ui(ui, |ui| {
                        if ports.is_empty() {
                            ui.label("—");
                        }
                        for port in ports {
                            changed |= ui.selectable_value(*value, port.clone(), port).changed();
                        }
                    });
            });
        }
        Field::Baud { value } => {
            ui.horizontal(|ui| {
                let edit_w = (width - 50.0).max(70.0);
                changed |= ui
                    .add_sized(
                        [edit_w, 22.0],
                        egui::TextEdit::singleline(*value).hint_text("115200"),
                    )
                    .changed();
                egui::ComboBox::from_id_salt((salt, index, "baud"))
                    .width(44.0)
                    .selected_text("")
                    .show_ui(ui, |ui| {
                        for rate in BAUD_RATES {
                            changed |= ui
                                .selectable_value(*value, (*rate).to_owned(), *rate)
                                .changed();
                        }
                    });
            });
        }
        Field::Combo { value, options } => {
            egui::ComboBox::from_id_salt((salt, index, "combo"))
                .width(width)
                .selected_text((*value).clone())
                .show_ui(ui, |ui| {
                    for option in *options {
                        changed |= ui
                            .selectable_value(*value, (*option).to_owned(), *option)
                            .changed();
                    }
                });
        }
        Field::ComboU8 { value, options } => {
            let current = options
                .iter()
                .find(|(v, _)| *v == **value)
                .map(|(_, label)| *label)
                .unwrap_or("?");
            egui::ComboBox::from_id_salt((salt, index, "combo_u8"))
                .width(width)
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (v, label) in *options {
                        changed |= ui.selectable_value(*value, *v, *label).changed();
                    }
                });
        }
        Field::Spin { value, range } => {
            changed |= ui
                .add_sized(
                    [width, 22.0],
                    egui::DragValue::new(*value).range(range.clone()).speed(1),
                )
                .changed();
        }
        Field::SpinU64 { value, range } => {
            changed |= ui
                .add_sized(
                    [width, 22.0],
                    egui::DragValue::new(*value).range(range.clone()).speed(1),
                )
                .changed();
        }
        Field::Options { a, b } => {
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(a.1, a.0).changed();
                changed |= ui.checkbox(b.1, b.0).changed();
            });
        }
        Field::Check { label, value } => {
            changed |= ui.checkbox(value, *label).changed();
        }
    }
    changed
}
