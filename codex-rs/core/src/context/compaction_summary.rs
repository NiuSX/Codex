// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 压缩摘要片段，持有摘要文本
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompactionSummary {
    // 摘要文本
    summary: String,
}

// 压缩摘要实现块
impl CompactionSummary {
    // 内容条目种类常量，复用上下文片段的压缩摘要种类
    pub(crate) const KIND: &str = codex_context_fragments::COMPACTION_SUMMARY_KIND;

    // 从可转换为字符串的摘要构造实例
    pub(crate) fn new(summary: impl Into<String>) -> Self {
        Self {
            summary: summary.into(),
        }
    }
}

// 为压缩摘要实现带上下文用户片段 trait
impl ContextualUserFragment for CompactionSummary {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind(Self::KIND.to_string())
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

    // 返回摘要文本作为正文
    fn body(&self) -> ContentItem {
        input_text(self.summary.clone())
    }
}