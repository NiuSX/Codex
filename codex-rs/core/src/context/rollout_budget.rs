use super::ContextualUserFragment;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;

// 会话运行预算上下文结构体。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RolloutBudgetContext {
    // 当前会话剩余的预算单位数量。
    pub(crate) remaining_units: f64,
}

impl ContextualUserFragment for RolloutBudgetContext {
    // 返回会话预算上下文的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("rollout_budget.remaining_tokens".to_string())
    }

    // 指定上下文内容的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回会话预算内容的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义会话预算内容的 XML 标记。
    fn type_markers() -> (&'static str, &'static str) {
        ("<rollout_budget>\n", "\n</rollout_budget>")
    }

    // 将剩余预算单位转换为提示文本。
    fn body(&self) -> ContentItem {
        // Weighted tokens 是历史遗留表述，提供商返回的预算单位可能是不透明的。
        input_text(format!(
            "You have {} weighted tokens left in the shared session token budget.",
            self.remaining_units
        ))
    }
}