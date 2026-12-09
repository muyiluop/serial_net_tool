//! 界面图标（来自 Lucide，ISC 许可），以 SVG 形式内嵌并由 egui_extras 渲染。
//!
//! 统一由 `Image::tint()` 着色，避免依赖系统字体是否收录某个符号。

use egui::{Color32, Image, Vec2};

use crate::model::ChannelKind;

pub const TOOLBAR: f32 = 15.0;
pub const MENU: f32 = 14.0;
pub const SESSION: f32 = 16.0;

fn img(source: egui::ImageSource<'static>, color: Color32, size: f32) -> Image<'static> {
    Image::new(source)
        .fit_to_exact_size(Vec2::splat(size))
        .tint(color)
}

macro_rules! icon_fn {
    ($name:ident, $path:literal) => {
        pub fn $name(color: Color32, size: f32) -> Image<'static> {
            img(egui::include_image!($path), color, size)
        }
    };
}

icon_fn!(play, "../../assets/icons/play.svg");
icon_fn!(pause, "../../assets/icons/pause.svg");
icon_fn!(trash, "../../assets/icons/trash-2.svg");
icon_fn!(download, "../../assets/icons/download.svg");
icon_fn!(wrap, "../../assets/icons/wrap-text.svg");
icon_fn!(bookmark, "../../assets/icons/bookmark.svg");
icon_fn!(file, "../../assets/icons/file.svg");
icon_fn!(send, "../../assets/icons/send.svg");
icon_fn!(plus, "../../assets/icons/plus.svg");
icon_fn!(close, "../../assets/icons/x.svg");
icon_fn!(settings, "../../assets/icons/settings-2.svg");
icon_fn!(chevron_up, "../../assets/icons/chevron-up.svg");
icon_fn!(chevron_down, "../../assets/icons/chevron-down.svg");
icon_fn!(
    panel_left_close,
    "../../assets/icons/panel-left-close.svg"
);
icon_fn!(panel_left_open, "../../assets/icons/panel-left-open.svg");
icon_fn!(file_input, "../../assets/icons/file-input.svg");
icon_fn!(file_output, "../../assets/icons/file-output.svg");
icon_fn!(power, "../../assets/icons/power.svg");
icon_fn!(plug, "../../assets/icons/plug.svg");

/// 会话类型图标。
pub fn kind(kind: ChannelKind, color: Color32, size: f32) -> Image<'static> {
    match kind {
        ChannelKind::Serial => img(
            egui::include_image!("../../assets/icons/cable.svg"),
            color,
            size,
        ),
        ChannelKind::TcpClient => img(
            egui::include_image!("../../assets/icons/monitor.svg"),
            color,
            size,
        ),
        ChannelKind::TcpServer => img(
            egui::include_image!("../../assets/icons/server.svg"),
            color,
            size,
        ),
        ChannelKind::Udp => img(
            egui::include_image!("../../assets/icons/radio.svg"),
            color,
            size,
        ),
        ChannelKind::Mqtt => img(
            egui::include_image!("../../assets/icons/cloud.svg"),
            color,
            size,
        ),
    }
}
