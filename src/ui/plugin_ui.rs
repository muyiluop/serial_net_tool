//! 插件相关的 App 集成：会话绑定、收发转发、协议面板。

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::Instant;

use egui::RichText;

use crate::i18n::{Lang, tr};
use crate::plugin::{PluginManager, PluginOut, ui_bridge};
use crate::theme::Palette;

use super::App;
use super::Action;

/// 打开着的协议面板。
#[derive(Clone, Debug)]
pub struct PluginPanel {
    /// 会话 id（不是索引，会话可增删）。
    pub session: String,
    pub plugin: String,
    pub protocol: String,
}

/// 会话头部插件菜单需要的展示数据（在借用会话前算好）。
#[derive(Default)]
pub struct PluginMenuData {
    /// (plugin, protocol, 显示名)
    pub bound: Vec<(String, String, String)>,
    /// 可绑定但尚未绑定
    pub available: Vec<(String, String, String)>,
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
        self.plugins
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
            if let Err(e) =
                self.plugins
                    .attach(&binding.plugin, &binding.protocol, key, &kind, &binding.config)
            {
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

    /// 所有打开的协议面板窗口。
    pub(crate) fn plugin_windows(&mut self, ctx: &egui::Context) {
        let palette = self.palette;
        let mut closed: Vec<usize> = Vec::new();
        for i in 0..self.plugin_panels.len() {
            let panel = self.plugin_panels[i].clone();
            let Some(session_idx) = self
                .sessions
                .iter()
                .position(|s| s.session.id == panel.session)
            else {
                closed.push(i);
                continue;
            };
            let key = Self::plugin_session_key(&panel.session);
            let title = self.protocol_display(&panel.plugin, &panel.protocol, self.lang);
            let session_name = self.sessions[session_idx].session.name.clone();
            let connected = self.sessions[session_idx].channel.is_some();
            let mut open = true;
            let mut events = Vec::new();
            egui::Window::new(format!("{title} · {session_name}"))
                .id(egui::Id::new((
                    "plugin_panel",
                    &panel.plugin,
                    &panel.protocol,
                    &panel.session,
                )))
                .open(&mut open)
                .resizable(true)
                .collapsible(false)
                .min_width(420.0)
                .default_width(420.0)
                .show(ctx, |ui| {
                    let max_height = (ctx.screen_rect().height() * 0.7).max(280.0);
                    egui::ScrollArea::vertical()
                        .max_height(max_height)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if !connected {
                                ui.label(
                                    RichText::new("会话未连接：配置仍可编辑，引擎未运行")
                                        .size(11.0)
                                        .color(palette.warn),
                                );
                            }
                            if let Some(tree) = self.plugins.ui(&panel.plugin, &panel.protocol, key) {
                                ui_bridge::render(ui, &palette, &tree, &mut events);
                            } else {
                                ui.label(RichText::new("插件没有返回界面").color(palette.text_dim));
                            }
                        });
                });
            for event in events {
                if let Ok(value) = serde_json::to_value(&event) {
                    self.plugins
                        .event(&panel.plugin, &panel.protocol, key, &value);
                }
            }
            self.plugin_apply_out();
            if !open {
                closed.push(i);
            }
        }
        for i in closed.into_iter().rev() {
            self.plugin_panels.remove(i);
        }
    }

    pub(crate) fn plugin_open_panel(&mut self, session: &str, plugin: &str, protocol: &str) {
        if self
            .plugin_panels
            .iter()
            .any(|p| p.session == session && p.plugin == plugin && p.protocol == protocol)
        {
            return;
        }
        self.plugin_panels.push(PluginPanel {
            session: session.to_owned(),
            plugin: plugin.to_owned(),
            protocol: protocol.to_owned(),
        });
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
