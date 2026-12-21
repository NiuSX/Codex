use super::ContextualUserFragment;
use codex_protocol::approvals::NetworkPolicyAmendment;
use codex_protocol::approvals::NetworkPolicyRuleAction;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;

// 已保存的网络规则信息。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NetworkRuleSaved {
    action: NetworkPolicyRuleAction,
    host: String,
}

impl NetworkRuleSaved {
    // 根据网络策略修改记录创建实例。
    pub(crate) fn new(amendment: &NetworkPolicyAmendment) -> Self {
        Self {
            action: amendment.action,
            host: amendment.host.clone(),
        }
    }
}

impl ContextualUserFragment for NetworkRuleSaved {
    // 返回网络规则保存事件的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("network_proxy.rule_saved".to_string())
    }

    // 指定提示内容的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回内容的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义空的起止标记。
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 根据规则动作生成保存结果提示。
    fn body(&self) -> ContentItem {
        let (action, list_name) = match self.action {
            // 允许访问时使用允许列表。
            NetworkPolicyRuleAction::Allow => ("Allowed", "allowlist"),
            // 拒绝访问时使用拒绝列表。
            NetworkPolicyRuleAction::Deny => ("Denied", "denylist"),
        };
        input_text(format!(
            "{action} network rule saved in execpolicy ({list_name}): {}",
            self.host
        ))
    }
}