use super::ContextualUserFragment;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;

// 插件指令信息结构体。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PluginInstructions {
    text: String,
}

impl PluginInstructions {
    // 创建插件指令实例。
    pub(crate) fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }
}

impl ContextualUserFragment for PluginInstructions {
    // 返回插件指令的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("plugins.instructions".to_string())
    }

    // 指定指令内容的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回指令内容的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义空的起止标记。
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 将插件指令文本转换为 ContentItem。
    fn body(&self) -> ContentItem {
        input_text(self.text.clone())
    }
}