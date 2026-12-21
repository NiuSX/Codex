//! 分类压缩后被恢复的有界、已加框架的 Guardian 证据。
//! 保留其文本边界，以便后续审查能够识别已准入的原始内容。

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入错误类型
use codex_protocol::error::CodexErr;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入截断策略类型
use codex_protocol::protocol::TruncationPolicy;

// Guardian 保留指令片段，持有指令文本
pub(crate) struct GuardianRetainedInstructions(String);

// Guardian 保留指令实现块
impl GuardianRetainedInstructions {
    // 内容条目种类常量
    pub(crate) const KIND: &str = "guardian.retained_instructions";
}

// 从字符串尝试构造保留指令，超出每条记录上限时报错
impl TryFrom<String> for GuardianRetainedInstructions {
    type Error = CodexErr;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        // 超过 900 令牌字节预算时返回无效请求错误
        if text.len() > TruncationPolicy::Tokens(900).byte_budget() {
            return Err(CodexErr::InvalidRequest(
                "restored Guardian evidence exceeds its per-record limit".to_owned(),
            ));
        }
        Ok(Self(text))
    }
}

// 为 Guardian 保留指令实现带上下文用户片段 trait
impl ContextualUserFragment for GuardianRetainedInstructions {
    // 返回角色为 user
    fn role(&self) -> &'static str {
        "user"
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind(Self::KIND.to_owned())
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 类型标记为空
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 返回指令文本作为正文
    fn body(&self) -> ContentItem {
        input_text(self.0.clone())
    }
}