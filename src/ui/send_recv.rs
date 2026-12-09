//! 收发工作区（对应 Python 版 ui/recv_send.py）：
//! 通信日志 + 发送编辑 + 定时发送 + 文件分块发送 + 流量统计 + 搜索。

use egui::text::{LayoutJob, TextFormat};
use egui::{FontId, RichText, Ui};

use crate::i18n::{Lang, tr};
use crate::logs::Direction;
use crate::theme::Palette;
use crate::util;

use super::Action;
use super::state::{DataMode, DirFilter, SessionState};
use super::widgets::{danger_button, dim_label, hline};

const ROW_HEIGHT: f32 = 18.0;

/// 日志工具条 + 通信日志（占满剩余高度）。
pub fn log_panel(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    s: &mut SessionState,
    actions: &mut Vec<Action>,
) {
    ui.push_id(("log", s.session.id.clone()), |ui| {
        // 快捷键：Ctrl+L 清空 / Ctrl+E 导出 / Ctrl+F 聚焦搜索
        let (clear, export, focus) = ui.input(|i| {
            (
                i.modifiers.ctrl && i.key_pressed(egui::Key::L),
                i.modifiers.ctrl && i.key_pressed(egui::Key::E),
                i.modifiers.ctrl && i.key_pressed(egui::Key::F),
            )
        });
        if clear {
            s.clear_log();
        }
        if export {
            actions.push(Action::OpenExport);
        }
        if focus {
            ui.memory_mut(|m| m.request_focus(search_id(&s.session.id)));
        }
        log_toolbar(ui, lang, palette, s, actions);
        ui.add_space(2.0);
        log_view(ui, lang, palette, s);
    });
}

/// 发送区（固定在会话视图底部）。
pub fn send_panel(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    encoding: &str,
    s: &mut SessionState,
    actions: &mut Vec<Action>,
) {
    ui.push_id(("send", s.session.id.clone()), |ui| {
        send_area(ui, lang, palette, encoding, s, actions);
    });
}

// ==================== 日志工具条 ====================

fn log_toolbar(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    s: &mut SessionState,
    actions: &mut Vec<Action>,
) {
    let wide = ui.available_width() > 640.0;
    let stats = format!("RX {}  ·  TX {}", s.log.rx_bytes(), s.log.tx_bytes());

    ui.horizontal_wrapped(|ui| {
        dim_label(ui, tr(lang, "display"));
        if ui
            .selectable_label(s.display_mode == DataMode::Ascii, "ASCII")
            .clicked()
        {
            s.display_mode = DataMode::Ascii;
            s.refresh_search();
        }
        if ui
            .selectable_label(s.display_mode == DataMode::Hex, "HEX")
            .clicked()
        {
            s.display_mode = DataMode::Hex;
            s.refresh_search();
        }
        ui.separator();
        ui.checkbox(&mut s.show_timestamp, tr(lang, "timestamp"));
        ui.checkbox(&mut s.autoscroll, tr(lang, "auto_scroll"));
        ui.separator();
        dim_label(ui, tr(lang, "log_filter"));
        egui::ComboBox::from_id_salt("log_filter_combo")
            .width(88.0)
            .selected_text(tr(lang, s.filter.label_key()))
            .show_ui(ui, |ui| {
                for filter in [DirFilter::Both, DirFilter::Tx, DirFilter::Rx] {
                    ui.selectable_value(&mut s.filter, filter, tr(lang, filter.label_key()));
                }
            });
        if wide {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(&stats)
                        .monospace()
                        .size(11.0)
                        .color(palette.text_dim),
                );
            });
        }
    });

    ui.horizontal_wrapped(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(&mut s.search)
                .hint_text(tr(lang, "log_search"))
                .desired_width(150.0)
                .id(search_id(&s.session.id)),
        );
        if edit.changed() {
            s.refresh_search();
        }
        if ui
            .button("▲")
            .on_hover_text(tr(lang, "log_search_prev"))
            .clicked()
        {
            search_step(s, false);
        }
        if ui
            .button("▼")
            .on_hover_text(tr(lang, "log_search_next"))
            .clicked()
        {
            search_step(s, true);
        }
        if !s.search.is_empty() {
            dim_label(
                ui,
                &format!(
                    "{}/{}",
                    s.search_cursor.min(s.search_hits.len()),
                    s.search_hits.len()
                ),
            );
        }
        ui.separator();
        let pause_text = if s.paused {
            tr(lang, "log_resume")
        } else {
            tr(lang, "log_pause")
        };
        if ui.selectable_label(s.paused, pause_text).clicked() {
            s.paused = !s.paused;
            if s.paused {
                s.pause_snapshot = Some(s.log.len());
            } else {
                s.pause_snapshot = None;
                s.pending_while_paused = 0;
            }
        }
        if ui.button(tr(lang, "clear")).clicked() {
            s.clear_log();
        }
        if ui.button(tr(lang, "export_log")).clicked() {
            actions.push(Action::OpenExport);
        }
        // 宽屏：把换行/上限并入第二行，整体少一行
        if wide {
            ui.separator();
            ui.checkbox(&mut s.wrap, tr(lang, "log_wrap"));
            dim_label(ui, tr(lang, "log_max_lines"));
            let mut max_lines = s.max_lines as u64;
            if ui
                .add(
                    egui::DragValue::new(&mut max_lines)
                        .range(100..=200000)
                        .speed(100.0),
                )
                .changed()
            {
                s.max_lines = max_lines as usize;
                s.log.set_max_lines(s.max_lines);
            }
        }
    });

    // 窄窗口才需要第三行；宽屏把统计并入第一行，减少一行高度
    if !wide {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut s.wrap, tr(lang, "log_wrap"));
            dim_label(ui, tr(lang, "log_max_lines"));
            let mut max_lines = s.max_lines as u64;
            if ui
                .add(
                    egui::DragValue::new(&mut max_lines)
                        .range(100..=200000)
                        .speed(100.0),
                )
                .changed()
            {
                s.max_lines = max_lines as usize;
                s.log.set_max_lines(s.max_lines);
            }
            ui.label(
                RichText::new(&stats)
                    .monospace()
                    .size(11.0)
                    .color(palette.text_dim),
            );
            if s.paused && s.pending_while_paused > 0 {
                ui.label(
                    RichText::new(format!("+{}", s.pending_while_paused))
                        .size(11.0)
                        .color(palette.warn),
                );
            }
        });
    }
}

fn search_id(session_id: &str) -> egui::Id {
    egui::Id::new(("log_search", session_id))
}

fn search_step(s: &mut SessionState, forward: bool) {
    if s.search_hits.is_empty() {
        s.refresh_search();
        return;
    }
    if forward {
        s.search_cursor = (s.search_cursor + 1) % s.search_hits.len();
    } else {
        s.search_cursor = if s.search_cursor == 0 {
            s.search_hits.len() - 1
        } else {
            s.search_cursor - 1
        };
    }
    s.scroll_to_row = Some(s.search_hits[s.search_cursor]);
}

// ==================== 日志渲染 ====================

fn row_job(
    ui: &Ui,
    lang: Lang,
    palette: &Palette,
    rec: &crate::logs::LogRecord,
    show_ts: bool,
    search: &str,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mono = FontId::monospace(12.5);
    let (tx_color, rx_color) = palette.direction_colors();
    let dir_color = match rec.direction {
        Direction::Tx => tx_color,
        Direction::Rx => rx_color,
        Direction::Sys => palette.text_dim,
    };

    if show_ts {
        job.append(
            &format!("{} ", util::format_hms(&rec.ts)),
            0.0,
            TextFormat {
                font_id: mono.clone(),
                color: palette.text_dim,
                ..Default::default()
            },
        );
    }
    job.append(
        match rec.direction {
            Direction::Tx => tr(lang, "tx_tag"),
            Direction::Rx => tr(lang, "rx_tag"),
            Direction::Sys => "SYS",
        },
        0.0,
        TextFormat {
            font_id: mono.clone(),
            color: dir_color,
            ..Default::default()
        },
    );
    if !rec.peer.is_empty() {
        job.append(
            &format!(" @{}", rec.peer),
            0.0,
            TextFormat {
                font_id: mono.clone(),
                color: palette.text_dim,
                ..Default::default()
            },
        );
    }
    if !rec.topic.is_empty() {
        job.append(
            &format!(" #{}", rec.topic),
            0.0,
            TextFormat {
                font_id: mono.clone(),
                color: palette.info,
                ..Default::default()
            },
        );
    }
    job.append(
        " ",
        0.0,
        TextFormat {
            font_id: mono.clone(),
            color: dir_color,
            ..Default::default()
        },
    );

    // 正文 + 搜索高亮
    let needle = search.trim().to_lowercase();
    if needle.is_empty() {
        job.append(
            &rec.text,
            0.0,
            TextFormat {
                font_id: mono,
                color: dir_color,
                ..Default::default()
            },
        );
    } else {
        let lower = rec.text.to_lowercase();
        let mut start = 0usize;
        let mut cursor = 0usize;
        while cursor + needle.len() <= lower.len() {
            if lower[cursor..].starts_with(&needle) {
                if cursor > start {
                    job.append(
                        &rec.text[start..cursor],
                        0.0,
                        TextFormat {
                            font_id: mono.clone(),
                            color: dir_color,
                            ..Default::default()
                        },
                    );
                }
                let end = cursor + needle.len();
                job.append(
                    &rec.text[cursor..end],
                    0.0,
                    TextFormat {
                        font_id: mono.clone(),
                        color: palette.text_inv,
                        background: palette.accent.gamma_multiply(0.55),
                        ..Default::default()
                    },
                );
                cursor = end;
                start = end;
            } else {
                cursor += 1;
            }
        }
        if start < rec.text.len() {
            job.append(
                &rec.text[start..],
                0.0,
                TextFormat {
                    font_id: mono,
                    color: dir_color,
                    ..Default::default()
                },
            );
        }
    }
    let _ = ui;
    job
}

fn log_view(ui: &mut Ui, lang: Lang, palette: &Palette, s: &mut SessionState) {
    let visible = s.visible_rows();
    let frame = egui::Frame::new()
        .fill(palette.log_bg)
        .stroke(egui::Stroke::new(1.0, palette.border_soft))
        .corner_radius(egui::CornerRadius::same(3))
        .inner_margin(egui::Margin::symmetric(6, 4));

    let area = egui::vec2(ui.available_width(), ui.available_height().max(80.0));
    ui.allocate_ui_with_layout(area, egui::Layout::top_down(egui::Align::Min), |ui| {
        frame.show(ui, |ui| {
            ui.set_min_size(egui::vec2(ui.available_width(), ui.available_height()));
            if visible.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(tr(lang, "empty_log"))
                                .size(12.5)
                                .color(palette.text_dim),
                        );
                        if !s.could_send() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(tr(lang, "empty_hint_short"))
                                    .size(11.0)
                                    .color(palette.text_dim.gamma_multiply(0.8)),
                            );
                        }
                    });
                });
                return;
            }

            if s.wrap {
                // 换行模式：渲染最后 800 行（避免 5000 行 × 多行布局开销）
                let start = visible.len().saturating_sub(800);
                let mut area = egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(s.autoscroll);
                if let Some(row) = s.scroll_to_row.take()
                    && let Some(pos) = visible.iter().position(|&i| i == row)
                {
                    area = area.vertical_scroll_offset((pos.saturating_sub(4)) as f32 * 34.0);
                }
                area.show(ui, |ui| {
                    for &idx in &visible[start..] {
                        let rec = &s.log.all()[idx];
                        let job = row_job(ui, lang, palette, rec, s.show_timestamp, &s.search);
                        ui.add(
                            egui::Label::new(job)
                                .wrap_mode(egui::TextWrapMode::Wrap)
                                .selectable(true),
                        );
                    }
                });
            } else {
                let mut area = egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(s.autoscroll);
                if let Some(row) = s.scroll_to_row.take()
                    && let Some(pos) = visible.iter().position(|&i| i == row)
                {
                    area = area.vertical_scroll_offset((pos.saturating_sub(4)) as f32 * ROW_HEIGHT);
                }
                area.show_rows(ui, ROW_HEIGHT, visible.len(), |ui, range| {
                    for row in range {
                        let idx = visible[row];
                        let rec = &s.log.all()[idx];
                        let job = row_job(ui, lang, palette, rec, s.show_timestamp, &s.search);
                        ui.add(
                            egui::Label::new(job)
                                .wrap_mode(egui::TextWrapMode::Truncate)
                                .selectable(true),
                        );
                    }
                });
            }
        });
    });
}

// ==================== 发送区 ====================

fn send_area(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    encoding: &str,
    s: &mut SessionState,
    actions: &mut Vec<Action>,
) {
    let screen = ui.ctx().screen_rect().size();
    let metrics = super::layout::Metrics::from(screen);
    let compact = ui.available_width() < 620.0 || screen.y < 700.0;
    let margin = if compact {
        egui::Margin::symmetric(8, 6)
    } else {
        egui::Margin::symmetric(10, 8)
    };

    egui::Frame::new()
        .fill(palette.panel_alt)
        .corner_radius(egui::CornerRadius::same(5))
        .inner_margin(margin)
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(palette.sunken)
                .stroke(egui::Stroke::new(1.0, palette.border))
                .corner_radius(egui::CornerRadius::same(3))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.add_sized(
                        [ui.available_width(), metrics.send_text_height()],
                        egui::TextEdit::multiline(&mut s.send_text)
                            .font(egui::TextStyle::Monospace)
                            .hint_text(tr(lang, "send_placeholder")),
                    );
                });

            ui.add_space(4.0);

            // 参数行（窄窗口自动换行）
            ui.horizontal_wrapped(|ui| {
                mode_controls(ui, lang, s);
                ui.separator();
                timer_controls(ui, lang, s);
                peer_controls(ui, lang, s);
            });
            // 操作行：左侧字节数，右侧按钮（窄窗口也不拆散主操作）
            ui.horizontal(|ui| {
                let count = util::count_bytes(&s.send_text, s.tx_mode.code(), encoding);
                dim_label(ui, &format!("{} {} B", tr(lang, "bytes"), count));
                if !s.last_error.is_empty()
                    && danger_button(ui, palette, &format!("⚠ {}", s.last_error)).clicked()
                {
                    s.last_error.clear();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    send_button(ui, lang, palette, encoding, s, actions);
                    file_button(ui, lang, s, actions);
                    record_button(ui, lang, s, actions);
                });
            });

            if s.file.data.is_some() {
                file_row(ui, lang, palette, encoding, s);
            }
        });

    // 快捷键
    let send_shortcut = ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter));
    if send_shortcut
        && s.could_send()
        && let Err(e) = s.send_current(encoding)
    {
        actions.push(Action::Status(e));
    }
}

fn mode_controls(ui: &mut Ui, lang: Lang, s: &mut SessionState) {
    dim_label(ui, tr(lang, "mode"));
    if ui
        .selectable_label(s.tx_mode == DataMode::Ascii, "ASCII")
        .clicked()
    {
        s.tx_mode = DataMode::Ascii;
    }
    if ui
        .selectable_label(s.tx_mode == DataMode::Hex, "HEX")
        .clicked()
    {
        s.tx_mode = DataMode::Hex;
    }
}

fn timer_controls(ui: &mut Ui, lang: Lang, s: &mut SessionState) {
    ui.checkbox(&mut s.periodic, tr(lang, "periodic"));
    ui.add(
        egui::DragValue::new(&mut s.interval_ms)
            .range(100..=60000)
            .speed(50.0)
            .suffix(" ms"),
    );
    let timer_text = if s.timer_running {
        tr(lang, "stop_timer")
    } else {
        tr(lang, "start_timer")
    };
    if ui.button(timer_text).clicked() {
        if s.timer_running {
            s.stop_timer();
        } else {
            s.start_timer();
        }
    }
}

fn peer_controls(ui: &mut Ui, lang: Lang, s: &mut SessionState) {
    if !s
        .channel
        .as_ref()
        .map(|c| c.supports_peers)
        .unwrap_or(false)
    {
        return;
    }
    ui.separator();
    dim_label(ui, tr(lang, "send_target"));
    let mut label = s
        .target_peer
        .clone()
        .unwrap_or_else(|| tr(lang, "send_target_all").to_owned());
    egui::ComboBox::from_id_salt("peer_target")
        .width(130.0)
        .selected_text(label.clone())
        .show_ui(ui, |ui| {
            let all = tr(lang, "send_target_all");
            if ui.selectable_label(s.target_peer.is_none(), all).clicked() {
                s.target_peer = None;
                label = all.to_owned();
            }
            for peer in s.peers.clone() {
                let selected = s.target_peer.as_deref() == Some(peer.as_str());
                if ui.selectable_label(selected, &peer).clicked() {
                    s.target_peer = Some(peer.clone());
                    label = peer.clone();
                }
            }
        });
}

fn send_button(
    ui: &mut Ui,
    lang: Lang,
    palette: &Palette,
    encoding: &str,
    s: &mut SessionState,
    actions: &mut Vec<Action>,
) {
    let enabled = s.could_send();
    if ui
        .add_enabled(
            enabled,
            egui::Button::new(RichText::new(tr(lang, "send")).color(palette.accent_text))
                .fill(palette.primary)
                .min_size(egui::vec2(88.0, 26.0)),
        )
        .clicked()
    {
        match s.send_current(encoding) {
            Ok(()) => {}
            Err(e) => actions.push(Action::Status(e)),
        }
    }
}

fn file_button(ui: &mut Ui, lang: Lang, s: &mut SessionState, actions: &mut Vec<Action>) {
    let enabled = s.could_send();
    ui.add_enabled_ui(enabled, |ui| {
        if ui.button(tr(lang, "select_file")).clicked()
            && let Some(path) = rfd::FileDialog::new().pick_file()
        {
            match std::fs::read(&path) {
                Ok(data) => {
                    s.file.name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    s.file.path = path.to_string_lossy().to_string();
                    s.file.data = Some(data);
                    s.file.offset = 0;
                    s.file.progress = None;
                }
                Err(e) => actions.push(Action::Status(format!("read file failed: {e}"))),
            }
        }
    });
}

fn record_button(ui: &mut Ui, lang: Lang, s: &mut SessionState, actions: &mut Vec<Action>) {
    if ui
        .button(tr(lang, "record_current"))
        .on_hover_text(tr(lang, "record_current"))
        .clicked()
    {
        if s.send_text.trim().is_empty() {
            actions.push(Action::Status(tr(lang, "records_no_content").to_owned()));
        } else {
            actions.push(Action::NewRecord {
                text: s.send_text.clone(),
                mode: s.tx_mode,
            });
        }
    }
}

fn file_row(ui: &mut Ui, lang: Lang, palette: &Palette, encoding: &str, s: &mut SessionState) {
    ui.add_space(2.0);
    hline(ui, palette);
    ui.horizontal_wrapped(|ui| {
        let name = s.file.name.clone();
        let total = s.file.total();
        ui.label(
            RichText::new(format!("📄 {name} ({total} bytes)"))
                .size(11.5)
                .color(palette.text_dim),
        );
        dim_label(ui, tr(lang, "chunk_size"));
        ui.add(
            egui::DragValue::new(&mut s.file.chunk_size)
                .range(1..=65536)
                .speed(64.0)
                .suffix(" B"),
        );
        dim_label(ui, tr(lang, "chunk_interval"));
        ui.add(
            egui::DragValue::new(&mut s.file.chunk_delay_ms)
                .range(0..=60000)
                .speed(5.0)
                .suffix(" ms"),
        );
        let text = if s.file.sending {
            tr(lang, "stop_file_send")
        } else {
            tr(lang, "start_file_send")
        };
        if ui.button(text).clicked() {
            if s.file.sending {
                s.stop_file_send();
            } else {
                s.start_file_send(encoding);
            }
        }
        if ui.button(tr(lang, "cancel")).clicked() {
            s.stop_file_send();
            s.file.data = None;
            s.file.name.clear();
            s.file.path.clear();
            s.file.offset = 0;
            s.file.progress = None;
        }
        if let Some(progress) = s.file.progress.clone() {
            ui.label(
                RichText::new(progress)
                    .size(11.0)
                    .monospace()
                    .color(palette.text_dim),
            );
        }
    });
}
