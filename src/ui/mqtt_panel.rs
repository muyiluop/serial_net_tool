//! MQTT 运行期面板（对应 Python 版 ui/mqtt_panel.py）：
//! 发布目标、运行期订阅管理、遗嘱（LWT）。

use egui::{RichText, Ui};

use crate::channel::Channel;
use crate::i18n::{Lang, tr};
use crate::model::Subscription;
use crate::theme::Palette;

use super::state::MqttUi;
use super::widgets::{dim_label, field, qos_combo};

/// 返回是否有配置变化（用于持久化）。
pub fn show(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    mqtt: &mut MqttUi,
    channel: Option<&Channel>,
) -> bool {
    let mut changed = false;
    ui.push_id("mqtt_panel", |ui| {
        egui::Frame::new()
            .fill(palette.panel)
            .stroke(egui::Stroke::new(1.0, palette.border_soft))
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                // ---- 发布 ----
                ui.label(RichText::new(tr(lang, "mqtt_publish")).size(12.0).strong());
                ui.horizontal_wrapped(|ui| {
                    field(ui, tr(lang, "mqtt_topic"), |ui| {
                        let before = mqtt.publish_topic.clone();
                        ui.add_sized(
                            [240.0, 22.0],
                            egui::TextEdit::singleline(&mut mqtt.publish_topic)
                                .hint_text("sensor/cmd"),
                        );
                        changed |= before != mqtt.publish_topic;
                    });
                    field(ui, tr(lang, "qos"), |ui| {
                        let before = mqtt.publish_qos;
                        qos_combo(ui, egui::Id::new("pub_qos"), &mut mqtt.publish_qos);
                        changed |= before != mqtt.publish_qos;
                    });
                    field(ui, "", |ui| {
                        changed |= ui
                            .checkbox(&mut mqtt.publish_retain, tr(lang, "mqtt_retain"))
                            .changed();
                    });
                });
                if changed && let Some(channel) = channel {
                    channel.set_publish(
                        mqtt.publish_topic.clone(),
                        mqtt.publish_qos,
                        mqtt.publish_retain,
                    );
                }

                ui.add_space(4.0);
                super::widgets::hline(ui, palette);
                ui.add_space(4.0);

                // ---- 订阅 ----
                ui.label(
                    RichText::new(tr(lang, "mqtt_subscribe"))
                        .size(12.0)
                        .strong(),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.add_sized(
                        [220.0, 22.0],
                        egui::TextEdit::singleline(&mut mqtt.sub_topic).hint_text("sensor/#"),
                    );
                    qos_combo(ui, egui::Id::new("sub_qos"), &mut mqtt.sub_qos);
                    if ui.button(tr(lang, "mqtt_add_sub")).clicked() {
                        let topic = mqtt.sub_topic.trim().to_owned();
                        if !topic.is_empty() {
                            if !mqtt.subscriptions.iter().any(|s| s.topic == topic) {
                                mqtt.subscriptions.push(Subscription {
                                    topic: topic.clone(),
                                    qos: mqtt.sub_qos,
                                });
                            }
                            if let Some(channel) = channel {
                                channel.subscribe(topic, mqtt.sub_qos);
                            }
                            mqtt.sub_topic.clear();
                            changed = true;
                        }
                    }
                });

                let mut remove: Option<String> = None;
                egui::ScrollArea::vertical()
                    .id_salt("subs_list")
                    .max_height(96.0)
                    .show(ui, |ui| {
                        if mqtt.subscriptions.is_empty() {
                            dim_label(ui, "—");
                        }
                        for sub in &mqtt.subscriptions {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").size(8.0).color(palette.info));
                                ui.label(RichText::new(&sub.topic).monospace().size(12.0));
                                dim_label(ui, &format!("QoS {}", sub.qos));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("✕").clicked() {
                                            remove = Some(sub.topic.clone());
                                        }
                                    },
                                );
                            });
                        }
                    });
                if let Some(topic) = remove {
                    mqtt.subscriptions.retain(|s| s.topic != topic);
                    if let Some(channel) = channel {
                        channel.unsubscribe(topic);
                    }
                    changed = true;
                }

                ui.add_space(4.0);
                super::widgets::hline(ui, palette);
                ui.add_space(4.0);

                // ---- 遗嘱 ----
                ui.label(RichText::new(tr(lang, "mqtt_lwt")).size(12.0).strong());
                ui.horizontal_wrapped(|ui| {
                    changed |= ui
                        .checkbox(&mut mqtt.lwt_enable, tr(lang, "mqtt_lwt_enable"))
                        .changed();
                    field(ui, tr(lang, "mqtt_topic"), |ui| {
                        let before = mqtt.lwt_topic.clone();
                        ui.add_sized(
                            [220.0, 22.0],
                            egui::TextEdit::singleline(&mut mqtt.lwt_topic),
                        );
                        changed |= before != mqtt.lwt_topic;
                    });
                    field(ui, tr(lang, "mqtt_payload"), |ui| {
                        let before = mqtt.lwt_payload.clone();
                        ui.add_sized(
                            [220.0, 22.0],
                            egui::TextEdit::singleline(&mut mqtt.lwt_payload),
                        );
                        changed |= before != mqtt.lwt_payload;
                    });
                    field(ui, tr(lang, "qos"), |ui| {
                        let before = mqtt.lwt_qos;
                        qos_combo(ui, egui::Id::new("lwt_qos"), &mut mqtt.lwt_qos);
                        changed |= before != mqtt.lwt_qos;
                    });
                    field(ui, "", |ui| {
                        changed |= ui
                            .checkbox(&mut mqtt.lwt_retain, tr(lang, "mqtt_retain"))
                            .changed();
                    });
                });
                if mqtt.lwt_enable {
                    dim_label(ui, tr(lang, "mqtt_lwt_hint"));
                }
            });
    });
    changed
}
