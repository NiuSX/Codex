use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;
use codex_protocol::protocol::AgentStatus;

use super::ContextualUserFragment;

// 子代理状态通知结构体。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SubagentNotification {
    // 子代理的路径引用。
    pub(crate) agent_reference: String,
    // 子代理当前的运行状态。
    pub(crate) status: AgentStatus,
}

impl SubagentNotification {
    // 创建子代理状态通知实例。
    pub(crate) fn new(agent_reference: impl Into<String>, status: AgentStatus) -> Self {
        Self {
            agent_reference: agent_reference.into(),
            status,
        }
    }
}

impl ContextualUserFragment for SubagentNotification {
    // 返回子代理通知的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("multi_agent.subagent_notification".to_string())
    }

    // 指定通知内容的角色为 user。
    fn role(&self) -> &'static str {
        "user"
    }

    // 返回子代理通知的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义子代理通知的 XML 标记。
    fn type_markers() -> (&'static str, &'static str) {
        ("<subagent_notification>", "</subagent_notification>")
    }

    // 将子代理路径和状态序列化为 JSON 文本。
    fn body(&self) -> ContentItem {
        input_text(format!(
            "\n{}\n",
            serde_json::json!({
                "agent_path": &self.agent_reference,
                "status": &self.status,
            })
        ))
    }
}