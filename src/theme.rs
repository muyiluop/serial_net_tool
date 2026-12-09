//! 主题令牌与 egui 样式（对应 Python 版 core/theme.py）。
//!
//! 设计沿用原版「紧凑工程感」：背景分层、少量描边、四档按钮层级、
//! 选中态为扁平浅色底 + 左侧强调条。

use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Visuals};

use crate::model::ChannelStatus;

/// 主题模式：深色 / 浅色 / 跟随系统。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeMode {
    Dark,
    Light,
    System,
}

impl ThemeMode {
    pub fn code(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
            ThemeMode::System => "system",
        }
    }

    pub fn from_code(code: &str) -> ThemeMode {
        match code {
            "light" => ThemeMode::Light,
            "system" => ThemeMode::System,
            _ => ThemeMode::Dark,
        }
    }
}

/// 设计令牌（颜色 + 尺寸）。
#[derive(Clone, Copy)]
pub struct Palette {
    pub window: Color32,
    pub panel: Color32,
    pub panel_alt: Color32,
    pub sunken: Color32,
    pub border: Color32,
    pub border_soft: Color32,
    pub sep: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_inv: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub primary: Color32,
    pub primary_hov: Color32,
    pub sel_bg: Color32,
    pub sel_bar: Color32,
    pub sel_hover: Color32,
    pub ok: Color32,
    pub err: Color32,
    pub warn: Color32,
    pub info: Color32,
    pub badge_ok_bg: Color32,
    pub badge_err_bg: Color32,
    pub badge_warn_bg: Color32,
    pub badge_idle_bg: Color32,
    pub log_bg: Color32,
    pub dark: bool,
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Palette {
        match mode {
            ThemeMode::Dark => DARK,
            ThemeMode::Light => LIGHT,
            ThemeMode::System => {
                if system_is_dark() {
                    DARK
                } else {
                    LIGHT
                }
            }
        }
    }

    /// 状态点/徽标颜色。
    pub fn status_color(&self, status: ChannelStatus) -> Color32 {
        match status {
            ChannelStatus::Connected => self.ok,
            ChannelStatus::Listening => self.info,
            ChannelStatus::Error => self.err,
            ChannelStatus::Connecting | ChannelStatus::Reconnecting => self.warn,
            ChannelStatus::Disconnected => {
                if self.dark {
                    Color32::from_rgb(0x6e, 0x76, 0x81)
                } else {
                    Color32::from_rgb(0x8c, 0x95, 0x9f)
                }
            }
        }
    }

    /// 图标线条颜色：深色主题下用更亮的灰，避免黑色线条糊在暗背景里。
    pub fn icon(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(0xc3, 0xc9, 0xd0)
        } else {
            self.text_dim
        }
    }

    /// 日志方向配色：(发送, 接收)。
    pub fn direction_colors(&self) -> (Color32, Color32) {
        if self.dark {
            (
                Color32::from_rgb(0x3f, 0xb9, 0x50),
                Color32::from_rgb(0x58, 0xa6, 0xff),
            )
        } else {
            (
                Color32::from_rgb(0x1a, 0x7f, 0x37),
                Color32::from_rgb(0x09, 0x69, 0xda),
            )
        }
    }

    /// 徽标底色。
    pub fn badge_bg(&self, status: ChannelStatus) -> Color32 {
        match status {
            ChannelStatus::Connected | ChannelStatus::Listening => self.badge_ok_bg,
            ChannelStatus::Error => self.badge_err_bg,
            ChannelStatus::Connecting | ChannelStatus::Reconnecting => self.badge_warn_bg,
            ChannelStatus::Disconnected => self.badge_idle_bg,
        }
    }
}

/// 深色令牌（与 Python 版完全一致）。
pub const DARK: Palette = Palette {
    window: Color32::from_rgb(0x1b, 0x1c, 0x1e),
    panel: Color32::from_rgb(0x20, 0x21, 0x24),
    panel_alt: Color32::from_rgb(0x26, 0x28, 0x2b),
    sunken: Color32::from_rgb(0x1a, 0x1b, 0x1d),
    border: Color32::from_rgb(0x34, 0x36, 0x3a),
    border_soft: Color32::from_rgb(0x2b, 0x2d, 0x31),
    sep: Color32::from_rgb(0x2b, 0x2d, 0x31),
    text: Color32::from_rgb(0xd7, 0xd9, 0xdd),
    text_dim: Color32::from_rgb(0x9a, 0xa0, 0xa6),
    text_inv: Color32::WHITE,
    accent: Color32::from_rgb(0x2d, 0xd4, 0xbf),
    accent_soft: Color32::from_rgb(0x14, 0xb8, 0xa6),
    accent_text: Color32::from_rgb(0x06, 0x23, 0x1d),
    primary: Color32::from_rgb(0x2d, 0xd4, 0xbf),
    primary_hov: Color32::from_rgb(0x3e, 0xe0, 0xcb),
    sel_bg: Color32::from_rgb(0x1f, 0x3b, 0x37),
    sel_bar: Color32::from_rgb(0x2d, 0xd4, 0xbf),
    sel_hover: Color32::from_rgb(0x2a, 0x2d, 0x31),
    ok: Color32::from_rgb(0x3f, 0xb9, 0x50),
    err: Color32::from_rgb(0xf8, 0x51, 0x49),
    warn: Color32::from_rgb(0xd2, 0x99, 0x22),
    info: Color32::from_rgb(0x58, 0xa6, 0xff),
    badge_ok_bg: Color32::from_rgb(0x17, 0x30, 0x1f),
    badge_err_bg: Color32::from_rgb(0x33, 0x1d, 0x1c),
    badge_warn_bg: Color32::from_rgb(0x33, 0x29, 0x0f),
    badge_idle_bg: Color32::from_rgb(0x26, 0x28, 0x2b),
    log_bg: Color32::from_rgb(0x1a, 0x1b, 0x1d),
    dark: true,
};

/// 浅色令牌。
pub const LIGHT: Palette = Palette {
    window: Color32::from_rgb(0xf5, 0xf6, 0xf7),
    panel: Color32::WHITE,
    panel_alt: Color32::from_rgb(0xf0, 0xf1, 0xf2),
    sunken: Color32::from_rgb(0xfa, 0xfb, 0xfc),
    border: Color32::from_rgb(0xd8, 0xda, 0xde),
    border_soft: Color32::from_rgb(0xe8, 0xea, 0xed),
    sep: Color32::from_rgb(0xec, 0xee, 0xf0),
    text: Color32::from_rgb(0x1f, 0x23, 0x28),
    text_dim: Color32::from_rgb(0x6b, 0x72, 0x80),
    text_inv: Color32::WHITE,
    accent: Color32::from_rgb(0x0f, 0x76, 0x6e),
    accent_soft: Color32::from_rgb(0x0b, 0x5e, 0x50),
    accent_text: Color32::WHITE,
    primary: Color32::from_rgb(0x0f, 0x76, 0x6e),
    primary_hov: Color32::from_rgb(0x0b, 0x5e, 0x50),
    sel_bg: Color32::from_rgb(0xe2, 0xf1, 0xee),
    sel_bar: Color32::from_rgb(0x0f, 0x76, 0x6e),
    sel_hover: Color32::from_rgb(0xf2, 0xf3, 0xf5),
    ok: Color32::from_rgb(0x1a, 0x7f, 0x37),
    err: Color32::from_rgb(0xd1, 0x24, 0x2f),
    warn: Color32::from_rgb(0x9a, 0x67, 0x00),
    info: Color32::from_rgb(0x09, 0x69, 0xda),
    badge_ok_bg: Color32::from_rgb(0xe6, 0xf4, 0xea),
    badge_err_bg: Color32::from_rgb(0xfd, 0xec, 0xea),
    badge_warn_bg: Color32::from_rgb(0xfd, 0xf3, 0xe2),
    badge_idle_bg: Color32::from_rgb(0xf0, 0xf1, 0xf2),
    log_bg: Color32::from_rgb(0xfa, 0xfb, 0xfc),
    dark: false,
};

/// 读取 Windows 注册表判断系统深浅色（失败时按深色）。
///
/// 直接调用 `RegGetValueW`，不启动子进程：在 GUI 子系统下 `reg.exe`
/// 会短暂创建控制台窗口并抢夺焦点，造成"反复弹窗/界面卡住"的观感。
#[cfg(windows)]
fn system_is_dark() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value = wide("AppsUseLightTheme");
    let mut data: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: 传入的字符串以 NUL 结尾，缓冲区大小与类型匹配。
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut u32 as *mut core::ffi::c_void,
            &mut size,
        )
    };
    if status == 0 { data == 0 } else { true }
}

#[cfg(not(windows))]
fn system_is_dark() -> bool {
    true
}

/// 把令牌应用到 egui 样式。
pub fn apply_style(ctx: &egui::Context, p: &Palette) {
    let mut style = (*ctx.style()).clone();
    style.visuals = visuals_for(p);
    style.spacing.item_spacing = egui::vec2(6.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.interact_size = egui::vec2(24.0, 24.0);
    style.spacing.scroll = egui::style::ScrollStyle::thin();
    ctx.set_theme(if p.dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(16.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(13.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(11.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(12.5, FontFamily::Monospace),
        ),
    ]
    .into();
    // egui 0.31 按主题分别保存样式：同时写入 dark/light 两套，避免系统主题切换时回退默认配色
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}

fn visuals_for(p: &Palette) -> Visuals {
    let mut v = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.dark_mode = p.dark;
    v.override_text_color = Some(p.text);
    v.panel_fill = p.window;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.sunken;
    v.faint_bg_color = p.panel_alt;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.selection.bg_fill = p.sel_bg;
    v.selection.stroke = Stroke::new(1.0, p.text);
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.err;
    v.window_corner_radius = CornerRadius::same(5);
    v.menu_corner_radius = CornerRadius::same(4);

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border_soft);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text_dim);
    w.noninteractive.corner_radius = CornerRadius::same(3);

    w.inactive.bg_fill = p.panel_alt;
    w.inactive.weak_bg_fill = p.panel_alt;
    w.inactive.bg_stroke = Stroke::new(1.0, p.border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = CornerRadius::same(3);

    w.hovered.bg_fill = p.sel_hover;
    w.hovered.weak_bg_fill = p.sel_hover;
    w.hovered.bg_stroke = Stroke::new(1.0, p.border);
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.corner_radius = CornerRadius::same(3);

    w.active.bg_fill = p.sel_bg;
    w.active.weak_bg_fill = p.sel_bg;
    w.active.bg_stroke = Stroke::new(1.0, p.sel_bar);
    w.active.fg_stroke = Stroke::new(1.0, p.text);
    w.active.corner_radius = CornerRadius::same(3);

    w.open.bg_fill = p.panel_alt;
    w.open.weak_bg_fill = p.panel_alt;
    w.open.bg_stroke = Stroke::new(1.0, p.border);
    w.open.fg_stroke = Stroke::new(1.0, p.text);
    w.open.corner_radius = CornerRadius::same(3);
    v
}

/// 安装中文字体：优先单文件 TTF（egui 不支持字体集合 .ttc），再回退常见路径。
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates: &[&str] = &[
        // Windows
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\Deng.ttf",
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\simsun.ttc",
        // macOS
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
        // Linux
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/arphic/uming.ttc",
    ];
    for path in candidates {
        let Ok(data) = std::fs::read(path) else {
            continue;
        };
        fonts.font_data.insert(
            "cjk".to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(data)),
        );
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push("cjk".to_owned());
        }
        break;
    }
    ctx.set_fonts(fonts);
}
