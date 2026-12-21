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
pub(crate) struct LegacyUnifiedExecProcessLimitWarning;

// 为旧版统一 exec 进程限制警告实现带上下文用户片段 trait
impl ContextualUserFragment for LegacyUnifiedExecProcessLimitWarning {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("unified_exec.legacy_process_limit_warning".to_string())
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

    // 通过固定前缀判断是否为旧版进程限制警告消息
    fn matches_text(text: &str) -> bool {
        text.trim().starts_with(
            "Warning: The maximum number of unified exec processes you can keep open is",
        )
    }

    // 返回空正文内容
    fn body(&self) -> ContentItem {
        input_text(String::new())
    }
}