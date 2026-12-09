//! 右侧工具面板（对应 Python 版 ui/tools_panel.py + 内置示例插件）：
//! CRC / 校验和 / 进制转换 / Hex 转文件 / 自动回复 / 报文记录 /
//! Modbus 报文构造与解析 / 字节反转 / 编解码工具。

use base64::Engine;
use egui::{RichText, Ui};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use crate::autoreply::{AutoReplyEngine, MATCH_TYPES, ReplyRule};
use crate::config::Config;
use crate::i18n::{Lang, tr};
use crate::records::PacketRecord;
use crate::theme::Palette;
use crate::tools::{check, conv, crc, modbus};
use crate::util;

use super::state::DataMode;
use super::widgets::{dim_label, primary_button};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToolPage {
    Crc,
    Checksum,
    Convert,
    HexFile,
    AutoReply,
    Records,
    ModbusBuild,
    ModbusDecode,
    Reverse,
    Codec,
}

impl ToolPage {
    const ALL: [ToolPage; 10] = [
        ToolPage::Crc,
        ToolPage::Checksum,
        ToolPage::Convert,
        ToolPage::HexFile,
        ToolPage::AutoReply,
        ToolPage::Records,
        ToolPage::ModbusBuild,
        ToolPage::ModbusDecode,
        ToolPage::Reverse,
        ToolPage::Codec,
    ];

    pub fn label(self, lang: Lang) -> String {
        match self {
            ToolPage::Crc => tr(lang, "crc").to_owned(),
            ToolPage::Checksum => tr(lang, "checksum").to_owned(),
            ToolPage::Convert => tr(lang, "convert").to_owned(),
            ToolPage::HexFile => tr(lang, "hex_to_file").to_owned(),
            ToolPage::AutoReply => tr(lang, "auto_reply").to_owned(),
            ToolPage::Records => tr(lang, "packet_records").to_owned(),
            ToolPage::ModbusBuild => tr(lang, "modbus_frame").to_owned(),
            ToolPage::ModbusDecode => tr(lang, "modbus_decode").to_owned(),
            ToolPage::Reverse => tr(lang, "reverse_tool").to_owned(),
            ToolPage::Codec => tr(lang, "codec_tool").to_owned(),
        }
    }

    /// 插件 id（用于启用/禁用持久化）。
    pub fn plugin_id(self) -> Option<&'static str> {
        match self {
            ToolPage::Reverse => Some("reverse"),
            ToolPage::Codec => Some("codec_tool"),
            _ => None,
        }
    }
}

pub struct CrcState {
    pub algo: String,
    pub input: String,
    pub hex_mode: bool,
    pub width: u32,
    pub poly: String,
    pub init: String,
    pub xorout: String,
    pub refin: bool,
    pub refout: bool,
}

impl Default for CrcState {
    fn default() -> Self {
        Self {
            algo: "CRC-16/MODBUS".into(),
            input: String::new(),
            hex_mode: true,
            width: 16,
            poly: "0x8005".into(),
            init: "0xFFFF".into(),
            xorout: "0x0000".into(),
            refin: true,
            refout: true,
        }
    }
}

#[derive(Default)]
pub struct ChecksumState {
    pub input: String,
    pub hex_mode: bool,
}

pub struct ConvertState {
    pub int_text: String,
    pub base: String,
    pub str_text: String,
    pub str_out: String,
    pub hex_input: String,
    pub swap_out: String,
}

impl Default for ConvertState {
    fn default() -> Self {
        Self {
            int_text: "255".into(),
            base: "DEC".into(),
            str_text: "Hello".into(),
            str_out: String::new(),
            hex_input: "01 02 03 04".into(),
            swap_out: String::new(),
        }
    }
}

#[derive(Default)]
pub struct HexFileState {
    pub input: String,
    pub preview: String,
}

pub struct AutoReplyState {
    pub enabled: bool,
    pub rules: Vec<ReplyRule>,
    pub selected: Option<usize>,
    pub error: String,
}

impl Default for AutoReplyState {
    fn default() -> Self {
        Self {
            enabled: true,
            rules: Vec::new(),
            selected: None,
            error: String::new(),
        }
    }
}

pub struct RecordEditor {
    pub editing_id: Option<String>,
    pub name: String,
    pub text: String,
    pub hex_mode: bool,
    pub hint: String,
}

pub struct RecordsState {
    pub items: Vec<PacketRecord>,
    pub selected: Option<usize>,
    pub editor: Option<RecordEditor>,
    pub dirty: bool,
}

impl Default for RecordsState {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            selected: None,
            editor: None,
            dirty: true,
        }
    }
}

pub struct ModbusState {
    pub slave_id: u8,
    pub format: String,
    pub fc: u8,
    pub addr: String,
    pub quantity: u16,
    pub value: u16,
    pub coil_on: bool,
    pub multi: String,
    pub preview: String,
    pub error: String,
}

impl Default for ModbusState {
    fn default() -> Self {
        Self {
            slave_id: 1,
            format: "rtu".into(),
            fc: 0x03,
            addr: "0".into(),
            quantity: 1,
            value: 0,
            coil_on: false,
            multi: String::new(),
            preview: String::new(),
            error: String::new(),
        }
    }
}

#[derive(Default)]
pub struct ModbusDecodeState {
    pub input: String,
    pub output: String,
}

pub struct ReverseState {
    pub input: String,
    pub output: String,
}

impl Default for ReverseState {
    fn default() -> Self {
        Self {
            input: "01 02 03 04".into(),
            output: String::new(),
        }
    }
}

#[derive(Default)]
pub struct CodecState {
    pub input: String,
    pub output: String,
}

pub struct ToolsState {
    pub page: ToolPage,
    pub disabled: Vec<String>,
    pub crc: CrcState,
    pub checksum: ChecksumState,
    pub convert: ConvertState,
    pub hexfile: HexFileState,
    pub autoreply: AutoReplyState,
    pub records: RecordsState,
    pub modbus: ModbusState,
    pub modbus_decode: ModbusDecodeState,
    pub reverse: ReverseState,
    pub codec: CodecState,
}

impl Default for ToolsState {
    fn default() -> Self {
        Self {
            page: ToolPage::Crc,
            disabled: Vec::new(),
            crc: CrcState::default(),
            checksum: ChecksumState::default(),
            convert: ConvertState::default(),
            hexfile: HexFileState::default(),
            autoreply: AutoReplyState::default(),
            records: RecordsState::default(),
            modbus: ModbusState::default(),
            modbus_decode: ModbusDecodeState::default(),
            reverse: ReverseState::default(),
            codec: CodecState::default(),
        }
    }
}

impl ToolsState {
    pub fn load(&mut self, config: &Config, engine: &AutoReplyEngine) {
        self.autoreply.rules = config
            .get_array("autoreply_rules")
            .into_iter()
            .filter_map(|v| serde_json::from_value::<ReplyRule>(v).ok())
            .collect();
        self.autoreply.enabled = engine.enabled;
        self.autoreply.selected = if self.autoreply.rules.is_empty() {
            None
        } else {
            Some(0)
        };
        self.records.items = PacketRecord::load(config);
        self.records.selected = if self.records.items.is_empty() {
            None
        } else {
            Some(0)
        };
        self.records.dirty = false;
    }
}

/// 工具面板产生的动作：填充发送区 / 立即发送 / 状态提示。
pub enum ToolAction {
    FillSend(String),
    SendNow(String, DataMode),
    Status(String),
}

/// 渲染工具面板；`current_send` 为当前会话发送区内容与模式。
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    tools: &mut ToolsState,
    config: &mut Config,
    engine: &mut AutoReplyEngine,
    encoding: &str,
    current_send: (&str, DataMode),
) -> Vec<ToolAction> {
    let mut actions = Vec::new();
    if tools.records.dirty {
        tools.records.items = PacketRecord::load(config);
        tools.records.dirty = false;
    }

    ui.horizontal(|ui| {
        let mut page = tools.page;
        egui::ComboBox::from_id_salt("tool_selector")
            .width(ui.available_width())
            .selected_text(page.label(lang))
            .show_ui(ui, |ui| {
                for p in ToolPage::ALL {
                    if let Some(id) = p.plugin_id()
                        && tools.disabled.iter().any(|d| d == id)
                    {
                        continue;
                    }
                    if ui.selectable_value(&mut page, p, p.label(lang)).clicked() {
                        tools.page = p;
                    }
                }
            });
    });
    ui.add_space(4.0);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            match tools.page {
                ToolPage::Crc => crc_page(ui, lang, palette, &mut tools.crc, encoding),
                ToolPage::Checksum => {
                    checksum_page(ui, lang, palette, &mut tools.checksum, encoding)
                }
                ToolPage::Convert => convert_page(ui, lang, palette, &mut tools.convert, encoding),
                ToolPage::HexFile => {
                    hexfile_page(ui, lang, palette, &mut tools.hexfile, &mut actions)
                }
                ToolPage::AutoReply => {
                    autoreply_page(ui, lang, palette, &mut tools.autoreply, config, engine)
                }
                ToolPage::Records => records_page(
                    ui,
                    lang,
                    palette,
                    &mut tools.records,
                    config,
                    current_send,
                    &mut actions,
                ),
                ToolPage::ModbusBuild => {
                    modbus_build_page(ui, lang, palette, &mut tools.modbus, &mut actions)
                }
                ToolPage::ModbusDecode => {
                    modbus_decode_page(ui, lang, palette, &mut tools.modbus_decode)
                }
                ToolPage::Reverse => reverse_page(ui, lang, palette, &mut tools.reverse),
                ToolPage::Codec => codec_page(ui, lang, palette, &mut tools.codec),
            }
            ui.add_space(12.0);
        });

    // 报文记录编辑窗口
    record_editor_window(ui.ctx(), lang, palette, tools, config, current_send);
    actions
}

// ==================== CRC ====================

fn crc_page(ui: &mut Ui, lang: Lang, palette: &Palette, state: &mut CrcState, encoding: &str) {
    ui.horizontal_wrapped(|ui| {
        dim_label(ui, tr(lang, "mode"));
        ui.selectable_value(&mut state.hex_mode, false, "ASCII");
        ui.selectable_value(&mut state.hex_mode, true, "HEX");
    });
    ui.add_space(2.0);

    let mut names: Vec<String> = crc::preset_names()
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    names.push(tr(lang, "crc_custom").to_owned());
    let is_custom = state.algo == tr(lang, "crc_custom");
    egui::ComboBox::from_id_salt("crc_algo")
        .width(ui.available_width())
        .selected_text(state.algo.clone())
        .show_ui(ui, |ui| {
            for name in &names {
                ui.selectable_value(&mut state.algo, name.clone(), name);
            }
        });
    if is_custom {
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(palette.panel_alt)
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(tr(lang, "crc_custom_params"))
                        .size(11.5)
                        .strong(),
                );
                egui::Grid::new("crc_custom_grid")
                    .num_columns(2)
                    .spacing([8.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(tr(lang, "crc_width"));
                        let mut width_text = state.width.to_string();
                        egui::ComboBox::from_id_salt("crc_width")
                            .width(90.0)
                            .selected_text(width_text.clone())
                            .show_ui(ui, |ui| {
                                for w in [8u32, 16, 32] {
                                    ui.selectable_value(
                                        &mut width_text,
                                        w.to_string(),
                                        w.to_string(),
                                    );
                                }
                            });
                        if let Ok(w) = width_text.parse() {
                            state.width = w;
                        }
                        ui.end_row();
                        ui.label(tr(lang, "crc_poly"));
                        ui.text_edit_singleline(&mut state.poly);
                        ui.end_row();
                        ui.label(tr(lang, "crc_init"));
                        ui.text_edit_singleline(&mut state.init);
                        ui.end_row();
                        ui.label(tr(lang, "crc_xorout"));
                        ui.text_edit_singleline(&mut state.xorout);
                        ui.end_row();
                        ui.checkbox(&mut state.refin, tr(lang, "crc_refin"));
                        ui.checkbox(&mut state.refout, tr(lang, "crc_refout"));
                        ui.end_row();
                    });
            });
    }

    ui.add_space(4.0);
    ui.add_sized(
        [ui.available_width(), 90.0],
        egui::TextEdit::multiline(&mut state.input)
            .font(egui::TextStyle::Monospace)
            .hint_text(tr(lang, "input_data")),
    );

    let data = util::text_to_bytes(
        &state.input,
        if state.hex_mode { "hex" } else { "ascii" },
        encoding,
    );
    let (value_text, dec_text, bin_text) = match data {
        Err(e) => (format!("ERR: {e}"), String::new(), String::new()),
        Ok(data) => {
            let is_custom = state.algo == tr(lang, "crc_custom");
            if is_custom {
                let width = state.width;
                let poly = util::parse_int(&state.poly).unwrap_or(0) as u32;
                let init = util::parse_int(&state.init).unwrap_or(0) as u32;
                let xorout = util::parse_int(&state.xorout).unwrap_or(0) as u32;
                let value =
                    crc::crc_custom(&data, width, poly, init, state.refin, state.refout, xorout);
                (
                    format!("{:0width$X}", value, width = (width / 4) as usize),
                    format!("DEC: {value}"),
                    format!("BIN: {value:b}"),
                )
            } else {
                match crc::crc_hex(&state.algo, &data) {
                    Ok(hex) => {
                        let value = crc::crc(&state.algo, &data).unwrap_or(0);
                        (hex, format!("DEC: {value}"), format!("BIN: {value:b}"))
                    }
                    Err(e) => (format!("ERR: {e}"), String::new(), String::new()),
                }
            }
        }
    };

    ui.add_space(6.0);
    ui.label(tr(lang, "result"));
    ui.horizontal(|ui| {
        let mut text = value_text;
        ui.add_sized(
            [ui.available_width(), 22.0],
            egui::TextEdit::singleline(&mut text)
                .font(egui::TextStyle::Monospace)
                .interactive(false),
        );
    });
    dim_label(ui, &dec_text);
    dim_label(ui, &bin_text);
}

// ==================== 校验和 ====================

fn checksum_page(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    state: &mut ChecksumState,
    encoding: &str,
) {
    ui.horizontal(|ui| {
        dim_label(ui, "ASCII");
        ui.selectable_value(&mut state.hex_mode, false, "ASCII");
        ui.selectable_value(&mut state.hex_mode, true, "HEX");
    });
    ui.add_sized(
        [ui.available_width(), 90.0],
        egui::TextEdit::multiline(&mut state.input)
            .font(egui::TextStyle::Monospace)
            .hint_text(tr(lang, "input_data")),
    );

    ui.add_space(6.0);
    ui.label(tr(lang, "result"));
    match util::text_to_bytes(
        &state.input,
        if state.hex_mode { "hex" } else { "ascii" },
        encoding,
    ) {
        Ok(data) => {
            let sums = check::all_checksums(&data);
            let rows = [
                ("SUM8", sums.sum8, palette.accent),
                ("SUM16", sums.sum16, palette.accent),
                ("XOR", sums.xor, palette.info),
                ("LRC", sums.lrc, palette.warn),
            ];
            egui::Grid::new("checksum_grid")
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    for (i, (name, value, color)) in rows.iter().enumerate() {
                        ui.label(RichText::new(*name).size(11.0).color(palette.text_dim));
                        ui.label(RichText::new(value).monospace().color(*color).strong());
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
        }
        Err(e) => {
            ui.label(RichText::new(format!("ERR: {e}")).color(palette.err));
        }
    }
}

// ==================== 进制转换 ====================

fn convert_page(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    state: &mut ConvertState,
    encoding: &str,
) {
    ui.label(
        RichText::new(tr(lang, "integer"))
            .size(11.0)
            .color(palette.text_dim),
    );
    ui.horizontal(|ui| {
        ui.add_sized(
            [ui.available_width() - 80.0, 22.0],
            egui::TextEdit::singleline(&mut state.int_text).hint_text("255"),
        );
        egui::ComboBox::from_id_salt("conv_base")
            .width(70.0)
            .selected_text(state.base.clone())
            .show_ui(ui, |ui| {
                for base in ["DEC", "HEX", "BIN", "OCT"] {
                    ui.selectable_value(&mut state.base, base.to_owned(), base);
                }
            });
    });
    let parsed = match state.base.as_str() {
        "HEX" => i64::from_str_radix(state.int_text.trim().trim_start_matches("0x"), 16),
        "BIN" => i64::from_str_radix(state.int_text.trim().trim_start_matches("0b"), 2),
        "OCT" => i64::from_str_radix(state.int_text.trim().trim_start_matches("0o"), 8),
        _ => state.int_text.trim().parse::<i64>(),
    };
    match parsed {
        Ok(value) => {
            dim_label(
                ui,
                &format!(
                    "DEC={}  HEX={}  BIN={}  OCT={}",
                    conv::int_to_base(value, 10),
                    conv::int_to_base(value, 16),
                    conv::int_to_base(value, 2),
                    conv::int_to_base(value, 8)
                ),
            );
        }
        Err(_) => {
            ui.label(
                RichText::new("ERR: invalid integer")
                    .size(11.0)
                    .color(palette.err),
            );
        }
    }

    ui.add_space(6.0);
    super::widgets::hline(ui, palette);
    dim_label(ui, tr(lang, "str_to_hex"));
    ui.text_edit_singleline(&mut state.str_text);
    ui.horizontal(|ui| {
        if ui.button(tr(lang, "str_to_hex")).clicked() {
            state.str_out = match conv::str_to_hex(&state.str_text, encoding) {
                Ok(v) => v,
                Err(e) => format!("ERR: {e}"),
            };
        }
        if ui.button(tr(lang, "hex_to_str")).clicked() {
            state.str_out = match conv::hex_to_str(&state.str_text, encoding) {
                Ok(v) => v,
                Err(e) => format!("ERR: {e}"),
            };
        }
    });
    if !state.str_out.is_empty() {
        ui.label(
            RichText::new(&state.str_out)
                .monospace()
                .size(11.5)
                .color(palette.text),
        );
    }

    ui.add_space(6.0);
    super::widgets::hline(ui, palette);
    dim_label(ui, tr(lang, "swap_endian_btn"));
    ui.text_edit_singleline(&mut state.hex_input);
    if ui.button(tr(lang, "swap_endian_btn")).clicked() {
        state.swap_out = match util::hex_to_bytes(&state.hex_input) {
            Ok(bytes) => util::hex_upper(&conv::swap_endian(&bytes)),
            Err(e) => format!("ERR: {e}"),
        };
    }
    if !state.swap_out.is_empty() {
        ui.label(RichText::new(&state.swap_out).monospace().size(11.5));
    }
}

// ==================== Hex 转文件 ====================

fn hexfile_page(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    state: &mut HexFileState,
    actions: &mut Vec<ToolAction>,
) {
    ui.add_sized(
        [ui.available_width(), 110.0],
        egui::TextEdit::multiline(&mut state.input)
            .font(egui::TextStyle::Monospace)
            .hint_text(tr(lang, "hex_to_file_input")),
    );
    let parsed = util::hex_to_bytes(&state.input);
    if ui
        .add_enabled(!state.input.trim().is_empty(), {
            egui::Button::new(
                RichText::new(tr(lang, "hex_to_file_save")).color(palette.accent_text),
            )
            .fill(palette.primary)
            .min_size(egui::vec2(ui.available_width(), 26.0))
        })
        .clicked()
    {
        match &parsed {
            Ok(data) if !data.is_empty() => {
                if let Some(path) = rfd::FileDialog::new().save_file() {
                    match std::fs::write(&path, data) {
                        Ok(()) => actions.push(ToolAction::Status(format!(
                            "{} bytes -> {}",
                            data.len(),
                            path.display()
                        ))),
                        Err(e) => actions.push(ToolAction::Status(format!("write failed: {e}"))),
                    }
                }
            }
            _ => actions.push(ToolAction::Status(tr(lang, "hex_to_file_empty").to_owned())),
        }
    }

    dim_label(ui, tr(lang, "hex_to_file_preview"));
    match parsed {
        Ok(data) => {
            let preview = &data[..data.len().min(256)];
            let ascii: String = preview
                .iter()
                .map(|&b| {
                    if (32..127).contains(&b) {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            state.preview = format!(
                "{} bytes\n{}\n{}",
                data.len(),
                util::hex_upper(preview),
                ascii
            );
        }
        Err(_) if !state.input.trim().is_empty() => {
            state.preview = tr(lang, "hex_to_file_error").to_owned();
        }
        Err(_) => state.preview.clear(),
    }
    ui.label(
        RichText::new(&state.preview)
            .monospace()
            .size(10.5)
            .color(palette.text_dim),
    );
}

// ==================== 自动回复 ====================

fn autoreply_page(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    state: &mut AutoReplyState,
    config: &mut Config,
    engine: &mut AutoReplyEngine,
) {
    let mut changed = false;
    changed |= ui
        .checkbox(&mut state.enabled, tr(lang, "enable_autoreply"))
        .changed();

    ui.horizontal(|ui| {
        if ui.button(tr(lang, "add")).clicked() {
            state.rules.push(ReplyRule::default());
            state.selected = Some(state.rules.len() - 1);
            changed = true;
        }
        if ui
            .add_enabled(
                state.selected.is_some(),
                egui::Button::new(tr(lang, "delete_selected")),
            )
            .clicked()
            && let Some(idx) = state.selected
            && idx < state.rules.len()
        {
            state.rules.remove(idx);
            state.selected = if state.rules.is_empty() {
                None
            } else {
                Some(idx.min(state.rules.len() - 1))
            };
            changed = true;
        }
    });
    ui.horizontal(|ui| {
        if ui.button(tr(lang, "import_btn")).clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("JSON", &["json"])
                .pick_file()
        {
            match std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|t| serde_json::from_str::<Vec<ReplyRule>>(&t).map_err(|e| e.to_string()))
            {
                Ok(rules) => {
                    state.rules = rules;
                    state.selected = if state.rules.is_empty() {
                        None
                    } else {
                        Some(0)
                    };
                    changed = true;
                }
                Err(e) => state.error = format!("import failed: {e}"),
            }
        }
        if ui.button(tr(lang, "export_btn")).clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("JSON", &["json"])
                .save_file()
            && let Ok(text) = serde_json::to_string_pretty(&state.rules)
            && let Err(e) = std::fs::write(&path, text)
        {
            state.error = format!("export failed: {e}");
        }
    });

    egui::Frame::new()
        .fill(palette.sunken)
        .corner_radius(egui::CornerRadius::same(3))
        .inner_margin(egui::Margin::same(4))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("ar_list")
                .max_height(120.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if state.rules.is_empty() {
                        dim_label(ui, "—");
                    }
                    for idx in 0..state.rules.len() {
                        let rule = &state.rules[idx];
                        let valid = rule.validate().is_ok();
                        let mark = if !valid {
                            "⚠"
                        } else if rule.enabled {
                            "✓"
                        } else {
                            "✗"
                        };
                        let text = format!(
                            "{} [{}] {} → {}",
                            mark, rule.match_type, rule.pattern, rule.reply
                        );
                        let selected = state.selected == Some(idx);
                        let color = if valid { palette.text } else { palette.err };
                        if ui
                            .selectable_label(selected, RichText::new(text).size(11.5).color(color))
                            .clicked()
                        {
                            state.selected = Some(idx);
                        }
                    }
                });
        });

    if let Some(idx) = state.selected {
        if idx < state.rules.len() {
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(palette.panel_alt)
                .corner_radius(egui::CornerRadius::same(4))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    let rule = &mut state.rules[idx];
                    changed |= ui
                        .checkbox(&mut rule.enabled, tr(lang, "ar_enabled_short"))
                        .changed();

                    egui::Grid::new("ar_detail")
                        .num_columns(2)
                        .spacing([8.0, 4.0])
                        .show(ui, |ui| {
                            ui.label(tr(lang, "ar_match_type"));
                            egui::ComboBox::from_id_salt("ar_match")
                                .width(120.0)
                                .selected_text(rule.match_type.clone())
                                .show_ui(ui, |ui| {
                                    for m in MATCH_TYPES {
                                        changed |= ui
                                            .selectable_value(&mut rule.match_type, m.to_owned(), m)
                                            .changed();
                                    }
                                });
                            ui.end_row();

                            ui.label(tr(lang, "ar_reply_mode"));
                            egui::ComboBox::from_id_salt("ar_mode")
                                .width(120.0)
                                .selected_text(rule.reply_mode.clone())
                                .show_ui(ui, |ui| {
                                    for m in ["ascii", "hex"] {
                                        changed |= ui
                                            .selectable_value(&mut rule.reply_mode, m.to_owned(), m)
                                            .changed();
                                    }
                                });
                            ui.end_row();

                            ui.label(tr(lang, "ar_pattern"));
                            changed |= ui.text_edit_singleline(&mut rule.pattern).changed();
                            ui.end_row();

                            ui.label(tr(lang, "ar_reply_content"));
                            changed |= ui.text_edit_singleline(&mut rule.reply).changed();
                            ui.end_row();

                            ui.label(tr(lang, "ar_delay_ms"));
                            changed |= ui
                                .add(egui::DragValue::new(&mut rule.delay_ms).range(0..=999999))
                                .changed();
                            ui.end_row();

                            ui.label(tr(lang, "ar_rate_ms"));
                            changed |= ui
                                .add(
                                    egui::DragValue::new(&mut rule.rate_limit_ms).range(0..=999999),
                                )
                                .changed();
                            ui.end_row();
                        });

                    match rule.validate() {
                        Ok(()) => {
                            state.error.clear();
                        }
                        Err(e) => {
                            state.error = e.clone();
                            ui.label(
                                RichText::new(format!("⚠ {e}"))
                                    .size(11.0)
                                    .color(palette.err),
                            );
                        }
                    }
                });
        }
    } else if state.rules.is_empty() {
        dim_label(ui, tr(lang, "records_empty_hint"));
    }

    if changed {
        tools_apply(config, engine, state);
    }
}

fn tools_apply(config: &mut Config, engine: &mut AutoReplyEngine, state: &mut AutoReplyState) {
    engine.enabled = state.enabled;
    let raw = serde_json::to_value(&state.rules).unwrap_or(serde_json::Value::Array(vec![]));
    config.set("autoreply_rules", raw);
    let valid: Vec<ReplyRule> = state
        .rules
        .iter()
        .filter(|r| r.validate().is_ok())
        .cloned()
        .collect();
    engine.set_rules(valid);
}

// ==================== 报文记录 ====================

fn records_page(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    state: &mut RecordsState,
    config: &mut Config,
    current_send: (&str, DataMode),
    actions: &mut Vec<ToolAction>,
) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .add(
                egui::Button::new(RichText::new("＋").color(palette.accent_text))
                    .fill(palette.primary),
            )
            .on_hover_text(tr(lang, "add"))
            .clicked()
        {
            state.editor = Some(RecordEditor {
                editing_id: None,
                name: String::new(),
                text: current_send.0.to_owned(),
                hex_mode: current_send.1 == DataMode::Hex,
                hint: String::new(),
            });
        }
        let has = state.selected.is_some();
        if ui
            .add_enabled(has, egui::Button::new(tr(lang, "records_edit")))
            .clicked()
            && let Some(rec) = state.selected.and_then(|i| state.items.get(i)).cloned()
        {
            state.editor = Some(RecordEditor {
                editing_id: Some(rec.id.clone()),
                name: rec.name,
                text: rec.text,
                hex_mode: rec.mode == "hex",
                hint: String::new(),
            });
        }
        if ui
            .add_enabled(has, egui::Button::new(tr(lang, "records_fill")))
            .clicked()
            && let Some(rec) = state.selected.and_then(|i| state.items.get(i))
        {
            actions.push(ToolAction::FillSend(rec.text.clone()));
        }
        if ui
            .add_enabled(has, egui::Button::new(tr(lang, "send")))
            .clicked()
            && let Some(rec) = state.selected.and_then(|i| state.items.get(i))
        {
            let mode = if rec.mode == "hex" {
                DataMode::Hex
            } else {
                DataMode::Ascii
            };
            actions.push(ToolAction::SendNow(rec.text.clone(), mode));
        }
        if ui
            .add_enabled(
                has,
                egui::Button::new(RichText::new(tr(lang, "delete")).color(palette.err)),
            )
            .clicked()
            && let Some(rec) = state.selected.and_then(|i| state.items.get(i))
        {
            let id = rec.id.clone();
            PacketRecord::remove(config, &id);
            state.dirty = true;
            state.selected = None;
        }
    });

    egui::Frame::new()
        .fill(palette.sunken)
        .corner_radius(egui::CornerRadius::same(3))
        .inner_margin(egui::Margin::same(4))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("rec_list")
                .auto_shrink([false, false])
                .max_height(320.0)
                .show(ui, |ui| {
                    if state.items.is_empty() {
                        ui.label(
                            RichText::new(tr(lang, "records_empty_hint"))
                                .size(11.0)
                                .color(palette.text_dim),
                        );
                    }
                    for idx in 0..state.items.len() {
                        let rec = &state.items[idx];
                        let preview: String =
                            rec.text.split_whitespace().collect::<Vec<_>>().join(" ");
                        let preview = super::widgets::truncated(&preview, 42);
                        let label =
                            format!("{}\n{} · {}", rec.name, rec.mode.to_uppercase(), preview);
                        let selected = state.selected == Some(idx);
                        let resp = ui.selectable_label(selected, RichText::new(label).size(11.5));
                        if resp.clicked() {
                            state.selected = Some(idx);
                        }
                        if resp.double_clicked() {
                            actions.push(ToolAction::FillSend(rec.text.clone()));
                        }
                    }
                });
        });
    dim_label(ui, tr(lang, "records_list_hint"));
}

fn record_editor_window(
    ctx: &egui::Context,
    lang: Lang,
    palette: &Palette,
    tools: &mut ToolsState,
    config: &mut Config,
    current_send: (&str, DataMode),
) {
    let Some(mut editor) = tools.records.editor.take() else {
        return;
    };
    let mut open = true;
    let mut close_after_save = false;
    egui::Window::new(if editor.editing_id.is_some() {
        tr(lang, "records_edit_title")
    } else {
        tr(lang, "records_add_title")
    })
    .collapsible(false)
    .resizable(true)
    .default_size([460.0, 380.0])
    .open(&mut open)
    .show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.label(tr(lang, "records_name"));
            ui.add_sized(
                [ui.available_width() - 60.0, 22.0],
                egui::TextEdit::singleline(&mut editor.name)
                    .hint_text(tr(lang, "record_name_placeholder")),
            );
        });
        ui.horizontal(|ui| {
            ui.label(tr(lang, "records_mode"));
            egui::ComboBox::from_id_salt("rec_editor_mode")
                .width(90.0)
                .selected_text(if editor.hex_mode { "hex" } else { "ascii" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut editor.hex_mode, false, "ascii");
                    ui.selectable_value(&mut editor.hex_mode, true, "hex");
                });
        });
        ui.horizontal(|ui| {
            ui.label(tr(lang, "records_content"));
            if ui.button(tr(lang, "records_fetch_send")).clicked() {
                if current_send.0.trim().is_empty() {
                    editor.hint = tr(lang, "records_no_content").to_owned();
                } else {
                    editor.text = current_send.0.to_owned();
                    editor.hex_mode = current_send.1 == DataMode::Hex;
                    if editor.name.trim().is_empty() {
                        editor.name = PacketRecord::suggest_name(&editor.text);
                    }
                    editor.hint = tr(lang, "records_fetched").to_owned();
                }
            }
        });
        ui.add_sized(
            [ui.available_width(), 180.0],
            egui::TextEdit::multiline(&mut editor.text).font(egui::TextStyle::Monospace),
        );
        if !editor.hint.is_empty() {
            dim_label(ui, &editor.hint);
        }
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, palette, tr(lang, "save_btn")).clicked() {
                    let mode = if editor.hex_mode { "hex" } else { "ascii" };
                    if editor.text.trim().is_empty() {
                        editor.hint = tr(lang, "records_content_required").to_owned();
                    } else if let Some(id) = &editor.editing_id {
                        PacketRecord::update(config, id, &editor.name, &editor.text, mode);
                        close_after_save = true;
                    } else {
                        PacketRecord::add(config, &editor.name, &editor.text, mode);
                        close_after_save = true;
                    }
                }
                if ui.button(tr(lang, "cancel")).clicked() {
                    close_after_save = true;
                    editor.editing_id = Some("__cancel__".into());
                }
            });
        });
    });
    if !close_after_save {
        tools.records.editor = Some(editor);
    } else {
        tools.records.dirty = true;
    }
    if !open {
        tools.records.editor = None;
    }
}

// ==================== Modbus 报文构造 ====================

fn modbus_build_page(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    state: &mut ModbusState,
    actions: &mut Vec<ToolAction>,
) {
    ui.horizontal(|ui| {
        ui.label(tr(lang, "mb_slave_id"));
        ui.add(
            egui::DragValue::new(&mut state.slave_id)
                .range(1..=247)
                .speed(1),
        );
        ui.separator();
        ui.label(tr(lang, "mb_format"));
        egui::ComboBox::from_id_salt("mb_fmt")
            .width(70.0)
            .selected_text(state.format.to_uppercase())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut state.format, "rtu".into(), "RTU");
                ui.selectable_value(&mut state.format, "tcp".into(), "TCP");
            });
    });

    let functions: [(u8, String); 8] = [
        (0x01, format!("0x01 {}", tr(lang, "mb_read_coils"))),
        (0x02, format!("0x02 {}", tr(lang, "mb_read_discrete"))),
        (0x03, format!("0x03 {}", tr(lang, "mb_read_holding"))),
        (0x04, format!("0x04 {}", tr(lang, "mb_read_input"))),
        (0x05, format!("0x05 {}", tr(lang, "mb_write_single_coil"))),
        (0x06, format!("0x06 {}", tr(lang, "mb_write_holding"))),
        (0x0F, format!("0x0F {}", tr(lang, "mb_write_coils"))),
        (0x10, format!("0x10 {}", tr(lang, "mb_write_multi_holding"))),
    ];
    ui.horizontal(|ui| {
        ui.label(tr(lang, "function"));
        let current = functions
            .iter()
            .find(|f| f.0 == state.fc)
            .map(|f| f.1.clone())
            .unwrap_or_else(|| "0x03".to_owned());
        egui::ComboBox::from_id_salt("mb_fc")
            .width(ui.available_width())
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (code, label) in &functions {
                    ui.selectable_value(&mut state.fc, *code, label);
                }
            });
    });

    ui.horizontal(|ui| {
        ui.label(tr(lang, "address"));
        ui.add_sized(
            [100.0, 22.0],
            egui::TextEdit::singleline(&mut state.addr).hint_text("0 / 0x10"),
        );
    });

    if matches!(state.fc, 0x01..=0x04) {
        ui.horizontal(|ui| {
            ui.label(tr(lang, "mb_reg_count"));
            ui.add(egui::DragValue::new(&mut state.quantity).range(1..=2000));
        });
    }
    if matches!(state.fc, 0x05 | 0x06) {
        ui.horizontal(|ui| {
            ui.label(tr(lang, "mb_set_value"));
            ui.add(egui::DragValue::new(&mut state.value).range(0..=65535));
        });
    }
    if state.fc == 0x05 {
        ui.checkbox(
            &mut state.coil_on,
            format!("{} ON", tr(lang, "mb_write_coils")),
        );
    }
    if matches!(state.fc, 0x0F | 0x10) {
        ui.label(tr(lang, "mb_write_values"));
        ui.add_sized(
            [ui.available_width(), 22.0],
            egui::TextEdit::singleline(&mut state.multi).hint_text("1,2,3 或 0x01 0x02"),
        );
    }

    let build_clicked = ui
        .horizontal(|ui| {
            let mut clicked = false;
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(tr(lang, "mb_build_frame")).color(palette.accent_text),
                    )
                    .fill(palette.primary),
                )
                .clicked()
            {
                clicked = true;
            }
            if ui.button(tr(lang, "mb_fill_tx")).clicked()
                && !state.preview.is_empty()
                && state.error.is_empty()
            {
                actions.push(ToolAction::FillSend(state.preview.clone()));
            }
            clicked
        })
        .inner;

    if build_clicked {
        let addr = util::parse_int(&state.addr).ok().map(|v| v as u16);
        let multi: Vec<u16> = state
            .multi
            .split([',', ' ', ';'])
            .filter(|p| !p.trim().is_empty())
            .filter_map(|p| util::parse_int(p).ok().map(|v| v as u16))
            .collect();
        match addr {
            None => {
                state.error = "invalid address".into();
                state.preview.clear();
            }
            Some(addr) => match modbus::build_pdu_for_fc(
                state.fc,
                addr,
                state.quantity,
                state.value,
                state.coil_on,
                &multi,
            ) {
                Ok(pdu) => {
                    let frame = if state.format == "tcp" {
                        modbus::build_tcp_request(state.slave_id, state.fc, &pdu, 1)
                    } else {
                        modbus::build_rtu_request(state.slave_id, state.fc, &pdu)
                    };
                    state.preview = util::hex_upper(&frame);
                    state.error.clear();
                }
                Err(e) => {
                    state.error = e;
                    state.preview.clear();
                }
            },
        }
    }

    dim_label(ui, tr(lang, "mb_frame_preview"));
    ui.add(
        egui::TextEdit::singleline(&mut state.preview.clone())
            .font(egui::TextStyle::Monospace)
            .interactive(false)
            .hint_text("01 03 00 00 00 01 84 0A"),
    );
    if !state.error.is_empty() {
        ui.label(RichText::new(&state.error).size(11.0).color(palette.err));
    }
}

fn modbus_decode_page(ui: &mut Ui, lang: Lang, palette: &Palette, state: &mut ModbusDecodeState) {
    ui.add_sized(
        [ui.available_width(), 90.0],
        egui::TextEdit::multiline(&mut state.input)
            .font(egui::TextStyle::Monospace)
            .hint_text("01 03 00 00 00 01 84 0A"),
    );
    if ui.button(tr(lang, "mb_build_frame")).clicked() {
        state.output = decode_frame(&state.input, lang);
    }
    if !state.output.is_empty() {
        ui.label(
            RichText::new(&state.output)
                .monospace()
                .size(11.0)
                .color(palette.text),
        );
    }
}

fn decode_frame(text: &str, lang: Lang) -> String {
    let Ok(bytes) = util::hex_to_bytes(text) else {
        return "ERR: invalid hex".into();
    };
    if bytes.len() < 4 {
        return "ERR: frame too short".into();
    }
    // 先尝试 TCP（MBAP 校验：协议号 0 且长度匹配）
    let tcp = modbus::tcp_frame_length(&bytes);
    let frame = if tcp > 0 && tcp == bytes.len() {
        modbus::parse_tcp_frame(&bytes)
    } else {
        modbus::parse_rtu_frame(&bytes)
    };
    let Some(frame) = frame else {
        return "ERR: cannot parse frame (length or CRC mismatch)".into();
    };
    let mut out = String::new();
    if let Some(txn) = frame.txn_id {
        out.push_str(&format!("TCP  txn={txn}  unit={}\n", frame.unit_id));
    } else {
        out.push_str(&format!("RTU  slave={}\n", frame.unit_id));
    }
    out.push_str(&format!(
        "FC=0x{:02X}  {}  len={}\n",
        frame.func_code,
        tr(lang, "modbus"),
        frame.raw.len()
    ));
    if frame.is_exception {
        out.push_str(&format!(
            "{}\n",
            modbus::exception_text(frame.exc_code, lang == Lang::Zh)
        ));
    } else if matches!(frame.func_code, 0x03 | 0x04) && !frame.data.is_empty() {
        let values = modbus::parse_read_response(&frame.data, frame.func_code);
        for (i, v) in values.iter().enumerate() {
            out.push_str(&format!("[{i}] 0x{v:04X}  {v}\n"));
        }
    } else {
        out.push_str(&format!("data: {}\n", util::hex_upper(&frame.data)));
    }
    out
}

// ==================== 字节反转 / 编解码 ====================

fn reverse_page(ui: &mut Ui, lang: Lang, palette: &Palette, state: &mut ReverseState) {
    ui.label(tr(lang, "hex_to_file_input"));
    ui.text_edit_singleline(&mut state.input);
    ui.horizontal(|ui| {
        if ui.button("字节反转").clicked() {
            state.output = match util::hex_to_bytes(&state.input) {
                Ok(mut b) => {
                    b.reverse();
                    util::hex_upper(&b)
                }
                Err(e) => format!("ERR: {e}"),
            };
        }
        if ui.button("16位字节序交换").clicked() {
            state.output = match util::hex_to_bytes(&state.input) {
                Ok(b) => util::hex_upper(&conv::swap_endian(&b)),
                Err(e) => format!("ERR: {e}"),
            };
        }
        if ui.button("位反转").clicked() {
            state.output = match util::hex_to_bytes(&state.input) {
                Ok(b) => {
                    let flipped: Vec<u8> = b.iter().map(|x| x.reverse_bits()).collect();
                    util::hex_upper(&flipped)
                }
                Err(e) => format!("ERR: {e}"),
            };
        }
    });
    ui.add(
        egui::TextEdit::multiline(&mut state.output.clone())
            .font(egui::TextStyle::Monospace)
            .interactive(false)
            .desired_width(f32::INFINITY),
    );
    dim_label(ui, &state.output);
    let _ = palette;
}

fn codec_page(ui: &mut Ui, lang: Lang, palette: &Palette, state: &mut CodecState) {
    ui.add_sized(
        [ui.available_width(), 90.0],
        egui::TextEdit::multiline(&mut state.input).font(egui::TextStyle::Monospace),
    );
    ui.horizontal_wrapped(|ui| {
        if ui.button("Base64 编码").clicked() {
            state.output = base64::engine::general_purpose::STANDARD.encode(state.input.as_bytes());
        }
        if ui.button("Base64 解码").clicked() {
            state.output =
                match base64::engine::general_purpose::STANDARD.decode(state.input.trim()) {
                    Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                    Err(e) => format!("ERR: {e}"),
                };
        }
        if ui.button("URL 编码").clicked() {
            state.output = utf8_percent_encode(&state.input, NON_ALPHANUMERIC).to_string();
        }
        if ui.button("URL 解码").clicked() {
            state.output = percent_decode_str(&state.input)
                .decode_utf8_lossy()
                .into_owned();
        }
        if ui.button("JSON 美化").clicked() {
            state.output = match serde_json::from_str::<serde_json::Value>(&state.input) {
                Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_default(),
                Err(e) => format!("ERR: {e}"),
            };
        }
        if ui.button("JSON 压缩").clicked() {
            state.output = match serde_json::from_str::<serde_json::Value>(&state.input) {
                Ok(v) => serde_json::to_string(&v).unwrap_or_default(),
                Err(e) => format!("ERR: {e}"),
            };
        }
    });
    dim_label(ui, tr(lang, "description"));
    egui::Frame::new()
        .fill(palette.sunken)
        .corner_radius(egui::CornerRadius::same(3))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.add_sized(
                [ui.available_width(), 120.0],
                egui::TextEdit::multiline(&mut state.output)
                    .font(egui::TextStyle::Monospace)
                    .interactive(false),
            );
        });
}
