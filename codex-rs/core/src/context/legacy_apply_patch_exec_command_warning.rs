// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 此警告不再产生，但片段定义仍用于过滤旧会话中的消息
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LegacyApplyPatchExecCommandWarning;

// 为旧版 apply_patch exec 命令警告实现带上下文用户片段 trait
impl ContextualUserFragment for LegacyApplyPatchExecCommandWarning {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("apply_patch.legacy_exec_command_warning".to_string())
    }

    // 返回角色为 user
    fn role(&self) -> &'static str {
        "user"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 类型标记为空
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 通过文本前后缀判断是否为旧版警告消息
    fn matches_text(text: &str) -> bool {
        let trimmed = text.trim();
        trimmed.starts_with("Warning: apply_patch was requested via ")
            && trimmed.ends_with("Use the apply_patch tool instead of exec_command.")
    }

    // 返回空正文内容
    fn body(&self) -> ContentItem {
        input_text(String::new())
    }
}