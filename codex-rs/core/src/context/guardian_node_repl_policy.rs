// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入已解析模型消息类型
use codex_prompts::ResolvedModelMessages;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// Guardian 节点 REPL 策略片段，持有策略文本
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GuardianNodeReplPolicy {
    // 策略文本
    policy: String,
}

// Guardian 节点 REPL 策略实现块
impl GuardianNodeReplPolicy {
    // 从已解析模型消息中提取自动审查的节点 REPL 策略
    pub(crate) fn from_messages(model_messages: ResolvedModelMessages<'_>) -> Self {
        let policy = model_messages.auto_review().node_repl_policy;
        Self {
            policy: policy.to_string(),
        }
    }
}

// 为 Guardian 节点 REPL 策略实现带上下文用户片段 trait
impl ContextualUserFragment for GuardianNodeReplPolicy {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("guardian.node_repl_policy".to_string())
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

    // 返回策略文本作为正文
    fn body(&self) -> ContentItem {
        input_text(self.policy.clone())
    }
}