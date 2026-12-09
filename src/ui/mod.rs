//! 主窗口与整体布局（对应 Python 版 main_window.py）。

mod config_form;
mod dialogs;
mod mqtt_panel;
mod params;
mod send_recv;
mod state;
mod telemetry;
mod tools_panel;
mod widgets;

use std::time::{Duration, Instant};

use egui::{RichText, Ui};

use crate::autoreply::AutoReplyEngine;
use crate::config::Config;
use crate::i18n::{Lang, tf, tr};
use crate::model::{ChannelKind, ChannelStatus, Session};
use crate::theme::{self, Palette, ThemeMode};

use dialogs::{ConfirmAction, Outcome};
use state::{DataMode, SessionState};
use telemetry::Telemetry;
use tools_panel::{ToolAction, ToolsState};

/// 跨面板动作：闭包外统一处理，避免借用冲突。
pub enum Action {
    ToggleSession(usize),
    SelectSession(usize),
    NewSession,
    RenameSession(usize),
    DeleteSession(usize),
    OpenExport,
    OpenSettings,
    OpenPlugins,
    NewRecord { text: String, mode: DataMode },
    FillSend(String, Option<DataMode>),
    SendNow(String, DataMode),
    Status(String),
}

enum Dialog {
    None,
    New(dialogs::NewSessionState),
    Rename(dialogs::RenameState),
    Settings(dialogs::SettingsState),
    Export(dialogs::ExportState),
    Plugins(dialogs::PluginsState),
    Confirm(dialogs::ConfirmState),
}

pub struct App {
    config: Config,
    lang: Lang,
    theme_mode: ThemeMode,
    palette: Palette,
    encoding: String,

    sessions: Vec<SessionState>,
    selected: Option<usize>,
    autoreply: AutoReplyEngine,
    tools: ToolsState,
    telemetry: Telemetry,

    dialog: Dialog,
    status: String,
    status_until: Option<Instant>,
    show_tools: bool,

    ports: Vec<String>,
    ports_at: Instant,
    theme_check_at: Instant,
}

impl App {
    pub fn new(config: Config, lang: Lang, theme_mode: ThemeMode, palette: Palette) -> Self {
        let mut autoreply = AutoReplyEngine::new();
        autoreply.load_config(&config.get_array("autoreply_rules"));
        let mut tools = ToolsState::default();
        tools.load(&config, &autoreply);
        let sessions: Vec<SessionState> = config
            .sessions()
            .into_iter()
            .map(|s| SessionState::new(s, &config))
            .collect();
        let selected = if sessions.is_empty() { None } else { Some(0) };
        let encoding = config.get_str("default_encoding", "utf-8");
        let mut telemetry = Telemetry::load();
        telemetry.record(&config, "app_launch", 1);
        telemetry.record(&config, "plugin_loaded", 2);

        Self {
            config,
            lang,
            theme_mode,
            palette,
            encoding,
            sessions,
            selected,
            autoreply,
            tools,
            telemetry,
            dialog: Dialog::None,
            status: String::new(),
            status_until: None,
            show_tools: true,
            ports: crate::channel::serial::list_ports()
                .into_iter()
                .map(|(n, _)| n)
                .collect(),
            ports_at: Instant::now(),
            theme_check_at: Instant::now(),
        }
    }

    pub fn refresh_theme(&mut self, ctx: &egui::Context) {
        self.palette = Palette::for_mode(self.theme_mode);
        theme::apply_style(ctx, &self.palette);
    }

    fn set_status(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.status_until = Some(Instant::now() + Duration::from_secs(5));
    }

    fn selected_index(&self) -> Option<usize> {
        self.selected.filter(|&i| i < self.sessions.len())
    }

    // ================= 事件轮询 =================

    fn poll_sessions(&mut self) {
        let encoding = self.encoding.clone();
        for session in &mut self.sessions {
            session.poll_events(&mut self.autoreply, self.lang, &encoding);
            session.tick(&encoding);
        }
    }

    fn has_active_work(&self) -> bool {
        self.sessions.iter().any(|s| {
            s.channel.is_some()
                || s.timer_running
                || s.file.sending
                || !s.delayed_replies.is_empty()
        })
    }

    // ================= 动作处理 =================

    fn handle_actions(&mut self, actions: Vec<Action>, ctx: &egui::Context) {
        for action in actions {
            match action {
                Action::SelectSession(idx) => self.selected = Some(idx),
                Action::ToggleSession(idx) => self.toggle_session(idx),
                Action::NewSession => {
                    self.dialog = Dialog::New(dialogs::NewSessionState {
                        kind: Some(ChannelKind::Serial),
                        name: String::new(),
                    });
                }
                Action::RenameSession(idx) => {
                    if let Some(s) = self.sessions.get(idx) {
                        self.dialog = Dialog::Rename(dialogs::RenameState {
                            session: idx,
                            name: s.session.name.clone(),
                        });
                    }
                }
                Action::DeleteSession(idx) => {
                    if let Some(s) = self.sessions.get(idx) {
                        let text = tf(self.lang, "delete_confirm", &[s.session.name.as_str()]);
                        self.dialog = Dialog::Confirm(dialogs::ConfirmState {
                            title: tr(self.lang, "delete_title").to_owned(),
                            text,
                            action: ConfirmAction::DeleteSession(idx),
                        });
                    }
                }
                Action::OpenExport => {
                    if let Some(idx) = self.selected_index() {
                        let mut state = dialogs::ExportState::new(&self.sessions[idx]);
                        state.refresh_preview();
                        self.dialog = Dialog::Export(state);
                    }
                }
                Action::OpenSettings => {
                    self.dialog = Dialog::Settings(dialogs::SettingsState {
                        language: self.lang.code().to_owned(),
                        theme: self.theme_mode.code().to_owned(),
                        encoding: self.encoding.clone(),
                        telemetry: self.config.get_bool("telemetry", false),
                        telemetry_summary: self.telemetry.summary(),
                        stats_visible: false,
                    });
                }
                Action::OpenPlugins => {
                    let disabled = self
                        .config
                        .get_array("disabled_plugins")
                        .into_iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_owned()))
                        .collect();
                    self.dialog = Dialog::Plugins(dialogs::PluginsState { disabled });
                }
                Action::NewRecord { text, mode } => {
                    let rec =
                        crate::records::PacketRecord::add(&mut self.config, "", &text, mode.code());
                    if let Some(rec) = rec {
                        self.tools.records.dirty = true;
                        let msg = tf(self.lang, "records_saved", &[rec.name.as_str()]);
                        self.set_status(msg);
                    }
                }
                Action::FillSend(text, mode) => {
                    if let Some(idx) = self.selected_index() {
                        self.sessions[idx].set_send_text(&text, mode);
                    }
                }
                Action::SendNow(text, mode) => {
                    let result = if let Some(idx) = self.selected_index() {
                        let session = &mut self.sessions[idx];
                        session.set_send_text(&text, Some(mode));
                        session.send_current(&self.encoding)
                    } else {
                        Err(tr(self.lang, "records_no_session").to_owned())
                    };
                    if let Err(e) = result {
                        self.set_status(e);
                    }
                }
                Action::Status(text) => self.set_status(text),
            }
        }
        let _ = ctx;
    }

    fn toggle_session(&mut self, idx: usize) {
        let encoding = self.encoding.clone();
        if let Some(session) = self.sessions.get_mut(idx) {
            if session.is_open() {
                session.close();
            } else {
                session.open(&encoding);
                let telemetry_key = match session.session.kind {
                    ChannelKind::Serial => "session_serial",
                    ChannelKind::TcpClient => "session_tcp_client",
                    ChannelKind::TcpServer => "session_tcp_server",
                    ChannelKind::Udp => "session_udp",
                    ChannelKind::Mqtt => "session_mqtt",
                };
                let cfg = self.config.clone_for_telemetry();
                self.telemetry.record(&cfg, telemetry_key, 1);
            }
        }
    }

    // ================= 布局 =================

    fn menu_bar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let lang = self.lang;
        let palette = self.palette;
        egui::TopBottomPanel::top("menu_bar")
            .exact_height(30.0)
            .frame(
                egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(ctx, |ui| {
                egui::menu::bar(ui, |ui| {
                    ui.menu_button(
                        RichText::new(tr(lang, "menu_file")).color(palette.text),
                        |ui| {
                            if ui.button(tr(lang, "import_config")).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("JSON", &["json"])
                                    .pick_file()
                                {
                                    match self.config.import_file(&path) {
                                        Ok(()) => {
                                            self.set_status(tr(lang, "config_imported").to_owned())
                                        }
                                        Err(e) => self.set_status(format!("import failed: {e}")),
                                    }
                                }
                                ui.close_menu();
                            }
                            if ui.button(tr(lang, "export_config")).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("JSON", &["json"])
                                    .set_file_name("config.json")
                                    .save_file()
                                {
                                    match self.config.export_file(&path) {
                                        Ok(()) => {
                                            self.set_status(format!("config -> {}", path.display()))
                                        }
                                        Err(e) => self.set_status(format!("export failed: {e}")),
                                    }
                                }
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button(tr(lang, "quit")).clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        },
                    );

                    ui.menu_button(
                        RichText::new(tr(lang, "menu_tools")).color(palette.text),
                        |ui| {
                            if ui.button(tr(lang, "settings")).clicked() {
                                actions.push(Action::OpenSettings);
                                ui.close_menu();
                            }
                            if ui.button(tr(lang, "plugin_manager")).clicked() {
                                actions.push(Action::OpenPlugins);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("编解码工具").clicked() {
                                self.tools.page = tools_panel::ToolPage::Codec;
                                self.show_tools = true;
                                ui.close_menu();
                            }
                        },
                    );

                    ui.menu_button(
                        RichText::new(tr(lang, "menu_view")).color(palette.text),
                        |ui| {
                            ui.checkbox(&mut self.show_tools, tr(lang, "tools_panel"));
                            ui.separator();
                            let mut theme = self.theme_mode;
                            for mode in [ThemeMode::Dark, ThemeMode::Light, ThemeMode::System] {
                                if ui
                                    .selectable_value(&mut theme, mode, tr(lang, mode.code()))
                                    .clicked()
                                {
                                    self.theme_mode = mode;
                                    self.config.set(
                                        "theme",
                                        serde_json::Value::String(mode.code().into()),
                                    );
                                    self.refresh_theme(ui.ctx());
                                }
                            }
                            ui.separator();
                            let mut lang_choice = self.lang;
                            for l in [Lang::Zh, Lang::En] {
                                if ui
                                    .selectable_value(&mut lang_choice, l, l.label())
                                    .clicked()
                                {
                                    self.lang = l;
                                    self.config.set(
                                        "language",
                                        serde_json::Value::String(l.code().into()),
                                    );
                                }
                            }
                        },
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("Rust · egui")
                                .size(10.5)
                                .color(palette.text_dim),
                        );
                    });
                });
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let palette = self.palette;
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(26.0)
            .frame(
                egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(egui::Margin::symmetric(10, 3)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (status, rx, tx) = self
                        .selected_index()
                        .map(|idx| {
                            let s = &self.sessions[idx];
                            (s.status, s.log.rx_bytes(), s.log.tx_bytes())
                        })
                        .unwrap_or((ChannelStatus::Disconnected, 0, 0));
                    ui.label(
                        RichText::new(tr(lang, status.label_key()))
                            .size(11.0)
                            .color(palette.status_color(status)),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!("RX {rx} B  ·  TX {tx} B"))
                            .size(11.0)
                            .monospace()
                            .color(palette.text_dim),
                    );
                    if let Some(until) = self.status_until
                        && Instant::now() < until
                        && !self.status.is_empty()
                    {
                        ui.separator();
                        ui.label(RichText::new(&self.status).size(11.0).color(palette.info));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}: {}",
                                tr(lang, "theme"),
                                tr(lang, self.theme_mode.code())
                            ))
                            .size(10.5)
                            .color(palette.text_dim),
                        );
                        ui.label(
                            RichText::new(format!("ENC {}", self.encoding.to_uppercase()))
                                .size(10.5)
                                .color(palette.text_dim),
                        );
                    });
                });
            });
    }

    fn sidebar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let lang = self.lang;
        let palette = self.palette;
        egui::SidePanel::left("session_sidebar")
            .resizable(true)
            .default_width(248.0)
            .width_range(210.0..=320.0)
            .frame(
                egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr(lang, "session_tree")).size(13.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(format!("＋ {}", tr(lang, "add_session")))
                            .clicked()
                        {
                            actions.push(Action::NewSession);
                        }
                    });
                });
                ui.add_space(4.0);

                let mut clicked: Option<usize> = None;
                let mut double_clicked: Option<usize> = None;
                let mut ctx_action: Option<Action> = None;

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(ui.available_height() - 78.0)
                    .show(ui, |ui| {
                        for (idx, session) in self.sessions.iter().enumerate() {
                            let selected = self.selected == Some(idx);
                            let response = session_row(
                                ui,
                                &palette,
                                selected,
                                kind_glyph(session.session.kind),
                                &session.session.name,
                                palette.status_color(session.status),
                            );
                            if response.clicked() {
                                clicked = Some(idx);
                            }
                            if response.double_clicked() {
                                double_clicked = Some(idx);
                            }
                            ui.add_space(2.0);
                            response.context_menu(|ui| {
                                let open = session.is_open();
                                if ui
                                    .button(if open {
                                        tr(lang, "close")
                                    } else {
                                        tr(lang, "open")
                                    })
                                    .clicked()
                                {
                                    ctx_action = Some(Action::ToggleSession(idx));
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button(tr(lang, "rename")).clicked() {
                                    ctx_action = Some(Action::RenameSession(idx));
                                    ui.close_menu();
                                }
                                if ui.button(tr(lang, "delete")).clicked() {
                                    ctx_action = Some(Action::DeleteSession(idx));
                                    ui.close_menu();
                                }
                            });
                        }
                    });

                if let Some(idx) = clicked {
                    actions.push(Action::SelectSession(idx));
                }
                if let Some(idx) = double_clicked {
                    actions.push(Action::ToggleSession(idx));
                }
                if let Some(action) = ctx_action {
                    actions.push(action);
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        let can = self.selected_index().is_some();
                        let is_open = self
                            .selected_index()
                            .map(|i| self.sessions[i].is_open())
                            .unwrap_or(false);
                        let label = if is_open {
                            tr(lang, "close")
                        } else {
                            tr(lang, "toggle")
                        };
                        if ui
                            .add_enabled(
                                can,
                                egui::Button::new(label)
                                    .min_size(egui::vec2(ui.available_width(), 26.0)),
                            )
                            .clicked()
                            && let Some(idx) = self.selected_index()
                        {
                            actions.push(Action::ToggleSession(idx));
                        }
                    });
                    ui.horizontal(|ui| {
                        let can = self.selected_index().is_some();
                        if ui
                            .add_enabled(can, egui::Button::new(tr(lang, "rename")))
                            .clicked()
                            && let Some(idx) = self.selected_index()
                        {
                            actions.push(Action::RenameSession(idx));
                        }
                        if ui
                            .add_enabled(
                                can,
                                egui::Button::new(
                                    RichText::new(tr(lang, "delete")).color(palette.err),
                                ),
                            )
                            .clicked()
                            && let Some(idx) = self.selected_index()
                        {
                            actions.push(Action::DeleteSession(idx));
                        }
                    });
                });
            });
    }

    fn tools_sidebar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.show_tools {
            return;
        }
        let lang = self.lang;
        let palette = self.palette;
        egui::SidePanel::right("tools_panel")
            .resizable(true)
            .default_width(320.0)
            .width_range(260.0..=460.0)
            .frame(
                egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                let disabled: Vec<String> = self
                    .config
                    .get_array("disabled_plugins")
                    .into_iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_owned()))
                    .collect();
                self.tools.disabled = disabled;
                let (send_text, send_mode) = self
                    .selected_index()
                    .map(|idx| {
                        (
                            self.sessions[idx].send_text.clone(),
                            self.sessions[idx].tx_mode,
                        )
                    })
                    .unwrap_or((String::new(), DataMode::Ascii));
                let tool_actions = tools_panel::show(
                    ui,
                    lang,
                    &palette,
                    &mut self.tools,
                    &mut self.config,
                    &mut self.autoreply,
                    &self.encoding,
                    (&send_text, send_mode),
                );
                for action in tool_actions {
                    match action {
                        ToolAction::FillSend(text) => {
                            actions.push(Action::FillSend(text, None));
                        }
                        ToolAction::SendNow(text, mode) => {
                            actions.push(Action::SendNow(text, mode));
                        }
                        ToolAction::Status(text) => actions.push(Action::Status(text)),
                    }
                }
            });
    }

    fn central(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let lang = self.lang;
        let palette = self.palette;
        let encoding = self.encoding.clone();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(palette.window)
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ctx, |ui| {
                let Some(idx) = self.selected_index() else {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(120.0);
                            ui.label(
                                RichText::new(tr(lang, "empty_hint"))
                                    .size(13.0)
                                    .color(palette.text_dim),
                            );
                            ui.add_space(10.0);
                            if ui
                                .button(format!("＋ {}", tr(lang, "add_session")))
                                .clicked()
                            {
                                actions.push(Action::NewSession);
                            }
                        });
                    });
                    return;
                };
                self.session_view(ui, idx, &encoding, actions);
            });
    }

    fn session_view(&mut self, ui: &mut Ui, idx: usize, encoding: &str, actions: &mut Vec<Action>) {
        let lang = self.lang;
        let palette = self.palette;
        let ports = self.ports.clone();

        let s = &mut self.sessions[idx];
        let title = state::session_title(&s.session, lang);
        let summary = s.params.summary(s.session.kind, lang);

        // ---- 配置卡片标题栏 ----
        egui::Frame::new()
            .fill(palette.panel)
            .stroke(egui::Stroke::new(1.0, palette.border_soft))
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let arrow = if s.collapsed { "▸" } else { "▾" };
                    if ui
                        .add(egui::Button::new(RichText::new(arrow).size(12.0)).frame(false))
                        .clicked()
                    {
                        s.collapsed = !s.collapsed;
                    }
                    let heading = if s.collapsed && s.is_open() && !summary.is_empty() {
                        format!("{title}   —   {summary}")
                    } else {
                        title.clone()
                    };
                    ui.label(RichText::new(heading).size(13.0).strong());

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let is_open = s.is_open();
                        let label = if is_open {
                            tr(lang, "close")
                        } else {
                            tr(lang, "open")
                        };
                        let button = if is_open {
                            egui::Button::new(label)
                        } else {
                            egui::Button::new(RichText::new(label).color(palette.accent_text))
                                .fill(palette.primary)
                        };
                        if ui.add(button.min_size(egui::vec2(72.0, 24.0))).clicked() {
                            actions.push(Action::ToggleSession(idx));
                        }
                        widgets::status_badge(
                            ui,
                            &palette,
                            s.status,
                            tr(lang, s.status.label_key()),
                        );
                    });
                });
            });

        // ---- 配置区（可滚动，避免挤占收发区） ----
        if !s.collapsed {
            egui::ScrollArea::vertical()
                .id_salt(("cfg_scroll", s.session.id.clone()))
                .max_height(300.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Frame::new()
                        .fill(palette.panel_alt)
                        .stroke(egui::Stroke::new(1.0, palette.border_soft))
                        .corner_radius(egui::CornerRadius::same(4))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            let enabled = !s.is_open();
                            let changed = config_form::show(
                                ui,
                                lang,
                                s.session.kind,
                                &mut s.params,
                                enabled,
                                &ports,
                            );
                            if changed {
                                // 立即同步到会话配置，保证持久化
                                let mut cfg = s.session.cfg.clone();
                                s.params.apply_to(s.session.kind, &mut cfg);
                                s.session.cfg = cfg;
                            }
                            if s.session.kind == ChannelKind::Mqtt {
                                ui.add_space(4.0);
                                mqtt_panel::show(ui, lang, &palette, &mut s.mqtt, None);
                            }
                        });
                });
        }

        // ---- 发送区固定在底部，日志填满剩余空间 ----
        ui.add_space(4.0);
        let send_frame = egui::Frame::new();
        egui::TopBottomPanel::bottom("send_area_panel")
            .resizable(false)
            .frame(send_frame)
            .show_inside(ui, |ui| {
                send_recv::send_panel(ui, lang, &palette, encoding, s, actions);
            });
        send_recv::log_panel(ui, lang, &palette, s, actions);
    }

    // ================= 对话框 =================

    fn dialogs(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let palette = self.palette;
        let outcome = {
            let state = &mut self.dialog;
            match state {
                Dialog::None => Outcome::None,
                Dialog::New(s) => dialogs::new_session_window(ctx, lang, &palette, s),
                Dialog::Rename(s) => dialogs::rename_window(ctx, lang, &palette, s),
                Dialog::Settings(s) => dialogs::settings_window(ctx, lang, &palette, s),
                Dialog::Export(s) => dialogs::export_window(ctx, lang, &palette, s),
                Dialog::Plugins(s) => dialogs::plugins_window(ctx, lang, &palette, s),
                Dialog::Confirm(s) => dialogs::confirm_window(ctx, lang, &palette, s),
            }
        };

        match outcome {
            Outcome::None => {}
            Outcome::Close => self.dialog = Dialog::None,
            Outcome::CreateSession(kind, name) => {
                let session = Session::new(kind, name);
                let state = SessionState::new(session, &self.config);
                self.sessions.push(state);
                self.selected = Some(self.sessions.len() - 1);
                self.dialog = Dialog::None;
                self.save_sessions();
            }
            Outcome::Rename(idx, name) => {
                if let Some(session) = self.sessions.get_mut(idx)
                    && !name.trim().is_empty()
                {
                    session.session.name = name;
                }
                self.dialog = Dialog::None;
                self.save_sessions();
            }
            Outcome::ApplySettings(settings) => {
                self.lang = Lang::from_code(&settings.language);
                self.theme_mode = ThemeMode::from_code(&settings.theme);
                self.encoding = settings.encoding.clone();
                self.config.set(
                    "language",
                    serde_json::Value::String(self.lang.code().into()),
                );
                self.config.set(
                    "theme",
                    serde_json::Value::String(self.theme_mode.code().into()),
                );
                self.config.set(
                    "default_encoding",
                    serde_json::Value::String(self.encoding.clone()),
                );
                self.config
                    .set("telemetry", serde_json::Value::Bool(settings.telemetry));
                self.refresh_theme(ctx);
                self.dialog = Dialog::None;
                self.set_status(tr(self.lang, "lang_hint").to_owned());
            }
            Outcome::ApplyPlugins(disabled) => {
                let value = serde_json::Value::Array(
                    disabled
                        .iter()
                        .map(|d| serde_json::Value::String(d.clone()))
                        .collect(),
                );
                self.config.set("disabled_plugins", value);
                // 若当前页被禁用，回到 CRC
                if let Some(id) = self.tools.page.plugin_id()
                    && disabled.iter().any(|d| d == id)
                {
                    self.tools.page = tools_panel::ToolPage::Crc;
                }
                self.dialog = Dialog::None;
            }
            Outcome::Export(state) => {
                match dialogs::save_export(&state) {
                    Ok(path) => self.set_status(format!("log -> {path}")),
                    Err(e) if e.is_empty() => {}
                    Err(e) => self.set_status(format!("export failed: {e}")),
                }
                self.dialog = Dialog::None;
            }
            Outcome::Confirm(action) => {
                match action {
                    ConfirmAction::DeleteSession(idx) => {
                        if idx < self.sessions.len() {
                            self.sessions[idx].close();
                            self.sessions.remove(idx);
                            self.selected = if self.sessions.is_empty() {
                                None
                            } else {
                                Some(idx.min(self.sessions.len() - 1))
                            };
                            self.save_sessions();
                        }
                    }
                    ConfirmAction::ClearTelemetry => {
                        self.telemetry.clear();
                        self.set_status(tr(self.lang, "telemetry_cleared").to_owned());
                    }
                }
                self.dialog = Dialog::None;
            }
            Outcome::ImportConfig => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("JSON", &["json"])
                    .pick_file()
                {
                    match self.config.import_file(&path) {
                        Ok(()) => self.set_status(tr(self.lang, "config_imported_hint").to_owned()),
                        Err(e) => self.set_status(format!("import failed: {e}")),
                    }
                }
            }
            Outcome::ExportConfig => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("JSON", &["json"])
                    .set_file_name("config.json")
                    .save_file()
                {
                    match self.config.export_file(&path) {
                        Ok(()) => self.set_status(format!("config -> {}", path.display())),
                        Err(e) => self.set_status(format!("export failed: {e}")),
                    }
                }
            }
        }
    }

    fn save_sessions(&mut self) {
        let sessions: Vec<Session> = self
            .sessions
            .iter_mut()
            .map(|s| {
                let mut cfg = s.session.cfg.clone();
                s.params.apply_to(s.session.kind, &mut cfg);
                s.session.cfg = cfg;
                s.session.clone()
            })
            .collect();
        self.config.set_sessions(&sessions);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 定时任务：串口热插拔刷新 / system 主题变化
        if self.ports_at.elapsed() >= Duration::from_secs(2)
            && self
                .sessions
                .iter()
                .any(|s| s.session.kind == ChannelKind::Serial)
        {
            self.ports = crate::channel::serial::list_ports()
                .into_iter()
                .map(|(n, _)| n)
                .collect();
            self.ports_at = Instant::now();
        }
        if self.theme_mode == ThemeMode::System
            && self.theme_check_at.elapsed() >= Duration::from_secs(2)
        {
            self.theme_check_at = Instant::now();
            let expected = Palette::for_mode(ThemeMode::System);
            if expected.dark != self.palette.dark {
                self.refresh_theme(ctx);
            }
        }

        self.poll_sessions();
        if self
            .status_until
            .map(|t| Instant::now() > t)
            .unwrap_or(false)
        {
            self.status.clear();
            self.status_until = None;
        }

        let mut actions: Vec<Action> = Vec::new();
        self.menu_bar(ctx, &mut actions);
        self.status_bar(ctx);
        self.sidebar(ctx, &mut actions);
        self.tools_sidebar(ctx, &mut actions);
        self.central(ctx, &mut actions);
        self.dialogs(ctx);
        self.handle_actions(actions, ctx);

        // 关闭窗口前落盘会话
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save_sessions();
        }

        if self.has_active_work() {
            ctx.request_repaint_after(Duration::from_millis(40));
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}

/// 自绘会话列表行：类型图标 + 名称 + 行尾状态圆点（对应 Python delegate）。
fn session_row(
    ui: &mut Ui,
    palette: &Palette,
    selected: bool,
    glyph: &str,
    name: &str,
    status_color: egui::Color32,
) -> egui::Response {
    let height = 26.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    if selected {
        ui.painter().rect_filled(rect, 2.0, palette.sel_bg);
        let bar = egui::Rect::from_min_size(
            rect.left_top() + egui::vec2(0.0, 3.0),
            egui::vec2(2.0, height - 6.0),
        );
        ui.painter().rect_filled(bar, 1.0, palette.sel_bar);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 2.0, palette.sel_hover);
    }
    let clip = rect.shrink2(egui::vec2(8.0, 0.0));
    let text_painter = ui.painter().with_clip_rect(clip);
    text_painter.text(
        rect.left_center() + egui::vec2(8.0, 0.0),
        egui::Align2::LEFT_CENTER,
        format!("{glyph}  {name}"),
        egui::FontId::proportional(12.5),
        palette.text,
    );
    ui.painter().circle_filled(
        rect.right_center() - egui::vec2(10.0, 0.0),
        3.5,
        status_color,
    );
    response
}

fn kind_glyph(kind: ChannelKind) -> &'static str {
    match kind {
        ChannelKind::Serial => "⌁",
        ChannelKind::TcpClient => "▷",
        ChannelKind::TcpServer => "◁",
        ChannelKind::Udp => "◇",
        ChannelKind::Mqtt => "◈",
    }
}

impl Config {
    /// 遥测记录需要只读配置引用；克隆一份轻量视图避免借用冲突。
    fn clone_for_telemetry(&self) -> Config {
        Config {
            path: self.path.clone(),
            data: self.data.clone(),
        }
    }
}
