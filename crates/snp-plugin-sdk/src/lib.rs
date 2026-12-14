//! wasm 插件 SDK。
//!
//! 插件在 `wasm32-wasip1` 下编译，通过本 crate 调用宿主能力、构造 JSON 界面。
//! 导出函数的签名与 `snp-plugin-abi` 中的常量一一对应。
//!
//! 说明：wasm 目标默认 panic=abort，插件里 panic 会变成 wasm trap，
//! 由宿主捕获后禁用该插件实例，不会影响宿主进程。

pub use serde_json::{Value, json};

/// 宿主 ABI 版本（插件必须与宿主一致）。
pub const ABI_VERSION: i32 = snp_plugin_abi::ABI_VERSION;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "snp")]
unsafe extern "C" {
    #[link_name = "log"]
    fn host_log(level: i32, ptr: u32, len: u32);
    #[link_name = "send"]
    fn host_send(session: u64, ptr: u32, len: u32);
    #[link_name = "repaint"]
    fn host_repaint();
    #[link_name = "now_ms"]
    fn host_now_ms() -> u64;
    #[link_name = "save_config"]
    fn host_save_config(session: u64, ptr: u32, len: u32);
    #[link_name = "fill_send"]
    fn host_fill_send(ptr: u32, len: u32);
}

// 非 wasm 目标（`cargo test -p <插件>`）没有宿主，给一组空实现，
// 这样插件里的纯逻辑（编解码、规则、表达式）可以在本机直接跑单测。
#[cfg(not(target_arch = "wasm32"))]
unsafe fn host_log(_level: i32, _ptr: u32, _len: u32) {}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn host_send(_session: u64, _ptr: u32, _len: u32) {}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn host_repaint() {}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn host_now_ms() -> u64 {
    0
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn host_save_config(_session: u64, _ptr: u32, _len: u32) {}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn host_fill_send(_ptr: u32, _len: u32) {}

/// 宿主提供的函数。
pub mod host {
    /// 日志级别。
    pub const INFO: i32 = 0;
    pub const WARN: i32 = 1;
    pub const ERROR: i32 = 2;

    /// 写一条日志（出现在插件日志/状态栏）。
    pub fn log(level: i32, message: &str) {
        unsafe { super::host_log(level, message.as_ptr() as u32, message.len() as u32) }
    }

    pub fn info(message: &str) {
        log(INFO, message)
    }

    pub fn warn(message: &str) {
        log(WARN, message)
    }

    pub fn error(message: &str) {
        log(ERROR, message)
    }

    /// 向会话发送数据（走宿主正常发送路径：日志标 TX、统计计入）。
    pub fn send(session: u64, data: &[u8]) {
        unsafe { super::host_send(session, data.as_ptr() as u32, data.len() as u32) }
    }

    /// 请求界面重绘。
    pub fn repaint() {
        unsafe { super::host_repaint() }
    }

    /// 把文本填进当前会话的发送区（工具类插件常用）。
    pub fn fill_send(text: &str) {
        unsafe { super::host_fill_send(text.as_ptr() as u32, text.len() as u32) }
    }

    /// 宿主单调时钟（毫秒）。
    pub fn now_ms() -> u64 {
        unsafe { super::host_now_ms() }
    }

    /// 持久化插件配置（宿主写回 `session.plugins[].config`）。
    pub fn save_config(session: u64, config: &str) {
        unsafe { super::host_save_config(session, config.as_ptr() as u32, config.len() as u32) }
    }
}

/// 从插件线性内存读取 UTF-8（宿主保证合法）。
///
/// # Safety
/// `ptr`/`len` 必须来自宿主传入的有效区间。
pub unsafe fn read_str(ptr: u32, len: u32) -> &'static str {
    let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
    unsafe { std::str::from_utf8_unchecked(bytes) }
}

/// 从插件线性内存读取二进制（RX 帧、配置等）。
///
/// # Safety
/// `ptr`/`len` 必须来自宿主传入的有效区间。
pub unsafe fn read_bytes(ptr: u32, len: u32) -> &'static [u8] {
    unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) }
}

/// 把 JSON 结果打包成 `(ptr << 32) | len` 返回给宿主；宿主读取后会调用 `snp_free`。
pub fn pack_json(value: impl serde::Serialize) -> u64 {
    let text = serde_json::to_string(&value).unwrap_or_else(|_| "null".to_owned());
    let mut bytes = text.into_bytes();
    bytes.shrink_to_fit();
    let len = bytes.len() as u32;
    let ptr = bytes.as_mut_ptr() as u32;
    std::mem::forget(bytes);
    ((ptr as u64) << 32) | len as u64
}

/// 把字符串打包成 `(ptr << 32) | len`。
pub fn pack_str(text: impl Into<String>) -> u64 {
    let mut bytes = text.into().into_bytes();
    bytes.shrink_to_fit();
    let len = bytes.len() as u32;
    let ptr = bytes.as_mut_ptr() as u32;
    std::mem::forget(bytes);
    ((ptr as u64) << 32) | len as u64
}

/// 宿主用它把数据写进插件内存（由 `export_abi!` 导出为 `snp_alloc`）。
///
/// # Safety
/// 由宿主调用，`len` 为申请的字节数。
pub unsafe fn __alloc(len: u32) -> u32 {
    let mut buf = Vec::<u8>::with_capacity(len as usize);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr as u32
}

/// 释放宿主写入的缓冲区，或释放插件返回的 JSON（由 `export_abi!` 导出为 `snp_free`）。
///
/// # Safety
/// `ptr`/`len` 必须来自本 crate 的分配函数或 `pack_*`。
pub unsafe fn __free(ptr: u32, len: u32) {
    if ptr == 0 {
        return;
    }
    unsafe {
        drop(Vec::from_raw_parts(ptr as *mut u8, 0, len as usize));
    }
}

/// 导出 ABI 版本与内存分配函数。每个插件在 `lib.rs` 顶层调用一次。
#[macro_export]
macro_rules! export_abi {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn snp_abi() -> i32 {
            $crate::ABI_VERSION
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn snp_alloc(len: u32) -> u32 {
            unsafe { $crate::__alloc(len) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn snp_free(ptr: u32, len: u32) {
            unsafe { $crate::__free(ptr, len) }
        }
    };
}

/// JSON UI 小工具：手写 JSON 太啰嗦，这里提供最基础的节点构造。
pub mod ui {
    use super::{Value, json};

    pub fn vstack(children: Vec<Value>) -> Value {
        json!({"type": "vstack", "children": children})
    }

    pub fn hstack(children: Vec<Value>) -> Value {
        json!({"type": "hstack", "children": children})
    }

    pub fn label(text: impl Into<String>) -> Value {
        json!({"type": "label", "text": text.into()})
    }

    /// 次要说明文字（灰色小字）。
    pub fn dim(text: impl Into<String>) -> Value {
        json!({"type": "label", "text": text.into(), "dim": true})
    }

    pub fn separator() -> Value {
        json!({"type": "separator"})
    }

    /// 弹框：遮罩 + 居中窗口，用于编辑表单这类「占用一小会儿」的内容。
    ///
    /// `close` 是关闭时（点标题栏 ×、按 Esc）回传的控件 id，一般填「取消」按钮的 id。
    pub fn modal(
        id: &str,
        title: impl Into<String>,
        width: f64,
        close: &str,
        content: Value,
    ) -> Value {
        json!({
            "type": "modal",
            "id": id,
            "title": title.into(),
            "width": width,
            "close": close,
            "children": [content],
        })
    }

    /// 页签容器：`items` 为 `(id, 显示名, 内容节点)`。
    pub fn tabs(id: &str, value: &str, items: Vec<(String, String, Value)>) -> Value {
        let items: Vec<Value> = items
            .into_iter()
            .map(|(id, label, content)| json!({"id": id, "label": label, "content": content}))
            .collect();
        json!({"type": "tabs", "id": id, "value": value, "items": items})
    }

    pub fn button(id: &str, text: impl Into<String>) -> Value {
        json!({"type": "button", "id": id, "text": text.into()})
    }

    pub fn primary_button(id: &str, text: impl Into<String>) -> Value {
        json!({"type": "button", "id": id, "text": text.into(), "primary": true})
    }

    pub fn checkbox(id: &str, text: impl Into<String>, checked: bool) -> Value {
        json!({"type": "checkbox", "id": id, "text": text.into(), "checked": checked})
    }

    pub fn number(id: &str, value: i64, min: i64, max: i64) -> Value {
        json!({"type": "number", "id": id, "value": value, "min": min, "max": max})
    }

    pub fn text_edit(id: &str, value: impl Into<String>) -> Value {
        json!({"type": "text_edit", "id": id, "value": value.into()})
    }

    pub fn combo(id: &str, value: impl Into<String>, options: Vec<String>) -> Value {
        json!({"type": "combo", "id": id, "value": value.into(), "options": options})
    }

    /// 只读表格：`rows` 的每个单元格是字符串。
    pub fn table(id: &str, columns: Vec<&str>, rows: Vec<Vec<String>>) -> Value {
        let columns: Vec<Value> = columns.into_iter().map(Value::from).collect();
        let rows: Vec<Value> = rows
            .into_iter()
            .map(|cells| Value::Array(cells.into_iter().map(Value::from).collect()))
            .collect();
        json!({"type": "table", "id": id, "columns": columns, "rows": rows})
    }

    /// 可编辑表格：每个单元格是 `(显示文本, 可选控件 id)`，有 id 的单元格渲染成输入框。
    pub fn table_edit(
        id: &str,
        columns: Vec<&str>,
        rows: Vec<Vec<(String, Option<String>)>>,
    ) -> Value {
        let columns: Vec<Value> = columns.into_iter().map(Value::from).collect();
        let rows: Vec<Value> = rows
            .into_iter()
            .map(|cells| {
                Value::Array(
                    cells
                        .into_iter()
                        .map(|(text, edit_id)| match edit_id {
                            Some(edit_id) => json!({"text": text, "id": edit_id, "editable": true}),
                            None => json!({"text": text}),
                        })
                        .collect(),
                )
            })
            .collect();
        json!({"type": "table", "id": id, "columns": columns, "rows": rows})
    }

    pub fn status(text: impl Into<String>, level: &str) -> Value {
        json!({"type": "status", "text": text.into(), "level": level})
    }
}
