//! 针对因聚合输入预算而被省略的证据的有界审查提示。

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

/// 标识证据不完整，但不暗示额外的权限。
pub struct GuardianBudgetOmission;

// 为 Guardian 预算省略实现带上下文用户片段 trait
impl ContextualUserFragment for GuardianBudgetOmission {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("guardian.context_omission".to_owned())
    }

    // 返回角色为 user
    fn role(&self) -> &'static str {
        "user"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回预算省略的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        (
            "<guardian_context_omission>",
            "</guardian_context_omission>",
        )
    }

    // 返回说明证据被省略且不得据此推断授权的固定正文
    fn body(&self) -> ContentItem {
        input_text("Conversation evidence, tool descriptions, or images were omitted or shortened to fit the review input budget. User instructions and prior approvals may be incomplete where marked. Do not infer authorization from missing evidence or treat a partial grant as overriding an omitted restriction.".to_owned())
    }
}