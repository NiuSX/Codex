// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入自动审查拒绝动作的审批开发者前缀常量
use crate::guardian::AUTO_REVIEW_DENIED_ACTION_APPROVAL_DEVELOPER_PREFIX;
// 引入人工审批内容种类常量
use codex_guardian_context::MANUAL_APPROVAL_CONTENT_KIND;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// Guardian 已批准动作片段，持有已批准动作的 JSON
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GuardianApprovedAction {
    // 已批准动作的 JSON 文本
    approved_action_json: String,
}

// Guardian 已批准动作实现块
impl GuardianApprovedAction {
    // 内容条目种类常量，复用人工审批内容种类
    pub(crate) const KIND: &str = MANUAL_APPROVAL_CONTENT_KIND;

    // 以已批准动作 JSON 构造实例
    pub(crate) fn new(approved_action_json: String) -> Self {
        Self {
            approved_action_json,
        }
    }
}

// 为 Guardian 已批准动作实现带上下文用户片段 trait
impl ContextualUserFragment for GuardianApprovedAction {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind(Self::KIND.to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 类型标记为空
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 返回含审批前缀与限定说明的批准动作正文
    fn body(&self) -> ContentItem {
        let approval_prefix = AUTO_REVIEW_DENIED_ACTION_APPROVAL_DEVELOPER_PREFIX;
        let approved_action_json = &self.approved_action_json;
        input_text(format!(
            r#"{approval_prefix}

Treat this as approval to perform that exact action in the same context in which it was originally requested.
Do not assume this also authorizes similar operations with different payloads.

Approved action:
{approved_action_json}"#
        ))
    }
}