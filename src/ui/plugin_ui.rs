//! 插件相关的 App 集成：会话绑定、收发转发、会话内嵌的协议面板。

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::Instant;

use egui::RichText;

use crate::i18n::{Lang, tr};
use crate::plugin::{PluginManager, PluginOut, ui_bridge};
use crate::theme::Palette;

use super::Action;
use super::App;
use super::icons;
use super::state::{SessionState, plugin_tab_key};

/// 会话头部插件菜单需要的展示数据（在借用会话前算好）。
#[derive(Default)]
pub struct PluginMenuData {
    /// (plugin, protocol, 显示名)
    pub bound: Vec<(String, String, String)>,
    /// 可绑定但尚未绑定
    pub available: Vec<(String, String, String)>,
}

/// 协议显示名（自由函数，调用处通常只借得到 `PluginManager`）。
pub(crate) fn protocol_display(
    plugins: &PluginManager,
    plugin: &str,
    protocol: &str,
    lang: Lang,
) -> String {
    plugins
        .protocol_info(plugin, protocol)
        .map(|p| {
            if lang == Lang::En && !p.name_en.is_empty() {
                p.name_en.clone()
            } else {
                p.name_zh.clone()
            }
        })
        .unwrap_or_else(|| protocol.to_owned())
}

impl App {
    pub(crate) fn plugin_session_key(session_id: &str) -> u64 {
        let mut hasher = DefaultHasher::new();
        session_id.hash(&mut hasher);
        hasher.finish()
    }

    pub(crate) fn plugin_dir() -> PathBuf {
        crate::config::config_dir().join("plugins")
    }

    fn session_index_by_key(&self, key: u64) -> Option<usize> {
        self.sessions
            .iter()
            .position(|s| Self::plugin_session_key(&s.session.id) == key)
    }

    fn protocol_display(&self, plugin: &str, protocol: &str, lang: Lang) -> String {
        protocol_display(&self.plugins, plugin, protocol, lang)
    }

    /// 会话头部菜单的数据：已绑定 + 可绑定。
    pub(crate) fn plugin_menu_data(&self, idx: usize) -> PluginMenuData {
        let Some(session) = self.sessions.get(idx) else {
            return PluginMenuData::default();
        };
        let kind = session.session.kind.code();
        let bound: Vec<(String, String, String)> = session
            .session
            .plugins
            .iter()
            .map(|b| {
                (
                    b.plugin.clone(),
                    b.protocol.clone(),
                    self.protocol_display(&b.plugin, &b.protocol, self.lang),
                )
            })
            .collect();
        let available: Vec<(String, String, String)> = self
            .plugins
            .protocols()
            .into_iter()
            .filter(|(_, p)| PluginManager::supports(p, kind))
            .map(|(plugin, p)| {
                (
                    plugin.to_owned(),
                    p.id.clone(),
                    if self.lang == Lang::En && !p.name_en.is_empty() {
                        p.name_en.clone()
                    } else {
                        p.name_zh.clone()
                    },
                )
            })
            .filter(|(plugin, protocol, _)| {
                !bound
                    .iter()
                    .any(|(bp, bpr, _)| bp == plugin && bpr == protocol)
            })
            .collect();
        PluginMenuData { bound, available }
    }

    /// 会话打开后，把已启用的绑定挂到插件上。
    pub(crate) fn plugin_attach_session(&mut self, idx: usize) {
        let Some(session) = self.sessions.get(idx) else {
            return;
        };
        let key = Self::plugin_session_key(&session.session.id);
        let kind = session.session.kind.code().to_owned();
        let bindings: Vec<_> = session
            .session
            .plugins
            .iter()
            .filter(|b| b.enabled)
            .cloned()
            .collect();
        for binding in bindings {
            if let Err(e) = self.plugins.attach(
                &binding.plugin,
                &binding.protocol,
                key,
                &kind,
                &binding.config,
            ) {
                self.set_status(format!("插件 {}: {e}", binding.plugin));
            }
        }
        self.plugin_apply_out();
    }

    /// 会话关闭前保存插件状态并解绑。
    pub(crate) fn plugin_detach_session(&mut self, idx: usize) {
        let Some(session) = self.sessions.get(idx) else {
            return;
        };
        let key = Self::plugin_session_key(&session.session.id);
        let bindings: Vec<_> = session.session.plugins.clone();
        for binding in bindings {
            if let Some(saved) = self.plugins.save(&binding.plugin, &binding.protocol, key)
                && let Ok(value) = serde_json::from_str::<serde_json::Value>(&saved)
                && let Some(s) = self.sessions.get_mut(idx)
                && let Some(b) = s
                    .session
                    .plugins
                    .iter_mut()
                    .find(|b| b.plugin == binding.plugin && b.protocol == binding.protocol)
            {
                b.config = value;
            }
        }
    }

    /// 把本帧收到的数据转给绑定的协议，并执行插件产生的动作。
    pub(crate) fn plugin_pump(&mut self) {
        for idx in 0..self.sessions.len() {
            if self.sessions[idx].channel.is_none() {
                continue;
            }
            let frames = std::mem::take(&mut self.sessions[idx].plugin_rx);
            if frames.is_empty() {
                continue;
            }
            let key = Self::plugin_session_key(&self.sessions[idx].session.id);
            let bindings: Vec<_> = self.sessions[idx]
                .session
                .plugins
                .iter()
                .filter(|b| b.enabled)
                .cloned()
                .collect();
            for (data, peer) in frames {
                for binding in &bindings {
                    self.plugins.rx(
                        &binding.plugin,
                        &binding.protocol,
                        key,
                        &data,
                        peer.as_deref(),
                    );
                }
            }
        }
        self.plugin_apply_out();
    }

    /// 按 50ms 节拍推进插件定时器。
    pub(crate) fn plugin_tick(&mut self, _now: Instant) {
        if !self.plugin_tick_clock.due() {
            return;
        }
        let ms = crate::plugin::runtime::now_ms();
        for idx in 0..self.sessions.len() {
            if self.sessions[idx].channel.is_none() {
                continue;
            }
            let key = Self::plugin_session_key(&self.sessions[idx].session.id);
            let bindings: Vec<_> = self.sessions[idx]
                .session
                .plugins
                .iter()
                .filter(|b| b.enabled)
                .cloned()
                .collect();
            for binding in bindings {
                self.plugins
                    .tick(&binding.plugin, &binding.protocol, key, ms);
            }
        }
        self.plugin_apply_out();
    }

    /// 执行插件动作：发送数据、写日志、保存配置。
    pub(crate) fn plugin_apply_out(&mut self) {
        let out = self.plugins.take_out();
        if out.is_empty() {
            return;
        }
        let encoding = self.encoding.clone();
        for item in out {
            match item {
                PluginOut::Send { session, data } => {
                    if let Some(idx) = self.session_index_by_key(session) {
                        self.sessions[idx].send_bytes(&data, None, &encoding);
                    }
                }
                PluginOut::Log { message, .. } => self.set_status(message),
                PluginOut::FillSend { text } => {
                    if let Some(idx) = self.selected
                        && let Some(s) = self.sessions.get_mut(idx)
                    {
                        s.send_text = text;
                    }
                }
                PluginOut::SaveConfig {
                    plugin,
                    protocol,
                    session,
                    json,
                } => {
                    let Some(idx) = self.session_index_by_key(session) else {
                        continue;
                    };
                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&json)
                        && let Some(s) = self.sessions.get_mut(idx)
                        && let Some(b) = s
                            .session
                            .plugins
                            .iter_mut()
                            .find(|b| b.plugin == plugin && b.protocol == protocol)
                    {
                        b.config = value;
                    }
                }
            }
        }
    }

    /// 选中某个协议 tab（从会话头菜单点进来时用）。
    pub(crate) fn plugin_select_tab(&mut self, idx: usize, plugin: &str, protocol: &str) {
        if let Some(s) = self.sessions.get_mut(idx) {
            s.plugin_panel.tab = Some(plugin_tab_key(plugin, protocol));
            s.plugin_panel.open = true;
        }
    }
}

/// 会话面板里的协议区：一行 tab + 插件自己画的界面（可折叠、可拖高）。
///
/// 用自由函数而不是 `&mut self`，这样能同时借 `sessions[idx]` 与 `plugins`。
pub(crate) fn session_protocol_panel(
    ui: &mut egui::Ui,
    lang: Lang,
    palette: &Palette,
    s: &mut SessionState,
    plugins: &mut PluginManager,
) {
    let bindings: Vec<(String, String)> = s
        .session
        .plugins
        .iter()
        .filter(|b| b.enabled)
        .map(|b| (b.plugin.clone(), b.protocol.clone()))
        .collect();
    if bindings.is_empty() {
        return;
    }

    let keys: Vec<String> = bindings
        .iter()
        .map(|(p, pr)| plugin_tab_key(p, pr))
        .collect();
    let resolve = |tab: &Option<String>| -> usize {
        tab.as_ref()
            .and_then(|k| keys.iter().position(|x| x == k))
            .unwrap_or(0)
    };
    // 会话里存的 tab 失效（插件被卸载、绑定变了）时回到第一个
    if s.plugin_panel.tab.as_deref() != Some(keys[resolve(&s.plugin_panel.tab)].as_str()) {
        s.plugin_panel.tab = Some(keys[resolve(&s.plugin_panel.tab)].clone());
    }

    let connected = s.channel.is_some();
    let session_key = App::plugin_session_key(&s.session.id);
    let mut events = Vec::new();

    egui::Frame::new()
        .fill(palette.panel)
        .stroke(egui::Stroke::new(1.0, palette.border_soft))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                for (i, (plugin, protocol)) in bindings.iter().enumerate() {
                    let selected = i == resolve(&s.plugin_panel.tab);
                    let name = protocol_display(plugins, plugin, protocol, lang);
                    if ui
                        .selectable_label(selected, RichText::new(name).size(12.0))
                        .clicked()
                    {
                        s.plugin_panel.tab = Some(keys[i].clone());
                        s.plugin_panel.open = true;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let icon = if s.plugin_panel.open {
                        icons::chevron_up(palette.text_dim, icons::MENU)
                    } else {
                        icons::chevron_down(palette.text_dim, icons::MENU)
                    };
                    let tip = if s.plugin_panel.open {
                        "收起协议面板"
                    } else {
                        "展开协议面板"
                    };
                    if ui
                        .add(egui::Button::image(icon).frame(false))
                        .on_hover_text(tip)
                        .clicked()
                    {
                        s.plugin_panel.open = !s.plugin_panel.open;
                    }
                });
            });

            if !s.plugin_panel.open {
                return;
            }

            let cur = resolve(&s.plugin_panel.tab);
            let (plugin, protocol) = (bindings[cur].0.clone(), bindings[cur].1.clone());
            ui.add_space(4.0);
            // 固定高度开一个子 UI，保证拖拽条真的能改变可视高度
            let body_h = s.plugin_panel.height;
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), body_h),
                egui::Sense::hover(),
            );
            let mut body = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            egui::ScrollArea::vertical()
                .id_salt(("plugin_body", s.session.id.clone(), keys[cur].clone()))
                .auto_shrink([false, false])
                .show(&mut body, |ui| {
                    if !connected {
                        ui.label(
                            RichText::new("会话未连接：参数仍可编辑，连接后生效")
                                .size(11.0)
                                .color(palette.warn),
                        );
                    }
                    match plugins.ui(&plugin, &protocol, session_key) {
                        Some(tree) => ui_bridge::render(ui, palette, &tree, &mut events),
                        None => {
                            ui.label(
                                RichText::new("插件没有返回界面（可能已卸载或加载失败）")
                                    .size(11.0)
                                    .color(palette.text_dim),
                            );
                        }
                    }
                });

            // 底部拖拽条：调整面板高度
            ui.add_space(2.0);
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 7.0), egui::Sense::drag());
            let hot = resp.hovered() || resp.dragged();
            ui.painter().rect_filled(
                egui::Rect::from_center_size(rect.center(), egui::vec2(48.0, 3.0)),
                2.0,
                if hot { palette.accent } else { palette.border },
            );
            if hot {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if resp.dragged() {
                s.plugin_panel.height =
                    (s.plugin_panel.height + resp.drag_delta().y).clamp(120.0, 560.0);
            }
        });

    let cur = resolve(&s.plugin_panel.tab);
    for event in events {
        if let Ok(value) = serde_json::to_value(&event) {
            plugins.event(&bindings[cur].0, &bindings[cur].1, session_key, &value);
        }
    }
}

/// 会话头部的插件菜单（自由函数：调用处已经借用了 `sessions`，不能再借 `self`）。
pub(crate) fn header_menu(
    ui: &mut egui::Ui,
    lang: Lang,
    palette: &Palette,
    session_idx: usize,
    data: &PluginMenuData,
    actions: &mut Vec<Action>,
) {
    ui.menu_button(RichText::new(tr(lang, "plugins")).size(11.0), |ui| {
        if data.bound.is_empty() {
            ui.label(
                RichText::new("未绑定插件协议")
                    .size(11.0)
                    .color(palette.text_dim),
            );
        }
        for (plugin, protocol, name) in &data.bound {
            ui.horizontal(|ui| {
                if ui.button(name).clicked() {
                    actions.push(Action::PluginOpenPanel {
                        session: session_idx,
                        plugin: plugin.clone(),
                        protocol: protocol.clone(),
                    });
                    ui.close_menu();
                }
                if ui.button(tr(lang, "delete")).clicked() {
                    actions.push(Action::PluginUnbind {
                        session: session_idx,
                        plugin: plugin.clone(),
                        protocol: protocol.clone(),
                    });
                    ui.close_menu();
                }
            });
        }
        if !data.available.is_empty() {
            ui.separator();
            for (plugin, protocol, name) in &data.available {
                if ui.button(format!("绑定 {name}")).clicked() {
                    actions.push(Action::PluginBind {
                        session: session_idx,
                        plugin: plugin.clone(),
                        protocol: protocol.clone(),
                    });
                    ui.close_menu();
                }
            }
        }
        ui.separator();
        if ui.button(tr(lang, "plugin_manager")).clicked() {
            actions.push(Action::OpenPlugins);
            ui.close_menu();
        }
    });
}
