//! 插件 JSON 界面渲染：把插件返回的 UI 树画成 egui 控件，并回传事件。

use egui::RichText;
use serde_json::Value;

use snp_plugin_abi::UiEvent;

use crate::theme::Palette;

/// 渲染一棵插件 UI 树；交互产生的事件追加到 `events`。
pub fn render(ui: &mut egui::Ui, palette: &Palette, tree: &Value, events: &mut Vec<UiEvent>) {
    let Some(kind) = tree.get("type").and_then(|v| v.as_str()) else {
        return;
    };
    match kind {
        "vstack" => {
            ui.vertical(|ui| children(ui, palette, tree, events));
        }
        "hstack" => {
            ui.horizontal_wrapped(|ui| children(ui, palette, tree, events));
        }
        // 卡片：固定宽度的带框小块
        "card" => {
            let width = tree.get("width").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            egui::Frame::new()
                .fill(palette.panel_alt)
                .stroke(egui::Stroke::new(1.0, palette.border_soft))
                .corner_radius(egui::CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    if width > 0.0 {
                        ui.set_min_width(width);
                        ui.set_max_width(width);
                    }
                    ui.vertical(|ui| children(ui, palette, tree, events));
                });
        }
        // 卡片流：按可用宽度算列数，自动换行（`width` 是单个子项宽度）
        "flow" => {
            let item_w = tree.get("width").and_then(|v| v.as_f64()).unwrap_or(220.0) as f32;
            let id = tree.get("id").and_then(|v| v.as_str()).unwrap_or("flow");
            let gap = ui.spacing().item_spacing.x.max(6.0);
            let cols = (((ui.available_width() + gap) / (item_w + gap)).floor() as usize).max(1);
            let Some(items) = tree.get("children").and_then(|v| v.as_array()) else {
                return;
            };
            egui::Grid::new(id)
                .num_columns(cols)
                .spacing([gap, gap])
                .show(ui, |ui| {
                    for (i, child) in items.iter().enumerate() {
                        render(ui, palette, child, events);
                        if (i + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
        }
        "label" => {
            let text = tree.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let dim = tree.get("dim").and_then(|v| v.as_bool()).unwrap_or(false);
            let mut rich = RichText::new(text);
            if dim {
                rich = rich.size(11.0).color(palette.text_dim);
            }
            ui.label(rich);
        }
        "separator" => {
            ui.separator();
        }
        "status" => {
            let text = tree.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let level = tree.get("level").and_then(|v| v.as_str()).unwrap_or("ok");
            let color = match level {
                "err" => palette.err,
                "warn" => palette.warn,
                _ => palette.ok,
            };
            ui.label(RichText::new(format!("● {text}")).size(11.0).color(color));
        }
        "button" => {
            let id = tree.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let text = tree.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let primary = tree
                .get("primary")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mut button = egui::Button::new(if primary {
                RichText::new(text).color(palette.accent_text)
            } else {
                RichText::new(text)
            });
            if primary {
                button = button.fill(palette.primary);
            }
            if ui.add(button).clicked() {
                events.push(UiEvent::click(id));
            }
        }
        "checkbox" => {
            let id = tree.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let text = tree.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let mut checked = tree
                .get("checked")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if ui.checkbox(&mut checked, text).changed() {
                events.push(UiEvent {
                    id: id.to_owned(),
                    kind: "bool".into(),
                    value: Some(Value::Bool(checked)),
                });
            }
        }
        "number" => {
            let id = tree.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let mut value = tree.get("value").and_then(|v| v.as_i64()).unwrap_or(0);
            let min = tree.get("min").and_then(|v| v.as_i64()).unwrap_or(0);
            let max = tree.get("max").and_then(|v| v.as_i64()).unwrap_or(65535);
            let changed = ui
                .push_id(id, |ui| {
                    ui.add(egui::DragValue::new(&mut value).range(min..=max).speed(1.0))
                        .changed()
                })
                .inner;
            if changed {
                events.push(UiEvent {
                    id: id.to_owned(),
                    kind: "number".into(),
                    value: Some(Value::from(value)),
                });
            }
        }
        "text_edit" => {
            let id = tree.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let mut text = tree
                .get("value")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let changed = ui
                .push_id(id, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut text).desired_width(160.0))
                        .changed()
                })
                .inner;
            if changed {
                events.push(UiEvent {
                    id: id.to_owned(),
                    kind: "text".into(),
                    value: Some(Value::from(text)),
                });
            }
        }
        "combo" => {
            let id = tree.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let mut current = tree
                .get("value")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let options: Vec<String> = tree
                .get("options")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_owned()))
                        .collect()
                })
                .unwrap_or_default();
            egui::ComboBox::from_id_salt(id)
                .selected_text(current.clone())
                .width(140.0)
                .show_ui(ui, |ui| {
                    for option in &options {
                        ui.selectable_value(&mut current, option.clone(), option);
                    }
                });
            if current != tree.get("value").and_then(|v| v.as_str()).unwrap_or("") {
                events.push(UiEvent {
                    id: id.to_owned(),
                    kind: "combo".into(),
                    value: Some(Value::from(current)),
                });
            }
        }
        "table" => table(ui, palette, tree, events),
        "tabs" => tabs(ui, palette, tree, events),
        "text_area" => {
            let id = tree.get("id").and_then(|v| v.as_str()).unwrap_or("area");
            let mut text = tree
                .get("value")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let rows = tree.get("rows").and_then(|v| v.as_u64()).unwrap_or(3) as usize;
            let read_only = tree
                .get("readonly")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mono = tree.get("mono").and_then(|v| v.as_bool()).unwrap_or(true);
            let hint = tree.get("hint").and_then(|v| v.as_str()).unwrap_or("");
            let mut edit = egui::TextEdit::multiline(&mut text)
                .desired_rows(rows)
                .desired_width(f32::INFINITY);
            if !hint.is_empty() {
                edit = edit.hint_text(hint);
            }
            if mono {
                edit = edit.font(egui::TextStyle::Monospace);
            }
            if read_only {
                edit = edit.interactive(false);
            }
            let changed = ui.push_id(id, |ui| ui.add(edit).changed()).inner;
            if changed {
                events.push(UiEvent {
                    id: id.to_owned(),
                    kind: "text".into(),
                    value: Some(Value::from(text)),
                });
            }
        }
        _ => {
            ui.label(RichText::new(format!("[未知控件 {kind}]")).color(palette.err));
        }
    }
}

fn children(ui: &mut egui::Ui, palette: &Palette, tree: &Value, events: &mut Vec<UiEvent>) {
    if let Some(items) = tree.get("children").and_then(|v| v.as_array()) {
        for child in items {
            render(ui, palette, child, events);
        }
    }
}

/// 页签容器：`{"type":"tabs","id":"…","value":"hold","items":[{"id","label","content"}]}`。
///
/// 选中状态按控件 id 存在 egui 的临时数据里，插件不需要每帧回传。
fn tabs(ui: &mut egui::Ui, palette: &Palette, tree: &Value, events: &mut Vec<UiEvent>) {
    let id = tree.get("id").and_then(|v| v.as_str()).unwrap_or("tabs");
    let items = tree
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if items.is_empty() {
        return;
    }
    let key = ui.id().with(("tabs_state", id));
    let default = tree
        .get("value")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let mut selected: String = ui
        .data_mut(|d| d.get_temp::<String>(key))
        .unwrap_or_else(|| default.to_owned());
    let exists = items
        .iter()
        .any(|i| i.get("id").and_then(|v| v.as_str()) == Some(selected.as_str()));
    if !exists {
        selected = items
            .first()
            .and_then(|i| i.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned();
    }

    ui.horizontal_wrapped(|ui| {
        for item in &items {
            let iid = item.get("id").and_then(|v| v.as_str()).unwrap_or_default();
            let label = item.get("label").and_then(|v| v.as_str()).unwrap_or(iid);
            if ui
                .selectable_label(selected == iid, RichText::new(label).size(12.0))
                .clicked()
            {
                selected = iid.to_owned();
            }
        }
    });

    if let Some(content) = items
        .iter()
        .find(|i| i.get("id").and_then(|v| v.as_str()) == Some(selected.as_str()))
        .and_then(|i| i.get("content"))
    {
        render(ui, palette, content, events);
    }
    ui.data_mut(|d| d.insert_temp(key, selected));
}

fn table(ui: &mut egui::Ui, palette: &Palette, tree: &Value, events: &mut Vec<UiEvent>) {
    let id = tree.get("id").and_then(|v| v.as_str()).unwrap_or("table");
    let columns: Vec<String> = tree
        .get("columns")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_owned()))
                .collect()
        })
        .unwrap_or_default();
    let rows = tree
        .get("rows")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let scroll = tree
        .get("scroll")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let mut body = |ui: &mut egui::Ui| {
        egui::Grid::new(format!("plugin_grid_{id}"))
            .striped(true)
            .min_col_width(52.0)
            .num_columns(columns.len().max(1))
            .show(ui, |ui| {
                for (c, name) in columns.iter().enumerate() {
                    ui.label(RichText::new(name).size(11.0).color(palette.text_dim));
                    if c + 1 == columns.len() {
                        ui.end_row();
                    }
                }
                for row in &rows {
                    let cells = row
                        .as_array()
                        .or_else(|| row.get("cells").and_then(|v| v.as_array()));
                    let Some(cells) = cells else {
                        continue;
                    };
                    for cell in cells {
                        cell_widget(ui, palette, cell, events);
                    }
                    ui.end_row();
                }
            });
    };

    if scroll {
        egui::ScrollArea::vertical()
            .id_salt(format!("plugin_scroll_{id}"))
            .max_height(220.0)
            .auto_shrink([false, true])
            .show(ui, |ui| body(ui));
    } else {
        body(ui);
    }
}

fn cell_widget(ui: &mut egui::Ui, palette: &Palette, cell: &Value, events: &mut Vec<UiEvent>) {
    // 只读表格的单元格直接是字符串
    if let Some(text) = cell.as_str() {
        ui.label(RichText::new(text).color(palette.text));
        return;
    }
    let id = cell.get("id").and_then(|v| v.as_str());
    // 布尔单元格：画成勾选框（线圈/离散输入）
    if let Some(checked) = cell.get("checked").and_then(|v| v.as_bool()) {
        let mut value = checked;
        let key = id.unwrap_or("cell_check").to_owned();
        let changed = ui
            .push_id(key.clone(), |ui| ui.checkbox(&mut value, ""))
            .inner
            .changed();
        if changed && id.is_some() {
            events.push(UiEvent {
                id: key,
                kind: "bool".into(),
                value: Some(Value::Bool(value)),
            });
        }
        return;
    }
    if let Some(number) = cell.get("number").and_then(|v| v.as_i64()) {
        let mut value = number;
        let changed = ui
            .push_id(id.unwrap_or("cell"), |ui| {
                ui.add(egui::DragValue::new(&mut value).range(0..=65535).speed(1.0))
                    .changed()
            })
            .inner;
        if changed && let Some(id) = id {
            events.push(UiEvent {
                id: id.to_owned(),
                kind: "number".into(),
                value: Some(Value::from(value)),
            });
        }
        return;
    }
    if cell.get("editable").and_then(|v| v.as_bool()) == Some(true)
        && let Some(id) = id
    {
        let mut text = cell
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        let changed = ui
            .push_id(id, |ui| {
                ui.add(egui::TextEdit::singleline(&mut text).desired_width(80.0))
                    .changed()
            })
            .inner;
        if changed {
            events.push(UiEvent {
                id: id.to_owned(),
                kind: "text".into(),
                value: Some(Value::from(text)),
            });
        }
        return;
    }
    let text = cell.get("text").and_then(|v| v.as_str()).unwrap_or("");
    ui.label(RichText::new(text).color(palette.text));
}
