//! 桌面应用入口。

// Windows 下始终使用 GUI 子系统，避免启动时出现控制台黑窗
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use serial_net_tool::config::Config;
use serial_net_tool::i18n::Lang;
use serial_net_tool::theme::{self, Palette, ThemeMode};
use serial_net_tool::ui::App;

/// 无控制台时把崩溃信息落盘，便于排查。
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let text = format!("{info}");
        let path = serial_net_tool::config::config_dir().join("crash.log");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            use std::io::Write;
            let _ = writeln!(file, "[{}] {text}", chrono::Local::now().to_rfc3339());
        }
        eprintln!("{text}");
    }));
}

/// 窗口/任务栏图标（与 exe 图标同源，`tools/make_icon.py` 生成）。
fn window_icon() -> egui::IconData {
    let bytes = include_bytes!("../assets/icon.png");
    match eframe::icon_data::from_png_bytes(bytes) {
        Ok(icon) => icon,
        Err(err) => {
            eprintln!("读取图标失败：{err}");
            egui::IconData::default()
        }
    }
}

fn main() -> eframe::Result<()> {
    install_panic_hook();

    let config = Config::load();
    let lang = Lang::from_code(&config.get_str("language", "zh"));
    let theme_mode = ThemeMode::from_code(&config.get_str("theme", "dark"));
    let palette = Palette::for_mode(theme_mode);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 660.0])
            .with_min_inner_size([960.0, 580.0])
            .with_title("串口与网络调试工具")
            .with_icon(window_icon()),
        ..Default::default()
    };

    eframe::run_native(
        "串口与网络调试工具",
        options,
        Box::new(move |cc| {
            theme::install_fonts(&cc.egui_ctx);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            theme::apply_style(&cc.egui_ctx, &palette);
            let mut app = App::new(config, lang, theme_mode, palette);
            app.refresh_theme(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}
