//! 在已选择加入的 Guardian 审查中检索历史授权的指令。
//! 此可选覆盖的片段安装在父级记录之外。

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// Guardian 对话历史片段，持有可选的自定义提示
pub(crate) struct GuardianConversationHistory<'a> {
    // 可选的覆盖提示文本
    pub prompt: Option<&'a str>,
}

// 为 Guardian 对话历史实现带上下文用户片段 trait
impl ContextualUserFragment for GuardianConversationHistory<'_> {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("guardian.conversation_history".to_owned())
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

    // 返回自定义提示，未提供时回退为内置历史检索提示
    fn body(&self) -> ContentItem {
        input_text(
            self.prompt
                .unwrap_or(codex_guardian_reviewer::GUARDIAN_CONVERSATION_HISTORY_PROMPT)
                .to_owned(),
        )
    }
}