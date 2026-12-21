//! 标记用于在 Guardian 审查中解读用户回复的助手证据。
//! 助手文本仅为对话上下文，绝不授予授权。

// 引入保留的用户消息类型
use codex_history::RetainedUserMessage;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;

// Guardian 助手上下文片段，借用助手文本
struct GuardianAssistantContext<'a>(&'a str);

// 为 Guardian 助手上下文实现带上下文用户片段 trait
impl ContextualUserFragment for GuardianAssistantContext<'_> {
    // 返回角色为 assistant
    fn role(&self) -> &'static str {
        "assistant"
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("guardian.assistant_context".to_owned())
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 类型标记为空
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 返回助手文本作为正文
    fn body(&self) -> ContentItem {
        input_text(self.0)
    }
}

/// 在校验整条带角色标签的消息是否满足保留证据预算后，
/// 通过其类型化片段渲染原始助手上下文。
pub fn render_retained_assistant_context(message: &RetainedUserMessage) -> Option<String> {
    // 先通过 Guardian 上下文的证据预算校验
    codex_guardian_context::retained_assistant_message(message)?;
    render_original_assistant_context(message)
}

/// 保留宿主片段边界，同时延迟请求大小准入校验。
pub fn render_original_assistant_context(message: &RetainedUserMessage) -> Option<String> {
    // 消息不完整时返回 None
    if !message.complete {
        return None;
    }
    // 通过助手上下文片段渲染并提取文本
    Some(
        GuardianAssistantContext(&message.text)
            .render()
            .into_text()
            .unwrap_or_default(),
    )
}