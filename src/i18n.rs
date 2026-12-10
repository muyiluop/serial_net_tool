//! 轻量国际化（中/英），文案表由 Python 版 `core/i18n.py` 生成。

#[path = "i18n_table.rs"]
mod table;

pub use table::lookup;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Zh => "zh",
            Lang::En => "en",
        }
    }

    pub fn from_code(code: &str) -> Lang {
        match code {
            "en" => Lang::En,
            _ => Lang::Zh,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Lang::Zh => "中文",
            Lang::En => "English",
        }
    }
}

/// Rust 版界面新增、Python 文案表中不存在的键。
fn extra(lang: Lang, key: &str) -> Option<&'static str> {
    Some(match (lang, key) {
        (Lang::Zh, "empty_log") => "暂无通信日志",
        (Lang::En, "empty_log") => "No traffic yet",
        (Lang::Zh, "bytes") => "字节数",
        (Lang::En, "bytes") => "bytes",
        (Lang::Zh, "mqtt_lwt_hint") => "遗嘱消息在连接时生效，用于异常断线通知",
        (Lang::Zh, "empty_hint_short") => "点击右上角「配置」设置参数，然后打开连接",
        (Lang::En, "empty_hint_short") => "Click Configure (gear icon), then Open to start",
        (Lang::Zh, "config_title") => "连接配置",
        (Lang::En, "config_title") => "Connection Settings",
        (Lang::Zh, "config_btn") => "配置",
        (Lang::En, "config_btn") => "Configure",
        (Lang::Zh, "config_locked") => "连接后不可修改，请先关闭连接",
        (Lang::En, "config_locked") => "Disconnect before editing the connection",
        (Lang::Zh, "config_mqtt_hint") => "发布 / 订阅 / 遗嘱在主界面的 MQTT 面板中设置",
        (Lang::En, "config_mqtt_hint") => {
            "Publish / subscribe / LWT are configured in the MQTT panel"
        }
        (Lang::Zh, "config_save_connect") => "保存并连接",
        (Lang::En, "config_save_connect") => "Save & Connect",
        (Lang::Zh, "collapse_sidebar") => "收起会话栏",
        (Lang::En, "collapse_sidebar") => "Collapse session list",
        (Lang::Zh, "expand_sidebar") => "展开会话栏",
        (Lang::En, "expand_sidebar") => "Expand session list",
        (Lang::Zh, "new_session") => "新建会话",
        (Lang::En, "new_session") => "New Session",
        (Lang::Zh, "plugins") => "插件",
        (Lang::En, "plugins") => "Plugins",
        (Lang::Zh, "theme_switch_hint") => "点击切换主题：深色 → 浅色 → 跟随系统",
        (Lang::En, "theme_switch_hint") => "Click to cycle theme: dark → light → system",
        (Lang::Zh, "err_port_required") => "请填写串口",
        (Lang::En, "err_port_required") => "Serial port is required",
        (Lang::Zh, "err_host_required") => "请填写主机地址",
        (Lang::En, "err_host_required") => "Host is required",
        (Lang::Zh, "err_port_range") => "端口需在 1–65535 之间",
        (Lang::En, "err_port_range") => "Port must be 1–65535",
        (Lang::Zh, "err_baud") => "波特率无效",
        (Lang::En, "err_baud") => "Invalid baud rate",
        (Lang::Zh, "err_delimiter") => "分隔符必须是十六进制",
        (Lang::En, "err_delimiter") => "Delimiter must be hexadecimal",
        (Lang::Zh, "modbus_decode") => "Modbus 解析",
        (Lang::En, "modbus_decode") => "Modbus Decode",
        (Lang::Zh, "reverse_tool") => "字节反转",
        (Lang::En, "reverse_tool") => "Byte Reverse",
        (Lang::Zh, "codec_tool") => "编解码工具",
        (Lang::En, "codec_tool") => "Codec Tool",
        (Lang::En, "mqtt_lwt_hint") => "LWT is applied on connect for unexpected disconnects",
        _ => return None,
    })
}

/// 取文案；缺失时回退为 key 本身（与 Python 版一致）。
pub fn tr(lang: Lang, key: &str) -> &'static str {
    lookup(lang, key)
        .or_else(|| extra(lang, key))
        .unwrap_or_else(|| leak_key(key))
}

/// 极少数动态 key（如插件名）需要返回 `&str`；用一次性泄漏换取简单签名。
fn leak_key(key: &str) -> &'static str {
    Box::leak(key.to_owned().into_boxed_str())
}

/// 按顺序替换文案中的 `{}` 占位符。
pub fn tf(lang: Lang, key: &str, args: &[&str]) -> String {
    let mut out = tr(lang, key).to_owned();
    for arg in args {
        if let Some(pos) = out.find("{}") {
            out.replace_range(pos..pos + 2, arg);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations_exist_in_both_languages() {
        assert_eq!(tr(Lang::Zh, "send"), "发送");
        assert_eq!(tr(Lang::En, "send"), "Send");
        assert_eq!(tr(Lang::Zh, "missing_key_xyz"), "missing_key_xyz");
    }

    #[test]
    fn format_replaces_placeholders_in_order() {
        assert_eq!(
            tf(Lang::Zh, "delete_confirm", &["会话A"]),
            "确定删除会话「会话A」吗？"
        );
        assert_eq!(
            tf(Lang::En, "delete_confirm", &["A"]),
            "Delete session \"A\"?"
        );
    }
}
