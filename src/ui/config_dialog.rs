//! 连接配置弹框：按会话类型展示连接参数，保存后写回会话配置。

use egui::RichText;

use crate::i18n::{Lang, tr};
use crate::model::ChannelKind;
use crate::theme::Palette;

use super::config_form;
use super::icons;
use super::params::Params;

pub struct ConfigDialogState {
    pub session: usize,
    pub kind: ChannelKind,
    pub name: String,
    pub params: Params,
    pub is_new: bool,
    pub connect_after: bool,
    pub error: Option<String>,
}

pub enum Outcome {
    None,
    Cancel,
    Save { connect: bool },
}

/// 渲染配置弹框（模态，Esc/点击遮罩取消）。
pub fn show(
    ctx: &egui::Context,
    lang: Lang,
    palette: &Palette,
    state: &mut ConfigDialogState,
    ports: &[String],
) -> Outcome {
    let mut outcome = Outcome::None;
    let title = format!(
        "{} · {}",
        tr(lang, "config_title"),
        tr(lang, state.kind.label_key())
    );

    let modal = egui::Modal::new(egui::Id::new(("config_dialog", state.session)))
        .backdrop_color(palette.window.gamma_multiply(0.6))
        .show(ctx, |ui| {
            ui.set_width(600.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(14.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::image(icons::close(
                            palette.text_dim,
                            icons::TOOLBAR,
                        )))
                        .on_hover_text(tr(lang, "cancel"))
                        .clicked()
                    {
                        outcome = Outcome::Cancel;
                    }
                });
            });
            ui.separator();
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                ui.label(tr(lang, "name"));
                ui.add_sized(
                    [340.0, 22.0],
                    egui::TextEdit::singleline(&mut state.name)
                        .hint_text(tr(lang, "name_placeholder")),
                );
            });
            ui.add_space(8.0);

            egui::Frame::new()
                .fill(palette.panel_alt)
                .stroke(egui::Stroke::new(1.0, palette.border_soft))
                .corner_radius(egui::CornerRadius::same(4))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("config_dialog_scroll")
                        .max_height(360.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            config_form::show(
                                ui,
                                lang,
                                state.kind,
                                &mut state.params,
                                true,
                                ports,
                                "config_dialog",
                            );
                        });
                });

            if state.kind == ChannelKind::Mqtt {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr(lang, "config_mqtt_hint"))
                        .size(11.0)
                        .color(palette.text_dim),
                );
            }

            if let Some(error) = state.error.clone() {
                ui.add_space(4.0);
                ui.label(RichText::new(error).size(11.5).color(palette.err));
            }

            ui.add_space(10.0);
            if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter)) {
                outcome = save(state, lang, true);
            }
            ui.horizontal(|ui| {
                let buttons_w = 76.0 + 116.0 + 8.0 * 3.0 + 90.0;
                ui.add_space((ui.available_width() - buttons_w).max(0.0));
                if ui.button(tr(lang, "cancel")).clicked() {
                    outcome = Outcome::Cancel;
                }
                if ui
                    .add(egui::Button::new(tr(lang, "save_btn")).min_size(egui::vec2(76.0, 26.0)))
                    .clicked()
                {
                    outcome = save(state, lang, state.connect_after);
                }
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(tr(lang, "config_save_connect"))
                                .color(palette.accent_text),
                        )
                        .fill(palette.primary)
                        .min_size(egui::vec2(116.0, 26.0)),
                    )
                    .clicked()
                {
                    outcome = save(state, lang, true);
                }
            });
        });

    // 仅 Esc 关闭；点击遮罩不关闭，避免误触丢失编辑
    let _ = &modal;
    if matches!(outcome, Outcome::None)
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        return Outcome::Cancel;
    }
    outcome
}

fn save(state: &mut ConfigDialogState, lang: Lang, connect: bool) -> Outcome {
    match state.params.validate(state.kind) {
        Ok(()) => Outcome::Save { connect },
        Err(key) => {
            state.error = Some(tr(lang, key).to_owned());
            Outcome::None
        }
    }
}
