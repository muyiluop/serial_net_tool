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
        (Lang::Zh, "empty_hint_short") => "在上方配置好参数后点击「打开」开始收发",
        (Lang::En, "empty_hint_short") => "Configure above and click Open to start",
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
