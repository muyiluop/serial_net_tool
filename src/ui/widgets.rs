//! 通用 UI 小组件：徽标、字段块、分区标题。

use egui::{Color32, RichText, Ui};

use crate::model::ChannelStatus;
use crate::theme::Palette;

/// 状态胶囊徽标。
pub fn status_badge(ui: &mut Ui, palette: &Palette, status: ChannelStatus, label: &str) {
    let fg = palette.status_color(status);
    let bg = palette.badge_bg(status);
    egui::Frame::new()
        .fill(bg)
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(label).color(fg).size(11.5));
        });
}

/// 「上标签 + 下控件」的紧凑字段块。
pub fn field(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.add_space(-2.0);
        ui.label(
            RichText::new(label)
                .size(11.0)
                .color(ui.visuals().weak_text_color()),
        );
        add(ui);
    });
}

/// 水平分隔线。
pub fn hline(ui: &mut Ui, palette: &Palette) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, palette.sep);
}

/// 主按钮（实心强调色）。
pub fn primary_button(ui: &mut Ui, palette: &Palette, text: &str) -> egui::Response {
    let button =
        egui::Button::new(RichText::new(text).color(palette.accent_text)).fill(palette.primary);
    ui.add(button)
}

/// 暗色提示文字。
pub fn dim_label(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(11.0)
            .color(ui.visuals().weak_text_color()),
    );
}

/// 折线文本：让长文本不撑破侧栏。
pub fn truncated(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count > max_chars {
        let mut s: String = text.chars().take(max_chars).collect();
        s.push('…');
        s
    } else {
        text.to_owned()
    }
    .to_owned()
}

/// QOS 下拉（0/1/2）。
pub fn qos_combo(ui: &mut Ui, id: egui::Id, value: &mut u8) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .width(56.0)
        .selected_text(value.to_string())
        .show_ui(ui, |ui| {
            for q in 0u8..=2 {
                if ui.selectable_value(value, q, q.to_string()).clicked() {
                    changed = true;
                }
            }
        });
    changed
}

/// 工具条用的矢量小图标（避免依赖字体里是否收录某个符号）。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Clear,
    Export,
    Wrap,
    Record,
    File,
}

/// 22×22 图标按钮，带 tooltip 与激活态。
pub fn icon_button(
    ui: &mut Ui,
    palette: &Palette,
    icon: Icon,
    tooltip: &str,
    active: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(26.0, 22.0), egui::Sense::click());
    if active {
        ui.painter().rect_filled(rect, 3.0, palette.sel_bg);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 3.0, palette.sel_hover);
    }
    let color = if active {
        palette.accent
    } else {
        palette.text_dim
    };
    icon_image(icon, color).paint_at(ui, rect.shrink(6.0));
    response.on_hover_text(tooltip)
}

fn icon_image(icon: Icon, color: Color32) -> egui::Image<'static> {
    use super::icons;
    match icon {
        Icon::Play => icons::play(color, icons::TOOLBAR),
        Icon::Pause => icons::pause(color, icons::TOOLBAR),
        Icon::Clear => icons::trash(color, icons::TOOLBAR),
        Icon::Export => icons::download(color, icons::TOOLBAR),
        Icon::Wrap => icons::wrap(color, icons::TOOLBAR),
        Icon::Record => icons::bookmark(color, icons::TOOLBAR),
        Icon::File => icons::file(color, icons::TOOLBAR),
    }
}
