//! 构建脚本：把 `assets/icon.ico` 编进 Windows 可执行文件。
//!
//! 资源管理器、任务栏、Alt+Tab 用的都是 exe 里的图标资源；窗口图标则由
//! `main.rs` 里的 `with_icon` 设置（同一份 `assets/icon.png`）。

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "串口与网络调试工具");
        res.set("FileDescription", "串口与网络调试工具");
        res.set("LegalCopyright", "MIT License");
        res.set("OriginalFilename", "serial_net_tool.exe");
        res.set("FileVersion", env!("CARGO_PKG_VERSION"));
        res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        // rc.exe 找不到时不要让整个构建失败：图标只是锦上添花
        if let Err(err) = res.compile() {
            println!("cargo:warning=写入 exe 图标失败（{err}），继续构建");
        }
    }
}
