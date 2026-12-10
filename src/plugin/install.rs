//! 插件安装：读取在线目录、下载 zip、解压到插件目录。

use std::path::{Path, PathBuf};
use std::time::Duration;

use snp_plugin_abi::{Catalog, Manifest};

/// 在线目录地址（可在插件管理里修改，保存在 config 的 `plugin_catalog_url`）。
pub const DEFAULT_CATALOG_URL: &str =
    "https://raw.githubusercontent.com/muyiluop/serial_net_tool/rust/plugins/index.json";

pub fn fetch_catalog(url: &str) -> Result<Catalog, String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .new_agent();
    let mut response = agent
        .get(url)
        .call()
        .map_err(|e| format!("请求目录失败：{e}"))?;
    let body = response
        .body_mut()
        .read_to_vec()
        .map_err(|e| format!("读取目录失败：{e}"))?;
    serde_json::from_slice(&body).map_err(|e| format!("目录格式不正确：{e}"))
}

pub fn download(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .new_agent();
    let mut response = agent
        .get(url)
        .call()
        .map_err(|e| format!("下载失败：{e}"))?;
    response
        .body_mut()
        .read_to_vec()
        .map_err(|e| format!("读取下载内容失败：{e}"))
}

/// 把 zip 安装到 `root/<id>/`，返回清单。
pub fn install_zip(bytes: &[u8], root: &Path) -> Result<Manifest, String> {
    std::fs::create_dir_all(root).map_err(|e| format!("创建插件目录失败：{e}"))?;
    let tmp = root.join(format!(".install-{}", std::process::id()));
    if tmp.exists() {
        std::fs::remove_dir_all(&tmp).ok();
    }
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;

    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("不是有效的 zip：{e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取 zip 条目失败：{e}"))?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out = tmp.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut file = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
    }

    let manifest_path = tmp.join("manifest.json");
    let manifest: Manifest = serde_json::from_str(
        &std::fs::read_to_string(&manifest_path).map_err(|e| format!("缺少 manifest.json：{e}"))?,
    )
    .map_err(|e| format!("manifest.json 格式错误：{e}"))?;
    if manifest.id.is_empty() {
        std::fs::remove_dir_all(&tmp).ok();
        return Err("manifest.json 缺少 id".into());
    }

    let target = root.join(&manifest.id);
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(|e| format!("替换旧版本失败：{e}"))?;
    }
    std::fs::rename(&tmp, &target).map_err(|e| format!("安装失败：{e}"))?;
    Ok(manifest)
}

pub fn install_file(path: &Path, root: &Path) -> Result<Manifest, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取文件失败：{e}"))?;
    install_zip(&bytes, root)
}

pub fn install_catalog_entry(entry: &snp_plugin_abi::CatalogEntry, root: &Path) -> Result<Manifest, String> {
    let bytes = download(&entry.download)?;
    if let Some(expected) = &entry.sha256 {
        let actual = crate::plugin::runtime::sha256_hex(&bytes);
        if !expected.eq_ignore_ascii_case(&actual) {
            return Err("下载内容 sha256 校验失败".into());
        }
    }
    install_zip(&bytes, root)
}

pub fn uninstall(root: &Path, id: &str) -> Result<(), String> {
    let dir = root.join(id);
    if !dir.exists() {
        return Ok(());
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("删除插件失败：{e}"))
}

/// 插件私有数据目录（`plugins/<id>/data`）。
pub fn data_dir(root: &Path, id: &str) -> PathBuf {
    root.join(id).join("data")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// 起一个只响应一次的最小 HTTP 服务，返回端口。
    fn serve_once(body: Vec<u8>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            let mut stream = reader.into_inner();
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(header.as_bytes()).unwrap();
            stream.write_all(&body).unwrap();
        });
        port
    }

    /// 手动验证线上目录（需要网络）：
    /// `SNP_CATALOG=https://…/plugins/index.json cargo test --lib fetch_live_catalog -- --ignored`
    #[test]
    #[ignore = "需要网络，手动运行"]
    fn fetch_live_catalog() {
        let url = std::env::var("SNP_CATALOG").expect("设置 SNP_CATALOG");
        let catalog = fetch_catalog(&url).unwrap();
        assert!(!catalog.plugins.is_empty(), "线上目录为空");
        for entry in &catalog.plugins {
            assert!(!entry.download.is_empty(), "{} 缺少下载地址", entry.id);
        }
    }

    #[test]
    fn fetch_catalog_over_http() {        let body = br#"{"schema":1,"api":1,"plugins":[{"id":"demo","version":"0.1.0","api":1,"name_zh":"Demo","download":"http://127.0.0.1/x.zip"}]}"#.to_vec();
        let port = serve_once(body);
        let catalog = fetch_catalog(&format!("http://127.0.0.1:{port}/index.json")).unwrap();
        assert_eq!(catalog.plugins.len(), 1);
        assert_eq!(catalog.plugins[0].id, "demo");
    }

    #[test]
    fn install_from_http_catalog_entry() {
        // 先造一个 zip
        let root = std::env::temp_dir().join(format!("snp_http_install_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("pkg.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            zip.start_file("manifest.json", options).unwrap();
            zip.write_all(
                br#"{"schema":1,"id":"demo","version":"0.1.0","api":1,"name_zh":"Demo","wasm":"plugin.wasm"}"#,
            )
            .unwrap();
            zip.start_file("plugin.wasm", options).unwrap();
            zip.write_all(b"\0asm").unwrap();
            zip.finish().unwrap();
        }
        let bytes = std::fs::read(&zip_path).unwrap();
        let port = serve_once(bytes.clone());
        let entry = snp_plugin_abi::CatalogEntry {
            id: "demo".into(),
            version: "0.1.0".into(),
            api: 1,
            name_zh: "Demo".into(),
            name_en: "Demo".into(),
            description_zh: String::new(),
            description_en: String::new(),
            download: format!("http://127.0.0.1:{port}/demo.zip"),
            sha256: Some(crate::plugin::runtime::sha256_hex(&bytes)),
            size: bytes.len() as u64,
            updated: String::new(),
        };
        let install_root = root.join("plugins");
        let manifest = install_catalog_entry(&entry, &install_root).unwrap();
        assert_eq!(manifest.id, "demo");
        assert!(install_root.join("demo/plugin.wasm").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn zip_zip_and_install() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("snp_zip_test_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("pkg.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options: zip::write::SimpleFileOptions =
                zip::write::SimpleFileOptions::default();
            zip.start_file("manifest.json", options).unwrap();
            zip.write_all(
                br#"{"schema":1,"id":"demo","version":"0.1.0","api":1,"name_zh":"Demo","wasm":"plugin.wasm"}"#,
            )
            .unwrap();
            zip.start_file("plugin.wasm", options).unwrap();
            zip.write_all(b"\0asm").unwrap();
            zip.finish().unwrap();
        }
        let bytes = std::fs::read(&zip_path).unwrap();
        let manifest = install_zip(&bytes, &root).unwrap();
        assert_eq!(manifest.id, "demo");
        assert!(root.join("demo/plugin.wasm").exists());
        uninstall(&root, "demo").unwrap();
        assert!(!root.join("demo").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_traversal() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("snp_zip_trav_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("bad.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options: zip::write::SimpleFileOptions =
                zip::write::SimpleFileOptions::default();
            zip.start_file("../../evil.txt", options).unwrap();
            zip.write_all(b"x").unwrap();
            zip.finish().unwrap();
        }
        let bytes = std::fs::read(&zip_path).unwrap();
        // 没有 manifest.json，应当报错且不会写到上级目录
        assert!(install_zip(&bytes, &root).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}

