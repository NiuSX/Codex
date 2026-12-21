//! 类型化的、有界的 v2 记忆上下文。

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入截断策略类型
use codex_utils_output_truncation::TruncationPolicy;
// 引入文本截断函数
use codex_utils_output_truncation::truncate_text;

/// 记忆拥有的模型上下文，即便文本字节密集也限制在 1 万令牌以下。
pub enum MemoryContextFragment {
    // 读取路径指令
    ReadInstructions(String),
    // 提取证据
    ExtractionEvidence(String),
}

// 记忆上下文片段实现块
impl MemoryContextFragment {
    /// 记忆读取路径指令的内容分类常量。
    pub const READ_INSTRUCTIONS_KIND: &str = "memories.instructions";
}

// 为记忆上下文片段实现带上下文用户片段 trait
impl ContextualUserFragment for MemoryContextFragment {
    // 按片段变体返回角色：读取指令为 developer，提取证据为 user
    fn role(&self) -> &'static str {
        match self {
            Self::ReadInstructions(_) => "developer",
            Self::ExtractionEvidence(_) => "user",
        }
    }
    // 按片段变体返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind(
            match self {
                Self::ReadInstructions(_) => Self::READ_INSTRUCTIONS_KIND,
                Self::ExtractionEvidence(_) => "memories.extraction_evidence",
            }
            .to_string(),
        )
    }
    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }
    // 类型标记为空
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }
    // 返回按 8,900 字节上限截断后的文本正文
    fn body(&self) -> ContentItem {
        let (Self::ReadInstructions(text) | Self::ExtractionEvidence(text)) = self;
        input_text(truncate_text(text, TruncationPolicy::Bytes(8_900)))
    }
}