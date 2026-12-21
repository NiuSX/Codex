//! 用于有界的、宿主提供的同步审查证据的类型化上下文片段。
//! 运行时证据的存储与选择属于审查者扩展。

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 重导出 Guardian 审查证据类型
pub use codex_guardian_reviewer::GuardianReviewEvidence;
// 重导出 Guardian 审查证据记录类型
pub use codex_guardian_reviewer::GuardianReviewEvidenceRecord;
// 重导出 Guardian 用户输入快照类型
pub use codex_guardian_reviewer::GuardianUserInputSnapshot;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

/// 仅供异步分类器输入使用的、有界的宿主提供同步审查记录。
#[derive(Clone, Debug)]
pub struct GuardianReviewEvidenceFragment {
    // 证据正文
    body: String,
}

// Guardian 审查证据片段实现块
impl GuardianReviewEvidenceFragment {
    /// 从分类器有界的审查证据创建受信任片段。
    pub fn new(body: String) -> Self {
        Self { body }
    }
}

// 为 Guardian 审查证据片段实现带上下文用户片段 trait
impl ContextualUserFragment for GuardianReviewEvidenceFragment {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("guardian.review_evidence".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回同步审查证据的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        ("<guardian_sync_review>", "</guardian_sync_review>")
    }

    // 返回证据正文作为正文
    fn body(&self) -> ContentItem {
        input_text(self.body.clone())
    }
}