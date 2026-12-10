//! HTTP 出站请求：每次请求前自动识别系统代理。
//!
//! 识别顺序（与浏览器/桌面软件的习惯一致）：
//!
//! 1. 环境变量 `HTTPS_PROXY` / `HTTP_PROXY` / `ALL_PROXY`（大小写都认）；
//! 2. Windows「设置 → 网络和 Internet → 代理」里的手动代理，即注册表
//!    `Internet Settings` 的 `ProxyEnable` + `ProxyServer`，支持
//!    `http=…;https=…` 这种按协议分开的写法；
//! 3. 只配了自动配置脚本（PAC，`AutoConfigURL`）时，尽力从脚本里取出
//!    第一个 `PROXY host:port`；解析不出就直连（不做 JS 求值）。
//!
//! `NO_PROXY` / `ProxyOverride` 里列出的主机走直连。
//!
//! 插件目录、插件 zip 都走这里，所以代理一旦在系统里打开，取插件就会自动
//! 经过代理，不需要在应用里再填一遍。

use std::time::Duration;

use crate::i18n::Lang;

/// 代理从哪里来（用于界面上的一行说明）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxySource {
    /// 环境变量（记录变量名）。
    Env(&'static str),
    /// Windows 系统设置里的手动代理。
    System,
    /// PAC 自动配置脚本。
    Pac,
}

impl ProxySource {
    pub fn label(self, lang: Lang) -> String {
        match (lang, self) {
            (Lang::Zh, ProxySource::Env(name)) => format!("环境变量 {name}"),
            (Lang::En, ProxySource::Env(name)) => format!("environment {name}"),
            (Lang::Zh, ProxySource::System) => "Windows 系统代理".into(),
            (Lang::En, ProxySource::System) => "Windows system proxy".into(),
            (Lang::Zh, ProxySource::Pac) => "自动配置脚本".into(),
            (Lang::En, ProxySource::Pac) => "PAC script".into(),
        }
    }
}

/// 一次代理判定结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyConfig {
    /// 形如 `http://127.0.0.1:7890`。
    pub url: String,
    pub source: ProxySource,
    /// 命中这些规则的域名直连。
    pub bypass: Vec<String>,
}

/// 目标 URL 的协议：`http` 或 `https`。
pub fn scheme_of(url: &str) -> &str {
    match url.split_once("://") {
        Some((scheme, _)) if scheme.eq_ignore_ascii_case("https") => "https",
        _ => "http",
    }
}

/// 从 URL 里取主机名（去掉协议、账号密码、端口和路径）。
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let rest = rest.rsplit_once('@').map(|(_, r)| r).unwrap_or(rest);
    if rest.is_empty() {
        return None;
    }
    // IPv6 字面量：[::1]:8080
    if let Some(inner) = rest.strip_prefix('[') {
        let end = inner.find(']')?;
        return Some(inner[..end].to_ascii_lowercase());
    }
    let host = rest.split(':').next().unwrap_or(rest);
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// 解析注册表 `ProxyServer`：
///
/// - `127.0.0.1:7890` —— 所有协议共用一个；
/// - `http=127.0.0.1:7890;https=127.0.0.1:7890` —— 按协议区分；
/// - 带 `socks=` 的只取 http/https 项（当前运行时没编 SOCKS 支持）。
pub fn pick_proxy_server(server: &str, scheme: &str) -> Option<String> {
    let server = server.trim();
    if server.is_empty() {
        return None;
    }
    if !server.contains('=') {
        return Some(normalize_proxy(server));
    }

    let mut http = None;
    let mut https = None;
    for part in server.split(';') {
        let part = part.trim();
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match key.trim().to_ascii_lowercase().as_str() {
            "http" => http = Some(normalize_proxy(value)),
            "https" => https = Some(normalize_proxy(value)),
            _ => {}
        }
    }
    if scheme == "https" {
        https.or(http)
    } else {
        http.or(https)
    }
}

/// 补全代理地址的协议前缀。
fn normalize_proxy(addr: &str) -> String {
    let addr = addr.trim().trim_end_matches('/');
    if addr.contains("://") {
        addr.to_ascii_lowercase()
    } else {
        format!("http://{addr}")
    }
}

/// 判断主机是否命中 `NO_PROXY` / `ProxyOverride` 规则。
///
/// 支持 `*`、`example.com`、`*.example.com`、`.example.com`、
/// `10.*`、`host:port`，以及 Windows 的 `<local>`（不含点的内网名）。
pub fn is_bypassed(host: &str, bypass: &[String]) -> bool {
    let host = host.trim_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    bypass.iter().any(|raw| {
        let rule = raw.trim().trim_matches(';').trim().to_ascii_lowercase();
        if rule.is_empty() {
            return false;
        }
        if rule == "<local>" {
            return !host.contains('.');
        }
        if rule == "*" {
            return true;
        }
        // 去掉规则里的端口
        let rule = if let Some(inner) = rule.strip_prefix('[') {
            inner.split(']').next().unwrap_or(inner).to_owned()
        } else if rule.matches(':').count() == 1 {
            rule.split(':').next().unwrap_or(&rule).to_owned()
        } else {
            rule.clone()
        };
        let rule = rule.trim_matches('.');
        if let Some(suffix) = rule.strip_prefix("*.") {
            return host == suffix || host.ends_with(&format!(".{suffix}"));
        }
        if let Some(prefix) = rule.strip_suffix(".*") {
            return host == prefix || host.starts_with(&format!("{prefix}."));
        }
        if rule.starts_with('.') {
            return host.ends_with(rule);
        }
        host == rule || host.ends_with(&format!(".{rule}"))
    })
}

/// 环境变量里的代理（按目标协议挑，`NO_PROXY` 一并带上）。
fn env_proxy(scheme: &str) -> Option<ProxyConfig> {
    const HTTPS: &[&str] = &["HTTPS_PROXY", "https_proxy"];
    const HTTP: &[&str] = &["HTTP_PROXY", "http_proxy"];
    let all: &[&str] = &["ALL_PROXY", "all_proxy"];
    let order: Vec<&'static str> = if scheme == "https" {
        HTTPS
            .iter()
            .chain(all)
            .chain(HTTP.iter())
            .copied()
            .collect()
    } else {
        HTTP.iter().chain(all).copied().collect()
    };
    for name in order {
        let Ok(value) = std::env::var(name) else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        return Some(ProxyConfig {
            url: normalize_proxy(value),
            source: ProxySource::Env(name),
            bypass: split_list(
                &std::env::var("NO_PROXY")
                    .or_else(|_| std::env::var("no_proxy"))
                    .unwrap_or_default(),
                ',',
            ),
        });
    }
    None
}

fn split_list(text: &str, sep: char) -> Vec<String> {
    text.split(sep)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_owned())
        .collect()
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
    };

    const IE_SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 读一个字符串值（失败返回 `None`）。
    pub fn string_value(name: &str) -> Option<String> {
        let subkey = wide(IE_SETTINGS);
        let value = wide(name);
        let mut size: u32 = 0;
        // SAFETY: 字符串以 NUL 结尾；先问长度，缓冲区传空指针。
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if status != 0 || size == 0 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
        let mut size = (buf.len() * 2) as u32;
        // SAFETY: 缓冲区按字节数给出，长度与容量匹配。
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                &mut size,
            )
        };
        if status != 0 {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }

    /// 读一个 DWORD 值。
    pub fn dword_value(name: &str) -> Option<u32> {
        let subkey = wide(IE_SETTINGS);
        let value = wide(name);
        let mut data: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: 缓冲区大小与目标类型一致。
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
        (status == 0).then_some(data)
    }
}

#[cfg(not(windows))]
mod win {
    pub fn string_value(_name: &str) -> Option<String> {
        None
    }

    pub fn dword_value(_name: &str) -> Option<u32> {
        None
    }
}

/// Windows 系统设置里的手动代理。
fn system_proxy(scheme: &str) -> Option<ProxyConfig> {
    if win::dword_value("ProxyEnable") != Some(1) {
        return None;
    }
    let server = win::string_value("ProxyServer")?;
    let url = pick_proxy_server(&server, scheme)?;
    let bypass = split_list(&win::string_value("ProxyOverride").unwrap_or_default(), ';');
    Some(ProxyConfig {
        url,
        source: ProxySource::System,
        bypass,
    })
}

/// 只有 PAC（自动配置脚本）时，从脚本里捞第一个 `PROXY host:port`。
///
/// 结果缓存 60 秒，避免每次请求都重新下载脚本（脚本本身通常也只是静态文件）。
fn pac_proxy() -> Option<ProxyConfig> {
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    /// (上次解析时间, 结果)
    type Cache = Mutex<Option<(Instant, Option<ProxyConfig>)>>;

    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if let Some((at, value)) = guard.as_ref()
        && now.duration_since(*at) < Duration::from_secs(60)
    {
        return value.clone();
    }
    let value = pac_proxy_uncached();
    *guard = Some((now, value.clone()));
    value
}

fn pac_proxy_uncached() -> Option<ProxyConfig> {
    let pac_url = win::string_value("AutoConfigURL")?;
    let pac_url = pac_url.trim();
    if !(pac_url.starts_with("http://") || pac_url.starts_with("https://")) {
        return None;
    }

    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(3)))
        .proxy(None)
        .build()
        .new_agent();
    let body = agent
        .get(pac_url)
        .call()
        .ok()?
        .body_mut()
        .read_to_vec()
        .ok()?;
    let text = String::from_utf8_lossy(&body);
    let addr = find_pac_proxy(&text)?;
    Some(ProxyConfig {
        url: normalize_proxy(&addr),
        source: ProxySource::Pac,
        bypass: Vec::new(),
    })
}

/// 从 PAC 文本里找第一个 `PROXY host:port`（忽略 `SOCKS`/`HTTPS` 关键字）。
pub fn find_pac_proxy(text: &str) -> Option<String> {
    let upper = text.to_ascii_uppercase();
    let mut from = 0;
    while let Some(idx) = upper[from..].find("PROXY ") {
        let start = from + idx + "PROXY ".len();
        let tail = &text[start..];
        let token: String = tail
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
            .collect();
        let token = token.trim_matches([':', '[', ']']).to_owned();
        if let Some((host, port)) = token.rsplit_once(':') {
            if !host.is_empty() && port.parse::<u16>().is_ok() {
                return Some(token);
            }
        }
        from = start;
    }
    None
}

/// 判定本次请求要走哪个代理（`None` = 直连）。
pub fn detect(scheme: &str) -> Option<ProxyConfig> {
    if let Some(p) = env_proxy(scheme) {
        return Some(p);
    }
    if let Some(p) = system_proxy(scheme) {
        return Some(p);
    }
    pac_proxy()
}

/// 实际用于某条 URL 的代理：命中原机直连规则时返回 `None`。
pub fn proxy_for(url: &str) -> Option<ProxyConfig> {
    let cfg = detect(scheme_of(url))?;
    if let Some(host) = host_of(url) {
        if is_bypassed(&host, &cfg.bypass) {
            return None;
        }
    }
    Some(cfg)
}

/// 带系统代理配置的 `ureq` Agent。
pub fn agent(url: &str, timeout: Duration) -> ureq::Agent {
    agent_via(timeout, proxy_for(url))
}

/// 指定代理构建 Agent（`None` = 直连），测试与实际请求共用一套逻辑。
pub fn agent_via(timeout: Duration, proxy: Option<ProxyConfig>) -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent(concat!("serial_net_tool/", env!("CARGO_PKG_VERSION")));
    builder = builder.proxy(proxy.and_then(|p| ureq::Proxy::new(&p.url).ok()));
    builder.build().new_agent()
}

/// 界面上显示的代理状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProxyStatus {
    /// 直连。
    Direct,
    /// 已确定代理地址。
    Proxy(ProxyConfig),
    /// 只配了自动配置脚本：地址要等请求时解析脚本才知道。
    Pac(String),
}

/// 界面用：当前代理状态（只查注册表/环境变量，不访问网络），带 2 秒缓存。
pub fn status() -> ProxyStatus {
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    /// (上次检测时间, 结果)
    type Cache = Mutex<Option<(Instant, ProxyStatus)>>;

    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if let Some((at, value)) = guard.as_ref()
        && now.duration_since(*at) < Duration::from_secs(2)
    {
        return value.clone();
    }
    let value = match env_proxy("https").or_else(|| system_proxy("https")) {
        Some(cfg) => ProxyStatus::Proxy(cfg),
        None => match win::string_value("AutoConfigURL") {
            Some(url) if !url.trim().is_empty() => ProxyStatus::Pac(url.trim().to_owned()),
            _ => ProxyStatus::Direct,
        },
    };
    *guard = Some((now, value.clone()));
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_scheme_specific_proxy() {
        let server = "http=127.0.0.1:7890;https=127.0.0.1:7891";
        assert_eq!(
            pick_proxy_server(server, "http").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            pick_proxy_server(server, "https").as_deref(),
            Some("http://127.0.0.1:7891")
        );
        // 只有 http 项时，https 也复用它（HTTP CONNECT 代理）
        assert_eq!(
            pick_proxy_server("http=10.0.0.2:8080", "https").as_deref(),
            Some("http://10.0.0.2:8080")
        );
    }

    #[test]
    fn picks_plain_proxy() {
        assert_eq!(
            pick_proxy_server(" 127.0.0.1:7890 ", "https").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            pick_proxy_server("http://proxy.lan:3128", "http").as_deref(),
            Some("http://proxy.lan:3128")
        );
        assert_eq!(pick_proxy_server("socks=127.0.0.1:1080", "http"), None);
        assert_eq!(pick_proxy_server("  ", "http"), None);
    }

    #[test]
    fn bypass_rules() {
        let rules = |s: &str| split_list(s, ',');
        assert!(is_bypassed("github.com", &rules("github.com")));
        assert!(is_bypassed(
            "raw.githubusercontent.com",
            &rules("*.githubusercontent.com")
        ));
        assert!(is_bypassed("a.example.com", &rules(".example.com")));
        assert!(is_bypassed("a.example.com", &rules("example.com")));
        assert!(is_bypassed("192.168.1.9", &rules("192.168.*")));
        assert!(is_bypassed("nas", &rules("<local>")));
        assert!(!is_bypassed("nas.lan", &rules("<local>")));
        assert!(is_bypassed("anything", &rules("*")));
        assert!(!is_bypassed("github.com", &rules("localhost,127.0.0.1")));
    }

    #[test]
    fn finds_pac_proxy_line() {
        let pac = r#"
function FindProxyForURL(url, host) {
    if (isPlainHostName(host)) return "DIRECT";
    return "PROXY 10.1.2.3:8080; DIRECT";
}"#;
        assert_eq!(find_pac_proxy(pac).as_deref(), Some("10.1.2.3:8080"));
        assert_eq!(find_pac_proxy("return 'DIRECT';"), None);
        assert_eq!(find_pac_proxy(""), None);
    }

    /// 手动查看本机识别到的代理（不访问网络）：
    /// `cargo test --lib show_detected_proxy -- --ignored --nocapture`
    #[test]
    #[ignore = "依赖本机代理设置，手动查看"]
    fn show_detected_proxy() {
        for scheme in ["http", "https"] {
            eprintln!("{scheme}: {:?}", detect(scheme));
        }
    }

    #[test]
    fn parses_host_and_scheme() {
        assert_eq!(
            host_of("https://user:pw@Example.COM:8443/x?y"),
            Some("example.com".into())
        );
        assert_eq!(host_of("http://[::1]:8080/"), Some("::1".into()));
        assert_eq!(host_of("not a url"), Some("not a url".into()));
        assert_eq!(scheme_of("https://a"), "https");
        assert_eq!(scheme_of("HTTP://a"), "http");
    }

    /// 起一个只回一次的最小 HTTP 代理：ureq 用 `CONNECT` 建立隧道，
    /// 所以这里先回 `200 Connection Established`，再按普通请求回 body。
    /// 把收到的请求行（隧道前 / 隧道内）通过通道发出来，供断言走的是代理。
    fn proxy_once(body: &'static [u8]) -> (u16, std::sync::mpsc::Receiver<String>) {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        fn read_head(reader: &mut BufReader<std::net::TcpStream>) -> String {
            let mut head = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    head.push_str(&line);
                    break;
                }
                head.push_str(&line);
            }
            head
        }

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let first = read_head(&mut reader);
            let mut request_line = first.lines().next().unwrap_or_default().trim().to_owned();
            let mut stream = reader.into_inner();
            if request_line.starts_with("CONNECT ") {
                write!(
                    stream,
                    "HTTP/1.1 200 Connection Established\r\nProxy-Agent: test\r\n\r\n"
                )
                .unwrap();
                stream.flush().unwrap();
                let mut reader = BufReader::new(stream);
                let inner = read_head(&mut reader);
                let inner_line = inner.lines().next().unwrap_or_default().trim().to_owned();
                request_line = format!("{request_line} | {inner_line}");
                stream = reader.into_inner();
            }
            tx.send(request_line).unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(body).unwrap();
        });
        (port, rx)
    }

    #[test]
    fn agent_routes_through_proxy() {
        let (port, rx) = proxy_once(b"hello");
        let cfg = ProxyConfig {
            url: format!("http://127.0.0.1:{port}"),
            source: ProxySource::System,
            bypass: Vec::new(),
        };
        let agent = agent_via(Duration::from_secs(10), Some(cfg));
        let body = agent
            .get("http://example.com/x")
            .call()
            .unwrap()
            .body_mut()
            .read_to_vec()
            .unwrap();
        assert_eq!(body, b"hello");
        // 走代理时先发 CONNECT 建隧道，隧道里才是普通请求行
        let line = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(line, "CONNECT example.com:80 HTTP/1.1 | GET /x HTTP/1.1");
    }
}
