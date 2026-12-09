//! 通用 UI 小组件：徽标、字段块、分区标题。

use egui::{RichText, Ui};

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

/// 危险操作按钮（红字）。
pub fn danger_button(ui: &mut Ui, palette: &Palette, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(palette.err)))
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
