use super::ContextualUserFragment;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;
use codex_protocol::protocol::REALTIME_CONVERSATION_CLOSE_TAG;
use codex_protocol::protocol::REALTIME_CONVERSATION_OPEN_TAG;

// 自定义实时对话开始指令结构体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RealtimeStartWithInstructions {
    instructions: String,
}

impl RealtimeStartWithInstructions {
    // 创建包含自定义指令的实例。
    pub(crate) fn new(instructions: impl Into<String>) -> Self {
        Self {
            instructions: instructions.into(),
        }
    }
}

impl ContextualUserFragment for RealtimeStartWithInstructions {
    // 返回自定义实时对话开始指令的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("realtime_conversation.custom_start_instructions".to_string())
    }

    // 指定指令内容的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回指令内容的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 获取实时对话对应的 XML 标记。
    fn type_markers() -> (&'static str, &'static str) {
        (
            REALTIME_CONVERSATION_OPEN_TAG,
            REALTIME_CONVERSATION_CLOSE_TAG,
        )
    }

    // 将自定义开始指令转换为文本内容。
    fn body(&self) -> ContentItem {
        input_text(format!("\n{}\n", self.instructions))
    }
}