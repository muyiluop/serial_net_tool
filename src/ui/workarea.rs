//! 会话工作区：通信日志与协议插件面板共用同一块区域，用标签页切换。
//!
//! 之前插件面板单独占一条固定高度的区域（可拖高、可折叠），会把通信日志挤小；
//! 改成标签页后两者互不挤占：选中谁，谁就占满整块区域。

use egui::{RichText, Ui};

use crate::i18n::{Lang, tr};
use crate::plugin::PluginManager;
use crate::theme::Palette;

use super::state::{SessionState, plugin_tab_key};
use super::{Action, plugin_ui, send_recv, widgets};

/// 渲染工作区：一行标签（日志 + 已绑定的协议插件）+ 内容区。
pub fn show(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    s: &mut SessionState,
    plugins: &mut PluginManager,
    actions: &mut Vec<Action>,
) {
    let bindings: Vec<(String, String)> = s
        .session
        .plugins
        .iter()
        .filter(|b| b.enabled)
        .map(|b| (b.plugin.clone(), b.protocol.clone()))
        .collect();

    // 选中的插件在绑定列表里的下标；None / 失效的键都落回日志页
    let selected = s.plugin_panel.tab.as_ref().and_then(|key| {
        bindings
            .iter()
            .position(|(p, pr)| &plugin_tab_key(p, pr) == key)
    });
    s.plugin_panel.tab = selected.map(|i| plugin_tab_key(&bindings[i].0, &bindings[i].1));

    // ---- 标签行：插件在前，通信日志永远排最后 ----
    ui.horizontal(|ui| {
        for (i, (plugin, protocol)) in bindings.iter().enumerate() {
            let name = plugin_ui::protocol_display(plugins, plugin, protocol, lang);
            if ui
                .selectable_label(selected == Some(i), RichText::new(name).size(12.0))
                .clicked()
            {
                s.plugin_panel.tab = Some(plugin_tab_key(plugin, protocol));
            }
        }
        if ui
            .selectable_label(
                selected.is_none(),
                RichText::new(tr(lang, "log_tab")).size(12.0),
            )
            .clicked()
        {
            s.plugin_panel.tab = None;
        }
    });
    ui.add_space(2.0);
    widgets::hline(ui, palette);
    ui.add_space(3.0);

    // ---- 内容区：占满剩余高度 ----
    match selected {
        None => send_recv::log_panel(ui, lang, palette, s, actions),
        Some(i) => {
            let (plugin, protocol) = bindings[i].clone();
            plugin_ui::protocol_body(ui, lang, palette, &plugin, &protocol, s, plugins);
        }
    }
}
