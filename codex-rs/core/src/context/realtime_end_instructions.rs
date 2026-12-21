use super::ContextualUserFragment;
use codex_prompts::END_INSTRUCTIONS;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;
use codex_protocol::protocol::REALTIME_CONVERSATION_CLOSE_TAG;
use codex_protocol::protocol::REALTIME_CONVERSATION_OPEN_TAG;

// 实时对话结束指令结构体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RealtimeEndInstructions {
    instructions: Option<String>,
}

impl RealtimeEndInstructions {
    // 创建默认的实时对话结束指令实例。
    pub(crate) fn new() -> Self {
        Self { instructions: None }
    }

    // 创建包含自定义结束指令的实例。
    pub(crate) fn with_instructions(instructions: impl Into<String>) -> Self {
        Self {
            instructions: Some(instructions.into()),
        }
    }
}

impl ContextualUserFragment for RealtimeEndInstructions {
    // 返回实时对话结束指令的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("realtime_conversation.end_instructions".to_string())
    }

    // 指定指令内容的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回实时对话结束指令的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 获取实时对话结束指令对应的 XML 标记。
    fn type_markers() -> (&'static str, &'static str) {
        (
            REALTIME_CONVERSATION_OPEN_TAG,
            REALTIME_CONVERSATION_CLOSE_TAG,
        )
    }

    // 优先使用自定义指令，否则使用默认结束指令。
    fn body(&self) -> ContentItem {
        let instructions = self
            .instructions
            .as_deref()
            .unwrap_or_else(|| END_INSTRUCTIONS.trim());
        // 将结束指令转换为文本内容。
        input_text(format!("\n{instructions}\n"))
    }
}