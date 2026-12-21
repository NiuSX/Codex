use super::ContextualUserFragment;
use codex_prompts::START_INSTRUCTIONS;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;
use codex_protocol::protocol::REALTIME_CONVERSATION_CLOSE_TAG;
use codex_protocol::protocol::REALTIME_CONVERSATION_OPEN_TAG;

// 实时对话开始指令结构体。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RealtimeStartInstructions;

impl ContextualUserFragment for RealtimeStartInstructions {
    // 返回实时对话开始指令的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("realtime_conversation.start_instructions".to_string())
    }

    // 指定指令内容的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回实时对话开始指令的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 获取实时对话开始指令对应的 XML 标记。
    fn type_markers() -> (&'static str, &'static str) {
        (
            REALTIME_CONVERSATION_OPEN_TAG,
            REALTIME_CONVERSATION_CLOSE_TAG,
        )
    }

    // 获取默认开始指令并转换为文本内容。
    fn body(&self) -> ContentItem {
        input_text(format!("\n{}\n", START_INSTRUCTIONS.trim()))
    }
}