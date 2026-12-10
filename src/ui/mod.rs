//! 主窗口与整体布局（对应 Python 版 main_window.py）。

mod config_dialog;
mod config_form;
mod dialogs;
mod icons;
mod layout;
mod mqtt_panel;
mod params;
mod plugin_manager;
mod plugin_ui;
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
use layout::Metrics;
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
    SetToolsVisible(bool),
    SetSidebarCollapsed(bool),
    OpenConfig(usize),
    PluginBind {
        session: usize,
        plugin: String,
        protocol: String,
    },
    PluginUnbind {
        session: usize,
        plugin: String,
        protocol: String,
    },
    PluginOpenPanel {
        session: usize,
        plugin: String,
        protocol: String,
    },
}

enum Dialog {
    None,
    New(dialogs::NewSessionState),
    Config(Box<config_dialog::ConfigDialogState>),
    Rename(dialogs::RenameState),
    Settings(dialogs::SettingsState),
    Export(dialogs::ExportState),
    Plugins,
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
    /// 用户在窄窗口下手动唤出工具面板（否则窄窗口自动隐藏）
    tools_manual: bool,
    sidebar_collapsed: bool,
    layout_init: bool,

    ports: Vec<String>,
    /// 串口枚举放到后台线程，避免启动时阻塞窗口创建
    ports_rx: Option<crossbeam_channel::Receiver<Vec<String>>>,
    ports_at: Instant,
    theme_check_at: Instant,

    plugins: crate::plugin::PluginManager,
    plugin_panels: Vec<plugin_ui::PluginPanel>,
    plugin_tick_clock: crate::plugin::runtime::TickClock,
    plugin_catalog: Option<snp_plugin_abi::Catalog>,
    plugin_catalog_url: String,
    plugin_msg: Option<String>,
    plugin_busy: Option<String>,
    plugin_job: Option<crossbeam_channel::Receiver<plugin_manager::PluginJob>>,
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

        let mut plugins = crate::plugin::PluginManager::new(App::plugin_dir());
        let disabled: Vec<String> = config
            .get_array("disabled_plugins")
            .into_iter()
            .filter_map(|v| v.as_str().map(|s| s.to_owned()))
            .collect();
        plugins.reload(&disabled);

        let plugin_catalog_url = config.get_str(
            "plugin_catalog_url",
            crate::plugin::install::DEFAULT_CATALOG_URL,
        );

        let mut app = Self {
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
            tools_manual: false,
            sidebar_collapsed: false,
            layout_init: false,
            ports: Vec::new(),
            ports_rx: Some(spawn_port_scan()),
            ports_at: Instant::now(),
            theme_check_at: Instant::now(),
            plugins,
            plugin_panels: Vec::new(),
            plugin_tick_clock: Default::default(),
            plugin_catalog: None,
            plugin_catalog_url,
            plugin_msg: None,
            plugin_busy: None,
            plugin_job: None,
        };
        // 启动时把已绑定的协议实例化，未连接的会话也能查看/编辑插件面板
        for idx in 0..app.sessions.len() {
            app.plugin_attach_session(idx);
        }
        app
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

    /// 工具面板是否实际可见：窄窗口自动让位给收发区，用户手动唤出则尊重选择。
    fn tools_visible(&self, metrics: &Metrics) -> bool {
        self.show_tools && (metrics.width >= 1040.0 || self.tools_manual)
    }

    // ================= 事件轮询 =================

    fn poll_sessions(&mut self) {
        let encoding = self.encoding.clone();
        for session in &mut self.sessions {
            session.poll_events(&mut self.autoreply, self.lang, &encoding);
            session.tick(&encoding);
        }
        self.plugin_pump();
        self.plugin_tick(Instant::now());
    }

    fn has_active_work(&self) -> bool {
        self.sessions.iter().any(|s| {
            s.channel.is_some()
                || s.timer_running
                || s.file.sending
                || !s.delayed_replies.is_empty()
        }) || !self.plugin_panels.is_empty()
            || self.plugin_job.is_some()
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
                    self.dialog = Dialog::Plugins;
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
                Action::SetToolsVisible(visible) => {
                    self.show_tools = visible;
                    self.tools_manual = visible;
                }
                Action::SetSidebarCollapsed(collapsed) => self.sidebar_collapsed = collapsed,
                Action::OpenConfig(idx) => self.open_config_dialog(idx, false, false),
                Action::PluginBind {
                    session,
                    plugin,
                    protocol,
                } => {
                    let Some((session_id, kind, open)) = self.sessions.get(session).map(|s| {
                        (
                            s.session.id.clone(),
                            s.session.kind.code().to_owned(),
                            s.is_open(),
                        )
                    }) else {
                        continue;
                    };
                    if let Some(s) = self.sessions.get_mut(session)
                        && !s
                            .session
                            .plugins
                            .iter()
                            .any(|b| b.plugin == plugin && b.protocol == protocol)
                    {
                        s.session.plugins.push(snp_plugin_abi::Binding::new(
                            plugin.clone(),
                            protocol.clone(),
                        ));
                    }
                    if open {
                        let key = App::plugin_session_key(&session_id);
                        let cfg = self.sessions[session]
                            .session
                            .plugins
                            .iter()
                            .find(|b| b.plugin == plugin && b.protocol == protocol)
                            .map(|b| b.config.clone())
                            .unwrap_or(serde_json::Value::Null);
                        if let Err(e) =
                            self.plugins
                                .attach(&plugin, &protocol, key, &kind, &cfg)
                        {
                            self.set_status(format!("插件 {plugin}: {e}"));
                        }
                        self.plugin_apply_out();
                    }
                    self.plugin_open_panel(&session_id, &plugin, &protocol);
                    self.save_sessions();
                }
                Action::PluginUnbind {
                    session,
                    plugin,
                    protocol,
                } => {
                    let Some((session_id, open)) = self
                        .sessions
                        .get(session)
                        .map(|s| (s.session.id.clone(), s.is_open()))
                    else {
                        continue;
                    };
                    if open {
                        let key = App::plugin_session_key(&session_id);
                        self.plugins.detach(&plugin, &protocol, key);
                    }
                    if let Some(s) = self.sessions.get_mut(session) {
                        s.session
                            .plugins
                            .retain(|b| !(b.plugin == plugin && b.protocol == protocol));
                    }
                    self.plugin_panels.retain(|p| {
                        !(p.session == session_id && p.plugin == plugin && p.protocol == protocol)
                    });
                    self.save_sessions();
                }
                Action::PluginOpenPanel {
                    session,
                    plugin,
                    protocol,
                } => {
                    let Some(session_id) = self
                        .sessions
                        .get(session)
                        .map(|s| s.session.id.clone())
                    else {
                        continue;
                    };
                    self.plugin_open_panel(&session_id, &plugin, &protocol);
                }
            }
        }
        let _ = ctx;
    }

    /// 打开连接配置弹框；`connect_after` 表示保存后立即连接。
    fn open_config_dialog(&mut self, idx: usize, connect_after: bool, is_new: bool) {
        let Some(session) = self.sessions.get(idx) else {
            return;
        };
        self.dialog = Dialog::Config(Box::new(config_dialog::ConfigDialogState {
            session: idx,
            kind: session.session.kind,
            name: session.session.name.clone(),
            params: session.params.clone(),
            is_new,
            connect_after,
            error: None,
        }));
    }

    fn apply_config_dialog(&mut self, outcome: config_dialog::Outcome) {
        match outcome {
            config_dialog::Outcome::None => {}
            config_dialog::Outcome::Cancel => {
                if let Dialog::Config(state) = &self.dialog
                    && state.is_new
                    && state.session < self.sessions.len()
                {
                    let idx = state.session;
                    self.sessions.remove(idx);
                    self.selected = if self.sessions.is_empty() {
                        None
                    } else {
                        Some(idx.min(self.sessions.len() - 1))
                    };
                }
                self.dialog = Dialog::None;
            }
            config_dialog::Outcome::Save { connect } => {
                let Some((idx, name, params)) = (match &self.dialog {
                    Dialog::Config(state) => Some((
                        state.session,
                        state.name.trim().to_owned(),
                        state.params.clone(),
                    )),
                    _ => None,
                }) else {
                    return;
                };
                if let Some(session) = self.sessions.get_mut(idx) {
                    if !name.is_empty() {
                        session.session.name = name;
                    }
                    session.params = params;
                    let mut cfg = session.session.cfg.clone();
                    session.params.apply_to(session.session.kind, &mut cfg);
                    session.session.cfg = cfg;
                }
                self.dialog = Dialog::None;
                self.save_sessions();
                if connect {
                    self.toggle_session(idx);
                }
            }
        }
    }

    fn toggle_session(&mut self, idx: usize) {
        let is_open = self.sessions.get(idx).map(|s| s.is_open()).unwrap_or(false);
        if is_open {
            self.plugin_detach_session(idx);
            if let Some(session) = self.sessions.get_mut(idx) {
                session.close();
            }
            return;
        }
        let invalid = self
            .sessions
            .get(idx)
            .map(|s| s.params.validate(s.session.kind).is_err())
            .unwrap_or(true);
        if invalid {
            self.open_config_dialog(idx, true, false);
            return;
        }
        let encoding = self.encoding.clone();
        if let Some(session) = self.sessions.get_mut(idx) {
            {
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
        self.plugin_attach_session(idx);
    }

    // ================= 布局 =================

    fn menu_bar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let lang = self.lang;
        let palette = self.palette;
        let metrics = Metrics::from(ctx.screen_rect().size());
        egui::TopBottomPanel::top("menu_bar")
            .exact_height(30.0)
            .frame(
                egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(ctx, |ui| {
                egui::menu::bar(ui, |ui| {
                    ui.menu_button(menu_title(&palette, tr(lang, "menu_file")), |ui| {
                        if menu_item(
                            ui,
                            &palette,
                            icons::plus,
                            tr(lang, "new_session"),
                            Some("Ctrl+N"),
                        ) {
                            actions.push(Action::NewSession);
                            ui.close_menu();
                        }
                        ui.separator();
                        if menu_item(
                            ui,
                            &palette,
                            icons::file_input,
                            tr(lang, "import_config"),
                            None,
                        ) {
                            self.import_config_dialog();
                            ui.close_menu();
                        }
                        if menu_item(
                            ui,
                            &palette,
                            icons::file_output,
                            tr(lang, "export_config"),
                            None,
                        ) {
                            self.export_config_dialog();
                            ui.close_menu();
                        }
                        ui.separator();
                        if menu_item(ui, &palette, icons::power, tr(lang, "quit"), None) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });

                    ui.menu_button(menu_title(&palette, tr(lang, "menu_view")), |ui| {
                        let mut sidebar_open = !self.sidebar_collapsed;
                        if ui
                            .checkbox(&mut sidebar_open, tr(lang, "session_tree"))
                            .changed()
                        {
                            self.sidebar_collapsed = !sidebar_open;
                            ui.close_menu();
                        }
                        let mut tools_open = self.tools_visible(&metrics);
                        if ui
                            .checkbox(&mut tools_open, tr(lang, "tools_panel"))
                            .changed()
                        {
                            actions.push(Action::SetToolsVisible(tools_open));
                            ui.close_menu();
                        }
                    });

                    ui.menu_button(menu_title(&palette, tr(lang, "menu_tools")), |ui| {
                        if menu_item(
                            ui,
                            &palette,
                            icons::settings,
                            tr(lang, "settings"),
                            Some("Ctrl+,"),
                        ) {
                            actions.push(Action::OpenSettings);
                            ui.close_menu();
                        }
                        if menu_item(
                            ui,
                            &palette,
                            icons::plug,
                            tr(lang, "plugin_manager"),
                            None,
                        ) {
                            actions.push(Action::OpenPlugins);
                            ui.close_menu();
                        }
                    });
                });
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let palette = self.palette;
        let metrics = Metrics::from(ctx.screen_rect().size());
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
                        let text = widgets::truncated(
                            &self.status,
                            if metrics.compact() { 42 } else { 90 },
                        );
                        ui.label(RichText::new(text).size(11.0).color(palette.info));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if metrics.width > 780.0 {
                            // 主题在菜单里去重后，状态栏提供快速切换（设置弹框里仍可精确选择）
                            let label = format!(
                                "{}: {}",
                                tr(lang, "theme"),
                                tr(lang, self.theme_mode.code())
                            );
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(label)
                                            .size(10.5)
                                            .color(palette.text_dim),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text(tr(lang, "theme_switch_hint"))
                                .clicked()
                            {
                                let next = match self.theme_mode {
                                    ThemeMode::Dark => ThemeMode::Light,
                                    ThemeMode::Light => ThemeMode::System,
                                    ThemeMode::System => ThemeMode::Dark,
                                };
                                self.theme_mode = next;
                                self.config.set(
                                    "theme",
                                    serde_json::Value::String(next.code().into()),
                                );
                                self.refresh_theme(ctx);
                            }
                            ui.label(
                                RichText::new(format!("ENC {}", self.encoding.to_uppercase()))
                                    .size(10.5)
                                    .color(palette.text_dim),
                            );
                        }
                    });
                });
            });
    }

    fn sidebar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let lang = self.lang;
        let palette = self.palette;
        let metrics = Metrics::from(ctx.screen_rect().size());
        let collapsed = self.sidebar_collapsed;

        let panel = egui::SidePanel::left("session_sidebar")
            .resizable(!collapsed)
            .frame(
                egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(if collapsed {
                        egui::Margin::symmetric(6, 8)
                    } else {
                        egui::Margin::same(10)
                    }),
            );
        let panel = if collapsed {
            panel.exact_width(56.0)
        } else {
            panel
                .default_width(metrics.sidebar_width())
                .width_range(200.0..=320.0)
        };

        panel.show(ctx, |ui| {
            if collapsed {
                self.sidebar_rail(ui, lang, &palette, actions);
            } else {
                self.sidebar_full(ui, lang, &palette, actions);
            }
        });
    }

    /// 完整侧栏：标题 + 新建、会话列表、底部操作。
    fn sidebar_full(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        palette: &Palette,
        actions: &mut Vec<Action>,
    ) {
        ui.horizontal(|ui| {
            if ui
                .add(egui::Button::image(icons::panel_left_close(
                    palette.icon(),
                    icons::SESSION,
                )))
                .on_hover_text(tr(lang, "collapse_sidebar"))
                .clicked()
            {
                actions.push(Action::SetSidebarCollapsed(true));
            }
            ui.label(RichText::new(tr(lang, "session_tree")).size(13.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::image(icons::plus(palette.icon(), icons::TOOLBAR))
                            .min_size(egui::vec2(26.0, 22.0)),
                    )
                    .on_hover_text(tr(lang, "add_session"))
                    .clicked()
                {
                    actions.push(Action::NewSession);
                }
            });
        });
        ui.add_space(6.0);

        let mut clicked: Option<usize> = None;
        let mut double_clicked: Option<usize> = None;
        let mut ctx_action: Option<Action> = None;

        egui::ScrollArea::vertical()
            .id_salt("session_list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (idx, session) in self.sessions.iter().enumerate() {
                    let selected = self.selected == Some(idx);
                    let response = session_row(
                        ui,
                        palette,
                        selected,
                        session.session.kind,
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
    }

    /// 折叠侧栏：图标轨道，节省横向空间。
    fn sidebar_rail(
        &mut self,
        ui: &mut Ui,
        lang: Lang,
        palette: &Palette,
        actions: &mut Vec<Action>,
    ) {
        ui.horizontal(|ui| {
            if ui
                .add(egui::Button::image(icons::panel_left_open(
                    palette.icon(),
                    icons::SESSION,
                )))
                .on_hover_text(tr(lang, "expand_sidebar"))
                .clicked()
            {
                actions.push(Action::SetSidebarCollapsed(false));
            }
        });
        ui.add_space(4.0);

        let mut clicked: Option<usize> = None;
        let mut double_clicked: Option<usize> = None;
        let mut ctx_action: Option<Action> = None;
        egui::ScrollArea::vertical()
            .id_salt("session_rail")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // 新建会话
                let (add_rect, add_resp) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 30.0),
                    egui::Sense::click(),
                );
                if add_resp.hovered() {
                    ui.painter().rect_filled(add_rect, 3.0, palette.sel_hover);
                }
                icons::plus(palette.icon(), icons::SESSION).paint_at(
                    ui,
                    egui::Rect::from_center_size(add_rect.center(), egui::vec2(16.0, 16.0)),
                );
                if add_resp.on_hover_text(tr(lang, "add_session")).clicked() {
                    actions.push(Action::NewSession);
                }
                ui.add_space(4.0);

                for (idx, session) in self.sessions.iter().enumerate() {
                    let selected = self.selected == Some(idx);
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 34.0),
                        egui::Sense::click(),
                    );
                    if selected {
                        ui.painter().rect_filled(rect, 3.0, palette.sel_bg);
                    } else if response.hovered() {
                        ui.painter().rect_filled(rect, 3.0, palette.sel_hover);
                    }
                    let badge = egui::Rect::from_center_size(rect.center(), egui::vec2(18.0, 18.0));
                    icons::kind(session.session.kind, palette.icon(), icons::SESSION)
                        .paint_at(ui, badge);
                    ui.painter().circle_filled(
                        rect.right_top() + egui::vec2(-7.0, 7.0),
                        2.5,
                        palette.status_color(session.status),
                    );
                    let tip = format!(
                        "{} · {}",
                        session.session.name,
                        tr(lang, session.status.label_key())
                    );
                    let response = response.on_hover_text(tip);
                    if response.clicked() {
                        clicked = Some(idx);
                    }
                    if response.double_clicked() {
                        double_clicked = Some(idx);
                    }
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
                    ui.add_space(2.0);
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
    }

    fn tools_sidebar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let lang = self.lang;
        let palette = self.palette;
        let metrics = Metrics::from(ctx.screen_rect().size());
        if !self.tools_visible(&metrics) {
            return;
        }
        egui::SidePanel::right("tools_panel")
            .resizable(true)
            .default_width(metrics.tools_width())
            .width_range(238.0..=440.0)
            .frame(
                egui::Frame::new()
                    .fill(palette.panel)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr(lang, "tools")).size(13.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::image(icons::close(
                                palette.text_dim,
                                icons::TOOLBAR,
                            )))
                            .on_hover_text(tr(lang, "tools_panel"))
                            .clicked()
                        {
                            actions.push(Action::SetToolsVisible(false));
                        }
                    });
                });
                ui.add_space(2.0);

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
        let plugin_data = self.plugin_menu_data(idx);

        let s = &mut self.sessions[idx];
        let title = state::session_title(&s.session, lang);
        let summary = s.params.summary(s.session.kind, lang);

        // ---- 头部：标题 / 摘要 / 状态 / 配置 / 打开关闭 ----
        egui::Frame::new()
            .fill(palette.panel)
            .stroke(egui::Stroke::new(1.0, palette.border_soft))
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let heading = if summary.is_empty() {
                        title.clone()
                    } else {
                        format!("{title}   —   {summary}")
                    };
                    let max_chars = (((ui.available_width() - 230.0) / 11.0).max(12.0)) as usize;
                    ui.label(
                        RichText::new(widgets::truncated(&heading, max_chars))
                            .size(13.0)
                            .strong(),
                    );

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

                        let tip = if is_open {
                            tr(lang, "config_locked")
                        } else {
                            tr(lang, "config_btn")
                        };
                        if ui
                            .add_enabled(
                                !is_open,
                                egui::Button::image(icons::settings(
                                    palette.icon(),
                                    icons::TOOLBAR,
                                ))
                                .frame(false),
                            )
                            .on_hover_text(tip)
                            .clicked()
                        {
                            actions.push(Action::OpenConfig(idx));
                        }

                        plugin_ui::header_menu(
                            ui,
                            lang,
                            &palette,
                            idx,
                            &plugin_data,
                            actions,
                        );

                        widgets::status_badge(
                            ui,
                            &palette,
                            s.status,
                            tr(lang, s.status.label_key()),
                        );
                    });
                });
            });

        // ---- MQTT 运行期面板（发布/订阅/遗嘱，可折叠） ----
        if s.session.kind == ChannelKind::Mqtt {
            egui::CollapsingHeader::new(RichText::new(tr(lang, "mqtt_panel_title")).size(12.0))
                .id_salt(("mqtt_runtime", s.session.id.clone()))
                .default_open(false)
                .show(ui, |ui| {
                    let state::SessionState { mqtt, channel, .. } = s;
                    mqtt_panel::show(ui, lang, &palette, mqtt, channel.as_ref());
                });
        }

        // ---- 日志填满剩余空间，发送区按内容高度贴住底部 ----
        ui.add_space(4.0);
        let avail = ui.available_rect_before_wrap();

        let mut send_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(avail)
                .layout(egui::Layout::bottom_up(egui::Align::Min)),
        );
        send_recv::send_panel(&mut send_ui, lang, &palette, encoding, s, actions);
        let send_rect = send_ui.min_rect();

        let log_rect = egui::Rect::from_min_max(
            avail.min,
            egui::pos2(avail.max.x, (send_rect.min.y - 6.0).max(avail.min.y + 80.0)),
        );

        let mut log_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(log_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        send_recv::log_panel(&mut log_ui, lang, &palette, s, actions);

        ui.advance_cursor_after_rect(avail);
    }

    // ================= 对话框 =================

    fn dialogs(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let palette = self.palette;

        if matches!(self.dialog, Dialog::Plugins) {
            let mut open = true;
            self.plugin_manager_window(ctx, &mut open);
            self.plugin_poll_job();
            if !open {
                self.dialog = Dialog::None;
            }
            return;
        }

        if matches!(self.dialog, Dialog::Config(_)) {
            let ports = self.ports.clone();
            let outcome = if let Dialog::Config(state) = &mut self.dialog {
                config_dialog::show(ctx, lang, &palette, state.as_mut(), &ports)
            } else {
                config_dialog::Outcome::None
            };
            self.apply_config_dialog(outcome);
            return;
        }

        let outcome = {
            let state = &mut self.dialog;
            match state {
                Dialog::None => Outcome::None,
                Dialog::New(s) => dialogs::new_session_window(ctx, lang, &palette, s),
                Dialog::Config(_) => Outcome::None,
                Dialog::Rename(s) => dialogs::rename_window(ctx, lang, &palette, s),
                Dialog::Settings(s) => dialogs::settings_window(ctx, lang, &palette, s),
                Dialog::Export(s) => dialogs::export_window(ctx, lang, &palette, s),
                Dialog::Plugins => Outcome::None,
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
                let idx = self.sessions.len() - 1;
                self.selected = Some(idx);
                self.dialog = Dialog::None;
                // 新会话先弹配置框，保存后才落盘；取消则丢弃
                self.open_config_dialog(idx, false, true);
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
        }
    }

    /// 文件 → 导入配置（读取 JSON 配置并合并）。
    fn import_config_dialog(&mut self) {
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

    /// 文件 → 导出配置。
    fn export_config_dialog(&mut self) {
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
        // 串口枚举在后台线程完成，UI 线程只取结果
        if let Some(rx) = &self.ports_rx
            && let Ok(ports) = rx.try_recv()
        {
            self.ports = ports;
            self.ports_rx = None;
            self.ports_at = Instant::now();
        }
        if self.ports_rx.is_none()
            && self.ports_at.elapsed() >= Duration::from_secs(3)
            && self
                .sessions
                .iter()
                .any(|s| s.session.kind == ChannelKind::Serial)
        {
            self.ports_rx = Some(spawn_port_scan());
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

        if !self.layout_init {
            self.layout_init = true;
            let metrics = Metrics::from(ctx.screen_rect().size());
            if metrics.narrow() {
                self.show_tools = false;
            }
            if metrics.width < 860.0 {
                self.sidebar_collapsed = true;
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
        // 全局快捷键（无弹框时生效）：Ctrl+N 新建会话，Ctrl+, 打开设置
        if matches!(self.dialog, Dialog::None) {
            let (new_session, open_settings) = ctx.input(|i| {
                (
                    i.modifiers.ctrl && i.key_pressed(egui::Key::N),
                    i.modifiers.ctrl && i.key_pressed(egui::Key::Comma),
                )
            });
            if new_session {
                actions.push(Action::NewSession);
            }
            if open_settings {
                actions.push(Action::OpenSettings);
            }
        }
        self.menu_bar(ctx, &mut actions);
        self.status_bar(ctx);
        self.sidebar(ctx, &mut actions);
        self.tools_sidebar(ctx, &mut actions);
        self.central(ctx, &mut actions);
        self.plugin_windows(ctx);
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

/// 菜单标题（与正文同色，避免默认弱化色偏灰）。
fn menu_title(palette: &Palette, text: &str) -> RichText {
    RichText::new(text).color(palette.text)
}

/// 菜单行：左侧图标 + 文案 + 右对齐快捷键，等宽以便快捷键列对齐。
fn menu_item(
    ui: &mut Ui,
    palette: &Palette,
    icon: fn(egui::Color32, f32) -> egui::Image<'static>,
    text: &str,
    shortcut: Option<&str>,
) -> bool {
    let mut button = egui::Button::image_and_text(icon(palette.icon(), icons::MENU), text)
        .min_size(egui::vec2(184.0, 22.0));
    if let Some(shortcut) = shortcut {
        button = button.shortcut_text(
            RichText::new(shortcut)
                .size(11.0)
                .color(palette.text_dim),
        );
    }
    ui.add(button).clicked()
}

/// 自绘会话列表行：类型图标 + 名称 + 行尾状态圆点（对应 Python delegate）。
fn session_row(
    ui: &mut Ui,
    palette: &Palette,
    selected: bool,
    kind: ChannelKind,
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
    // 类型图标（Lucide SVG）
    let badge = egui::Rect::from_center_size(
        rect.left_center() + egui::vec2(16.0, 0.0),
        egui::vec2(16.0, 16.0),
    );
    icons::kind(kind, palette.icon(), icons::SESSION).paint_at(ui, badge);

    let clip = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 30.0, rect.top()),
        egui::pos2(rect.right() - 20.0, rect.bottom()),
    );
    let text_painter = ui.painter().with_clip_rect(clip);
    text_painter.text(
        rect.left_center() + egui::vec2(32.0, 0.0),
        egui::Align2::LEFT_CENTER,
        name,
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

/// 后台枚举串口（部分机器上 `available_ports()` 会阻塞数百毫秒）。
fn spawn_port_scan() -> crossbeam_channel::Receiver<Vec<String>> {
    let (tx, rx) = crossbeam_channel::bounded(1);
    std::thread::Builder::new()
        .name("port-scan".into())
        .spawn(move || {
            let ports = crate::channel::serial::list_ports()
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            let _ = tx.send(ports);
        })
        .ok();
    rx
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
