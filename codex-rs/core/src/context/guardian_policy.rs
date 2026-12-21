// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

/// 提供给 Guardian 审查者的隔离开发者策略。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GuardianPolicy {
    // 策略文本
    policy: String,
}

// Guardian 策略实现块
impl GuardianPolicy {
    // 从可转换为字符串的策略构造实例
    pub(crate) fn new(policy: impl Into<String>) -> Self {
        Self {
            policy: policy.into(),
        }
    }
}

// 为 Guardian 策略实现带上下文用户片段 trait
impl ContextualUserFragment for GuardianPolicy {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("guardian.policy".to_string())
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