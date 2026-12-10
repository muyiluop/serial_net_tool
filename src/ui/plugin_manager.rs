//! 插件管理窗口：已安装列表、启停、卸载、本地 zip 安装、在线目录。

use std::path::PathBuf;

use egui::RichText;
use snp_plugin_abi::{Catalog, CatalogEntry, Manifest};

use crate::i18n::tr;
use crate::plugin::install;

use super::App;

pub enum PluginJob {
    Catalog(Result<Catalog, String>),
    Installed(Result<Box<Manifest>, String>),
}

impl App {
    fn plugin_disabled(&self) -> Vec<String> {
        self.config
            .get_array("disabled_plugins")
            .into_iter()
            .filter_map(|v| v.as_str().map(|s| s.to_owned()))
            .collect()
    }

    fn plugin_set_disabled(&mut self, id: &str, disabled: bool) {
        let mut list = self.plugin_disabled();
        list.retain(|d| d != id);
        if disabled {
            list.push(id.to_owned());
        }
        let values: Vec<serde_json::Value> =
            list.into_iter().map(serde_json::Value::String).collect();
        self.config
            .set("disabled_plugins", serde_json::Value::Array(values));
        self.plugin_reload();
    }

    /// 重新加载全部插件：先解绑所有已打开会话，加载完再挂回去。
    pub(crate) fn plugin_reload(&mut self) {
        let open: Vec<usize> = (0..self.sessions.len())
            .filter(|&i| self.sessions[i].is_open())
            .collect();
        for &i in &open {
            self.plugin_detach_session(i);
        }
        let disabled = self.plugin_disabled();
        self.plugins.reload(&disabled);
        for &i in &open {
            self.plugin_attach_session(i);
        }
        // 丢掉指向已不存在插件的面板
        let available: Vec<(String, String)> = self
            .plugins
            .protocols()
            .into_iter()
            .map(|(p, info)| (p.to_owned(), info.id.clone()))
            .collect();
        self.plugin_panels.retain(|panel| {
            available
                .iter()
                .any(|(p, proto)| p == &panel.plugin && proto == &panel.protocol)
        });
    }

    pub(crate) fn plugin_start_catalog(&mut self, url: String) {
        if self.plugin_job.is_some() {
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            let result = install::fetch_catalog(&url);
            let _ = tx.send(PluginJob::Catalog(result));
        });
        self.plugin_job = Some(rx);
        self.plugin_busy = Some("正在获取在线插件目录…".into());
    }

    pub(crate) fn plugin_start_install(&mut self, entry: CatalogEntry) {
        if self.plugin_job.is_some() {
            return;
        }
        let root = App::plugin_dir();
        let name = entry.name(true).to_owned();
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            let result = install::install_catalog_entry(&entry, &root).map(Box::new);
            let _ = tx.send(PluginJob::Installed(result));
        });
        self.plugin_job = Some(rx);
        self.plugin_busy = Some(format!("正在安装 {name}…"));
    }

    pub(crate) fn plugin_start_install_file(&mut self, path: PathBuf) {
        if self.plugin_job.is_some() {
            return;
        }
        let root = App::plugin_dir();
        let (tx, rx) = crossbeam_channel::bounded(1);
        std::thread::spawn(move || {
            let result = install::install_file(&path, &root).map(Box::new);
            let _ = tx.send(PluginJob::Installed(result));
        });
        self.plugin_job = Some(rx);
        self.plugin_busy = Some("正在安装插件…".into());
    }

    pub(crate) fn plugin_poll_job(&mut self) {
        let Some(rx) = &self.plugin_job else {
            return;
        };
        let Ok(job) = rx.try_recv() else {
            return;
        };
        self.plugin_job = None;
        self.plugin_busy = None;
        match job {
            PluginJob::Catalog(Ok(catalog)) => {
                self.plugin_catalog = Some(catalog);
                self.plugin_msg = Some("在线目录已更新".into());
            }
            PluginJob::Catalog(Err(e)) => self.plugin_msg = Some(e),
            PluginJob::Installed(Ok(manifest)) => {
                self.plugin_msg = Some(format!(
                    "已安装 {} v{}",
                    manifest.name(true),
                    manifest.version
                ));
                self.plugin_reload();
            }
            PluginJob::Installed(Err(e)) => self.plugin_msg = Some(e),
        }
    }

    fn uninstall_plugin(&mut self, id: &str) {
        let root = App::plugin_dir();
        match install::uninstall(&root, id) {
            Ok(()) => {
                for session in &mut self.sessions {
                    session.session.plugins.retain(|b| b.plugin != id);
                }
                self.plugin_panels.retain(|p| p.plugin != id);
                self.plugin_reload();
                self.save_sessions();
                self.plugin_msg = Some(format!("已卸载 {id}"));
            }
            Err(e) => self.plugin_msg = Some(e),
        }
    }

    pub(crate) fn plugin_manager_window(&mut self, ctx: &egui::Context, open: &mut bool) {
        let palette = self.palette;
        let lang = self.lang;
        let mut install_file: Option<PathBuf> = None;
        let mut install_entry: Option<CatalogEntry> = None;
        let mut uninstall: Option<String> = None;
        let mut toggle: Option<(String, bool)> = None;
        let mut check_catalog = false;
        let mut reload = false;

        egui::Window::new(tr(lang, "plugin_manager"))
            .id(egui::Id::new("plugin_manager_window"))
            .open(open)
            .collapsible(false)
            .resizable(true)
            .default_width(680.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("安装本地插件包…").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("插件包", &["zip"])
                            .pick_file()
                    {
                        install_file = Some(path);
                    }
                    if ui.button("打开插件目录").clicked() {
                        let dir = App::plugin_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                    }
                    if ui.button("重新加载").clicked() {
                        reload = true;
                    }
                });
                if let Some(busy) = &self.plugin_busy {
                    ui.label(RichText::new(busy).size(11.0).color(palette.info));
                }
                if let Some(msg) = &self.plugin_msg {
                    ui.label(RichText::new(msg).size(11.0).color(palette.text_dim));
                }

                ui.separator();
                ui.label(RichText::new("已安装").strong());
                if self.plugins.plugins.is_empty() {
                    ui.label(
                        RichText::new("还没有插件。可以从下面的在线目录安装，或选择本地 zip。")
                            .size(11.0)
                            .color(palette.text_dim),
                    );
                }
                egui::Grid::new("plugin_installed_grid")
                    .num_columns(5)
                    .spacing([12.0, 6.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for header in ["名称", "版本", "接口", "状态", "操作"] {
                            ui.label(RichText::new(header).size(11.0).color(palette.text_dim));
                        }
                        ui.end_row();
                        for plugin in &self.plugins.plugins {
                            ui.label(plugin.manifest.name(true));
                            ui.label(RichText::new(&plugin.manifest.version).monospace());
                            ui.label(
                                RichText::new(format!("v{}", plugin.manifest.api)).monospace(),
                            );
                            match (&plugin.error, plugin.enabled) {
                                (Some(e), _) => {
                                    ui.label(RichText::new("加载失败").color(palette.err))
                                        .on_hover_text(e);
                                }
                                (None, true) => {
                                    ui.label(RichText::new("已启用").color(palette.ok));
                                }
                                (None, false) => {
                                    ui.label(RichText::new("已禁用").color(palette.text_dim));
                                }
                            }
                            ui.horizontal(|ui| {
                                let mut enabled = plugin.enabled;
                                if ui
                                    .checkbox(&mut enabled, "启用")
                                    .on_hover_text("切换后立即重新加载")
                                    .changed()
                                {
                                    toggle = Some((plugin.manifest.id.clone(), enabled));
                                }
                                if ui.button("卸载").clicked() {
                                    uninstall = Some(plugin.manifest.id.clone());
                                }
                            });
                            ui.end_row();
                        }
                    });

                ui.add_space(6.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("在线插件").strong());
                    ui.label(
                        RichText::new("目录：GitHub 静态 index.json")
                            .size(11.0)
                            .color(palette.text_dim),
                    );
                });
                ui.horizontal(|ui| {
                    let mut url = self.plugin_catalog_url.clone();
                    if ui
                        .add(egui::TextEdit::singleline(&mut url).desired_width(420.0))
                        .changed()
                    {
                        self.plugin_catalog_url = url;
                        self.config.set(
                            "plugin_catalog_url",
                            serde_json::Value::String(self.plugin_catalog_url.clone()),
                        );
                    }
                    if ui
                        .add_enabled(self.plugin_job.is_none(), egui::Button::new("检查更新"))
                        .clicked()
                    {
                        check_catalog = true;
                    }
                });
                // 取目录/下载走的代理，让用户知道网络请求会怎么发
                let proxy_text = match crate::net::status() {
                    crate::net::ProxyStatus::Proxy(p) => {
                        format!("网络代理：{}（{}）", p.url, p.source.label(lang))
                    }
                    crate::net::ProxyStatus::Pac(url) => {
                        format!("网络代理：自动配置脚本 {url}（请求时解析）")
                    }
                    crate::net::ProxyStatus::Direct => {
                        "网络代理：直连（未检测到系统代理）".to_owned()
                    }
                };
                ui.label(
                    RichText::new(&proxy_text)
                        .size(11.0)
                        .color(palette.text_dim),
                )
                .on_hover_text(
                    "在线目录与插件包下载会自动使用系统代理：\
                         Windows 设置里的手动代理、PAC 脚本，或 HTTPS_PROXY / HTTP_PROXY 环境变量",
                );

                if let Some(catalog) = &self.plugin_catalog {
                    ui.add_space(4.0);
                    egui::Grid::new("plugin_catalog_grid")
                        .num_columns(4)
                        .spacing([12.0, 6.0])
                        .striped(true)
                        .show(ui, |ui| {
                            for header in ["名称", "版本", "说明", "操作"] {
                                ui.label(RichText::new(header).size(11.0).color(palette.text_dim));
                            }
                            ui.end_row();
                            for entry in &catalog.plugins {
                                ui.label(entry.name(true));
                                ui.label(RichText::new(&entry.version).monospace());
                                ui.label(
                                    RichText::new(entry.description(true))
                                        .size(11.0)
                                        .color(palette.text_dim),
                                );
                                let installed = self
                                    .plugins
                                    .plugins
                                    .iter()
                                    .find(|p| p.manifest.id == entry.id)
                                    .map(|p| p.manifest.version.clone());
                                match installed {
                                    Some(version) if version == entry.version => {
                                        ui.label(RichText::new("已安装").color(palette.ok));
                                    }
                                    Some(version) => {
                                        if ui
                                            .add_enabled(
                                                self.plugin_job.is_none(),
                                                egui::Button::new(format!(
                                                    "更新 {version}→{}",
                                                    entry.version
                                                )),
                                            )
                                            .clicked()
                                        {
                                            install_entry = Some(entry.clone());
                                        }
                                    }
                                    None => {
                                        if ui
                                            .add_enabled(
                                                self.plugin_job.is_none(),
                                                egui::Button::new("安装"),
                                            )
                                            .clicked()
                                        {
                                            install_entry = Some(entry.clone());
                                        }
                                    }
                                }
                                ui.end_row();
                            }
                        });
                }
            });

        if let Some((id, enabled)) = toggle {
            self.plugin_set_disabled(&id, !enabled);
        }
        if let Some(id) = uninstall {
            self.uninstall_plugin(&id);
        }
        if let Some(path) = install_file {
            self.plugin_start_install_file(path);
        }
        if let Some(entry) = install_entry {
            self.plugin_start_install(entry);
        }
        if check_catalog {
            let url = self.plugin_catalog_url.clone();
            self.plugin_start_catalog(url);
        }
        if reload {
            self.plugin_reload();
            self.plugin_msg = Some("插件已重新加载".into());
        }
    }
}
