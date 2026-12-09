//! 对话框：新建/重命名会话、设置、日志导出、插件管理、确认与提示。

use std::path::PathBuf;

use egui::RichText;

use crate::i18n::{Lang, tr};
use crate::logs::{Direction, LogRecord, LogStore};
use crate::model::ChannelKind;
use crate::theme::Palette;

use super::state::SessionState;

#[derive(Clone, Default)]
pub struct NewSessionState {
    pub kind: Option<ChannelKind>,
    pub name: String,
}

#[derive(Clone, Default)]
pub struct RenameState {
    pub session: usize,
    pub name: String,
}

#[derive(Clone)]
pub struct SettingsState {
    pub language: String,
    pub theme: String,
    pub encoding: String,
    pub telemetry: bool,
    pub telemetry_summary: String,
    pub stats_visible: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Txt,
    Csv,
    Hex,
}

pub struct ExportState {
    pub session_name: String,
    pub format: ExportFormat,
    pub include_tx: bool,
    pub include_rx: bool,
    pub include_ts: bool,
    pub include_dir: bool,
    pub use_time: bool,
    pub from: String,
    pub to: String,
    pub preview: String,
    records: Vec<LogRecord>,
}

impl ExportState {
    pub fn new(session: &SessionState) -> Self {
        Self {
            session_name: session.session.name.clone(),
            format: ExportFormat::Txt,
            include_tx: true,
            include_rx: true,
            include_ts: true,
            include_dir: true,
            use_time: false,
            from: String::new(),
            to: String::new(),
            preview: String::new(),
            records: session.log.all().iter().cloned().collect(),
        }
    }

    fn filtered(&self) -> Vec<&LogRecord> {
        self.records
            .iter()
            .filter(|r| match r.direction {
                Direction::Tx => self.include_tx,
                Direction::Rx => self.include_rx,
                Direction::Sys => false,
            })
            .collect()
    }

    pub fn build_text(&self) -> String {
        let recs = self.filtered();
        let store = LogStore::new(self.records.len().max(1));
        match self.format {
            ExportFormat::Txt => store.to_txt(&recs, self.include_ts, self.include_dir),
            ExportFormat::Csv => store.to_csv(&recs, self.include_ts, self.include_dir),
            ExportFormat::Hex => store.to_hex(&recs),
        }
    }

    pub fn suffix(&self) -> &'static str {
        match self.format {
            ExportFormat::Txt => "txt",
            ExportFormat::Csv => "csv",
            ExportFormat::Hex => "hex",
        }
    }

    pub fn refresh_preview(&mut self) {
        let text = self.build_text();
        let mut lines: Vec<&str> = text.lines().take(50).collect();
        let total = text.lines().count();
        let out = if total > 50 {
            format!("{}\n... ({} more lines)", lines.join("\n"), total - 50)
        } else {
            let _ = &mut lines;
            text
        };
        self.preview = out;
    }
}

pub struct PluginsState {
    pub disabled: Vec<String>,
}

#[derive(Clone)]
pub struct ConfirmState {
    pub title: String,
    pub text: String,
    pub action: ConfirmAction,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConfirmAction {
    DeleteSession(usize),
    ClearTelemetry,
}

/// 对话框渲染结果。
pub enum Outcome {
    None,
    Close,
    CreateSession(ChannelKind, String),
    Rename(usize, String),
    ApplySettings(SettingsState),
    ApplyPlugins(Vec<String>),
    Export(ExportState),
    Confirm(ConfirmAction),
    ImportConfig,
    ExportConfig,
}

pub fn new_session_window(
    ctx: &egui::Context,
    lang: Lang,
    palette: &Palette,
    state: &mut NewSessionState,
) -> Outcome {
    let mut outcome = Outcome::None;
    let mut open = true;
    egui::Window::new(tr(lang, "new_session_title"))
        .collapsible(false)
        .resizable(false)
        .default_width(340.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            let kind = state.kind.get_or_insert(ChannelKind::Serial);
            ui.horizontal(|ui| {
                ui.label(tr(lang, "type"));
                egui::ComboBox::from_id_salt("new_kind")
                    .width(180.0)
                    .selected_text(tr(lang, kind.label_key()))
                    .show_ui(ui, |ui| {
                        for k in ChannelKind::ALL {
                            ui.selectable_value(kind, k, tr(lang, k.label_key()));
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label(tr(lang, "name"));
                ui.add_sized(
                    [190.0, 22.0],
                    egui::TextEdit::singleline(&mut state.name)
                        .hint_text(tr(lang, "name_placeholder")),
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(tr(lang, "create")).color(palette.accent_text),
                            )
                            .fill(palette.primary),
                        )
                        .clicked()
                    {
                        let name = if state.name.trim().is_empty() {
                            tr(lang, kind.label_key()).to_owned()
                        } else {
                            state.name.trim().to_owned()
                        };
                        outcome = Outcome::CreateSession(*kind, name);
                    }
                    if ui.button(tr(lang, "cancel")).clicked() {
                        outcome = Outcome::Close;
                    }
                });
            });
        });
    if outcome_is_none(&outcome) && !open {
        return Outcome::Close;
    }
    outcome
}

fn outcome_is_none(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::None)
}

pub fn rename_window(
    ctx: &egui::Context,
    lang: Lang,
    palette: &Palette,
    state: &mut RenameState,
) -> Outcome {
    let mut outcome = Outcome::None;
    let mut open = true;
    egui::Window::new(tr(lang, "rename_title"))
        .collapsible(false)
        .resizable(false)
        .default_width(320.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(tr(lang, "name_label"));
                ui.add_sized([200.0, 22.0], egui::TextEdit::singleline(&mut state.name));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(tr(lang, "ok")).color(palette.accent_text),
                            )
                            .fill(palette.primary),
                        )
                        .clicked()
                    {
                        outcome = Outcome::Rename(state.session, state.name.trim().to_owned());
                    }
                    if ui.button(tr(lang, "cancel")).clicked() {
                        outcome = Outcome::Close;
                    }
                });
            });
        });
    if matches!(outcome, Outcome::None) && !open {
        return Outcome::Close;
    }
    outcome
}

pub fn settings_window(
    ctx: &egui::Context,
    lang: Lang,
    palette: &Palette,
    state: &mut SettingsState,
) -> Outcome {
    let mut outcome = Outcome::None;
    let mut open = true;
    egui::Window::new(tr(lang, "settings"))
        .collapsible(false)
        .resizable(false)
        .default_width(520.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            egui::Grid::new("settings_grid")
                .num_columns(2)
                .spacing([24.0, 10.0])
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tr(lang, "settings_appearance")).strong());
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "language"));
                            egui::ComboBox::from_id_salt("set_lang")
                                .width(100.0)
                                .selected_text(if state.language == "zh" {
                                    "中文"
                                } else {
                                    "English"
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut state.language, "zh".into(), "中文");
                                    ui.selectable_value(
                                        &mut state.language,
                                        "en".into(),
                                        "English",
                                    );
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "theme"));
                            egui::ComboBox::from_id_salt("set_theme")
                                .width(100.0)
                                .selected_text(tr(lang, &state.theme))
                                .show_ui(ui, |ui| {
                                    for t in ["dark", "light", "system"] {
                                        ui.selectable_value(
                                            &mut state.theme,
                                            t.into(),
                                            tr(lang, t),
                                        );
                                    }
                                });
                        });
                        ui.label(
                            RichText::new(tr(lang, "theme_hint"))
                                .size(10.5)
                                .color(palette.text_dim),
                        );
                    });
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tr(lang, "settings_general")).strong());
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "default_encoding"));
                            egui::ComboBox::from_id_salt("set_enc")
                                .width(100.0)
                                .selected_text(state.encoding.clone())
                                .show_ui(ui, |ui| {
                                    for e in ["utf-8", "gbk", "ascii"] {
                                        ui.selectable_value(&mut state.encoding, e.into(), e);
                                    }
                                });
                        });
                        ui.label(RichText::new(tr(lang, "settings_privacy")).strong());
                        ui.checkbox(&mut state.telemetry, tr(lang, "telemetry"));
                        ui.label(
                            RichText::new(tr(lang, "telemetry_hint"))
                                .size(10.5)
                                .color(palette.text_dim),
                        );
                        ui.horizontal(|ui| {
                            if ui.button(tr(lang, "telemetry_view")).clicked() {
                                state.stats_visible = true;
                            }
                            if ui.button(tr(lang, "telemetry_clear")).clicked() {
                                outcome = Outcome::Confirm(ConfirmAction::ClearTelemetry);
                            }
                        });
                    });
                    ui.end_row();
                });

            if state.stats_visible && !state.telemetry_summary.is_empty() {
                egui::Frame::new()
                    .fill(palette.sunken)
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut state.telemetry_summary.clone())
                                .font(egui::TextStyle::Monospace)
                                .desired_rows(6)
                                .interactive(false),
                        );
                    });
            }

            ui.add_space(6.0);
            super::widgets::hline(ui, palette);
            ui.horizontal(|ui| {
                if ui.button(tr(lang, "import_config")).clicked() {
                    outcome = Outcome::ImportConfig;
                }
                if ui.button(tr(lang, "export_config")).clicked() {
                    outcome = Outcome::ExportConfig;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(tr(lang, "ok")).color(palette.accent_text),
                            )
                            .fill(palette.primary),
                        )
                        .clicked()
                    {
                        outcome = Outcome::ApplySettings(state.clone());
                    }
                    if ui.button(tr(lang, "cancel")).clicked() {
                        outcome = Outcome::Close;
                    }
                });
            });
        });
    if matches!(outcome, Outcome::None) && !open {
        return Outcome::Close;
    }
    outcome
}

pub fn export_window(
    ctx: &egui::Context,
    lang: Lang,
    palette: &Palette,
    state: &mut ExportState,
) -> Outcome {
    let mut outcome = Outcome::None;
    let mut open = true;
    let mut dirty = false;
    egui::Window::new(tr(lang, "export_log"))
        .collapsible(false)
        .resizable(true)
        .default_size([580.0, 520.0])
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(tr(lang, "export_format"));
                dirty |= ui
                    .selectable_value(&mut state.format, ExportFormat::Txt, "TXT")
                    .clicked();
                dirty |= ui
                    .selectable_value(&mut state.format, ExportFormat::Csv, "CSV")
                    .clicked();
                dirty |= ui
                    .selectable_value(&mut state.format, ExportFormat::Hex, tr(lang, "export_hex"))
                    .clicked();
            });
            ui.horizontal(|ui| {
                dirty |= ui
                    .checkbox(&mut state.include_tx, tr(lang, "export_dir_tx"))
                    .changed();
                dirty |= ui
                    .checkbox(&mut state.include_rx, tr(lang, "export_dir_rx"))
                    .changed();
                let hex = state.format == ExportFormat::Hex;
                ui.add_enabled_ui(!hex, |ui| {
                    dirty |= ui
                        .checkbox(&mut state.include_ts, tr(lang, "export_include_ts"))
                        .changed();
                    dirty |= ui
                        .checkbox(&mut state.include_dir, tr(lang, "export_include_dir"))
                        .changed();
                });
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{}: {} records",
                        tr(lang, "export_preview"),
                        state.records_len()
                    ))
                    .size(11.0)
                    .color(palette.text_dim),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr(lang, "export_btn")).clicked() {
                        outcome = Outcome::Export(state_clone_for_export(state));
                    }
                });
            });
            ui.add_sized(
                [ui.available_width(), 360.0],
                egui::TextEdit::multiline(&mut state.preview)
                    .font(egui::TextStyle::Monospace)
                    .interactive(false),
            );
        });
    if dirty {
        state.refresh_preview();
    }
    if matches!(outcome, Outcome::None) && !open {
        return Outcome::Close;
    }
    outcome
}

fn state_clone_for_export(state: &ExportState) -> ExportState {
    ExportState {
        session_name: state.session_name.clone(),
        format: state.format,
        include_tx: state.include_tx,
        include_rx: state.include_rx,
        include_ts: state.include_ts,
        include_dir: state.include_dir,
        use_time: state.use_time,
        from: state.from.clone(),
        to: state.to.clone(),
        preview: state.preview.clone(),
        records: state.records.clone(),
    }
}

impl ExportState {
    pub fn records_len(&self) -> usize {
        self.records.len()
    }
}

pub fn plugins_window(
    ctx: &egui::Context,
    lang: Lang,
    palette: &Palette,
    state: &mut PluginsState,
) -> Outcome {
    let mut outcome = Outcome::None;
    let mut open = true;
    egui::Window::new(tr(lang, "plugin_manager"))
        .collapsible(false)
        .resizable(false)
        .default_width(560.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            ui.label(
                RichText::new(tr(lang, "plugins_loaded_hint"))
                    .size(11.0)
                    .color(palette.text_dim),
            );
            ui.add_space(4.0);
            egui::Grid::new("plugin_grid")
                .num_columns(3)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    ui.label(RichText::new(tr(lang, "col_enabled")).size(11.0));
                    ui.label(RichText::new(tr(lang, "name")).size(11.0));
                    ui.label(RichText::new(tr(lang, "status")).size(11.0));
                    ui.end_row();
                    for (id, name, version) in [
                        ("reverse", "字节反转", "1.0"),
                        ("codec_tool", "编解码工具", "1.0"),
                    ] {
                        let mut enabled = !state.disabled.iter().any(|d| d == id);
                        if ui.checkbox(&mut enabled, "").changed() {
                            if enabled {
                                state.disabled.retain(|d| d != id);
                            } else if !state.disabled.iter().any(|d| d == id) {
                                state.disabled.push(id.to_owned());
                            }
                        }
                        ui.label(format!("{name}  v{version}"));
                        ui.label(
                            RichText::new(if enabled {
                                tr(lang, "enabled")
                            } else {
                                tr(lang, "error_or_disabled")
                            })
                            .size(11.0)
                            .color(if enabled {
                                palette.ok
                            } else {
                                palette.err
                            }),
                        );
                        ui.end_row();
                    }
                });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(tr(lang, "ok")).color(palette.accent_text),
                            )
                            .fill(palette.primary),
                        )
                        .clicked()
                    {
                        outcome = Outcome::ApplyPlugins(state.disabled.clone());
                    }
                    if ui.button(tr(lang, "cancel")).clicked() {
                        outcome = Outcome::Close;
                    }
                });
            });
        });
    if matches!(outcome, Outcome::None) && !open {
        return Outcome::Close;
    }
    outcome
}

pub fn confirm_window(
    ctx: &egui::Context,
    lang: Lang,
    palette: &Palette,
    state: &mut ConfirmState,
) -> Outcome {
    let mut outcome = Outcome::None;
    let mut open = true;
    egui::Window::new(state.title.clone())
        .collapsible(false)
        .resizable(false)
        .default_width(380.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            ui.label(&state.text);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new(
                            RichText::new(tr(lang, "delete")).color(palette.err),
                        ))
                        .clicked()
                    {
                        outcome = Outcome::Confirm(state.action);
                    }
                    if ui.button(tr(lang, "cancel")).clicked() {
                        outcome = Outcome::Close;
                    }
                });
            });
        });
    if matches!(outcome, Outcome::None) && !open {
        return Outcome::Close;
    }
    outcome
}

/// 保存导出文件；返回结果描述。
pub fn save_export(state: &ExportState) -> Result<String, String> {
    let path: Option<PathBuf> = rfd::FileDialog::new()
        .set_file_name(format!("log.{}", state.suffix()))
        .add_filter(state.suffix(), &[state.suffix()])
        .save_file();
    let Some(path) = path else {
        return Err(String::new());
    };
    std::fs::write(&path, state.build_text()).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}
