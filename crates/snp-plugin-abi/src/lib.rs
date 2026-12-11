//! 插件 ABI：宿主与 wasm 插件共用的常量、注册信息结构。
//!
//! WASM 侧不能传函数指针，全部通过固定导出名 + 索引调用，字符串一律走
//! 插件线性内存 `(ptr, len)`，由宿主通过 `snp_alloc` / `snp_free` 读写。

/// 接口版本。宿主只加载 `snp_abi()` 返回值等于此常量的插件。
pub const ABI_VERSION: i32 = 1;

/// 宿主导入模块名（wasm `import` 的 module 字段）。
pub const HOST_MODULE: &str = "snp";

pub mod import {
    pub const LOG: &str = "log";
    pub const SEND: &str = "send";
    pub const REPAINT: &str = "repaint";
    pub const NOW_MS: &str = "now_ms";
    pub const SAVE_CONFIG: &str = "save_config";
    /// 把文本填进当前会话的发送区（工具类插件用）。
    pub const FILL_SEND: &str = "fill_send";
}

pub mod export {
    pub const ABI: &str = "snp_abi";
    pub const REGISTER: &str = "snp_register";
    pub const ALLOC: &str = "snp_alloc";
    pub const FREE: &str = "snp_free";

    pub const PROTOCOL_ATTACH: &str = "snp_protocol_attach";
    pub const PROTOCOL_DETACH: &str = "snp_protocol_detach";
    pub const PROTOCOL_RX: &str = "snp_protocol_rx";
    pub const PROTOCOL_TX: &str = "snp_protocol_tx";
    pub const PROTOCOL_TICK: &str = "snp_protocol_tick";
    pub const PROTOCOL_UI: &str = "snp_protocol_ui";
    pub const PROTOCOL_EVENT: &str = "snp_protocol_event";
    pub const PROTOCOL_SAVE: &str = "snp_protocol_save";

    /// 工具类插件：`(tool_idx, ctx_ptr, ctx_len) -> i64`（JSON UI）
    pub const TOOL_UI: &str = "snp_tool_ui";
    /// 工具类插件：`(tool_idx, ctx_ptr, ctx_len, ev_ptr, ev_len)`
    pub const TOOL_EVENT: &str = "snp_tool_event";
    /// 工具类插件：`(tool_idx, now_ms)`
    pub const TOOL_TICK: &str = "snp_tool_tick";
}

/// 扩展注册信息（`snp_register` 返回的 JSON）。
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Registration {
    #[serde(default)]
    pub protocols: Vec<ProtocolInfo>,
    #[serde(default)]
    pub tools: Vec<ToolInfo>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ProtocolInfo {
    /// 协议 id，会话绑定里持久化用。
    pub id: String,
    pub name_zh: String,
    #[serde(default)]
    pub name_en: String,
    /// 允许挂载的会话类型（"serial"/"tcp_client"/"tcp_server"/"udp"/"mqtt"）；
    /// 空表示任意。
    #[serde(default)]
    pub kinds: Vec<String>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ToolInfo {
    pub id: String,
    pub name_zh: String,
    #[serde(default)]
    pub name_en: String,
    #[serde(default)]
    pub description_zh: String,
    #[serde(default)]
    pub description_en: String,
}

impl ToolInfo {
    pub fn name(&self, zh: bool) -> &str {
        if zh || self.name_en.is_empty() {
            &self.name_zh
        } else {
            &self.name_en
        }
    }

    pub fn description(&self, zh: bool) -> &str {
        if zh || self.description_en.is_empty() {
            &self.description_zh
        } else {
            &self.description_en
        }
    }
}

impl Registration {
    pub fn protocol(&self, id: &str) -> Option<(usize, &ProtocolInfo)> {
        self.protocols.iter().enumerate().find(|(_, p)| p.id == id)
    }
}

/// 插件清单（`manifest.json`）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Manifest {
    #[serde(default = "default_schema")]
    pub schema: u32,
    pub id: String,
    pub version: String,
    #[serde(default)]
    pub api: i32,
    #[serde(default)]
    pub name_zh: String,
    #[serde(default)]
    pub name_en: String,
    #[serde(default)]
    pub description_zh: String,
    #[serde(default)]
    pub description_en: String,
    #[serde(default)]
    pub authors: Vec<String>,
    /// 相对插件目录的 wasm 文件名。
    #[serde(default = "default_wasm")]
    pub wasm: String,
    #[serde(default)]
    pub sha256: Option<String>,
    /// 插件声明的能力，仅作展示。
    #[serde(default)]
    pub permissions: Vec<String>,
}

fn default_schema() -> u32 {
    1
}

fn default_wasm() -> String {
    "plugin.wasm".to_owned()
}

impl Manifest {
    pub fn name(&self, zh: bool) -> &str {
        if zh || self.name_en.is_empty() {
            &self.name_zh
        } else {
            &self.name_en
        }
    }
}

/// 在线目录索引（`index.json`）。
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Catalog {
    #[serde(default)]
    pub schema: u32,
    #[serde(default)]
    pub plugins: Vec<CatalogEntry>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub version: String,
    #[serde(default)]
    pub api: i32,
    #[serde(default)]
    pub name_zh: String,
    #[serde(default)]
    pub name_en: String,
    #[serde(default)]
    pub description_zh: String,
    #[serde(default)]
    pub description_en: String,
    /// zip 下载地址。
    pub download: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub updated: String,
}

impl CatalogEntry {
    pub fn name(&self, zh: bool) -> &str {
        if zh || self.name_en.is_empty() {
            &self.name_zh
        } else {
            &self.name_en
        }
    }

    pub fn description(&self, zh: bool) -> &str {
        if zh || self.description_en.is_empty() {
            &self.description_zh
        } else {
            &self.description_en
        }
    }
}

/// 会话绑定（持久化在 `Session.plugins`）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Binding {
    /// 插件 id。
    pub plugin: String,
    /// 协议 id。
    pub protocol: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub config: serde_json::Value,
}

fn default_enabled() -> bool {
    true
}

impl Binding {
    pub fn new(plugin: impl Into<String>, protocol: impl Into<String>) -> Self {
        Self {
            plugin: plugin.into(),
            protocol: protocol.into(),
            enabled: true,
            config: serde_json::Value::Null,
        }
    }
}

/// 插件面板 UI 事件（宿主 → 插件）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct UiEvent {
    pub id: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
}

impl UiEvent {
    pub fn click(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: "click".into(),
            value: None,
        }
    }
}
