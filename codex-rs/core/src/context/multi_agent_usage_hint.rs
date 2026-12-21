use super::ContextualUserFragment;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;

/// 在继承的对话上下文前缀之后介绍子代理的开发者提示。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MultiAgentUsageHint {
    text: String,
}

impl MultiAgentUsageHint {
    // 多智能体使用提示的内容类型标识。
    pub(crate) const KIND: &str = "multi_agent.usage_hint";

    // 创建多智能体使用提示实例。
    pub(crate) fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
        }
    }
}

impl ContextualUserFragment for MultiAgentUsageHint {
    // 返回多智能体使用提示的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind(Self::KIND.to_string())
    }

    // 指定提示内容的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回提示内容的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义空的起止标记，不额外包裹提示内容。
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 将提示文本转换为 ContentItem。
    fn body(&self) -> ContentItem {
        input_text(self.text.clone())
    }
}