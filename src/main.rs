//! 桌面应用入口。

use serial_net_tool::config::Config;
use serial_net_tool::i18n::Lang;
use serial_net_tool::theme::{self, Palette, ThemeMode};
use serial_net_tool::ui::App;

fn main() -> eframe::Result<()> {
    let config = Config::load();
    let lang = Lang::from_code(&config.get_str("language", "zh"));
    let theme_mode = ThemeMode::from_code(&config.get_str("theme", "dark"));
    let palette = Palette::for_mode(theme_mode);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 660.0])
            .with_min_inner_size([960.0, 580.0])
            .with_title("串口与网络调试工具"),
        ..Default::default()
    };

    eframe::run_native(
        "串口与网络调试工具",
        options,
        Box::new(move |cc| {
            theme::install_fonts(&cc.egui_ctx);
            theme::apply_style(&cc.egui_ctx, &palette);
            let mut app = App::new(config, lang, theme_mode, palette);
            app.refresh_theme(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}
