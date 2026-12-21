//! 根据当前发起的轮次选择 REPL 审查证据的采集模式。
//! 审查扩展负责管理有界存储和不可变快照。

use codex_features::Feature;
// 引入 Node REPL 审查证据模式类型。
pub(crate) use codex_guardian_context::NodeReplReviewEvidenceMode;
// 导出 Node REPL 审查证据类型。
pub use codex_guardian_reviewer::NodeReplReviewEvidence;

use crate::session::turn_context::TurnContext;

// 根据当前轮次的模型信息和功能开关确定审查证据采集模式。
pub(crate) fn node_repl_review_evidence_mode(turn: &TurnContext) -> NodeReplReviewEvidenceMode {
    // 获取当前轮次的功能配置。
    let features = &turn.config.features;
    if turn.model_info().computer_use_review_required()
        || features.enabled(Feature::GuardianEnhancedNodeReplTranscripts)
            && features.enabled(Feature::GuardianNodeReplTranscriptImages)
    {
        // 需要计算机使用审查，或同时启用增强记录和图像记录时，使用多模态模式。
        NodeReplReviewEvidenceMode::Multimodal
    } else if features.enabled(Feature::GuardianEnhancedNodeReplTranscripts) {
        // 仅启用增强记录时，使用纯文本模式。
        NodeReplReviewEvidenceMode::TextOnly
    } else {
        // 未启用相关功能时，关闭证据采集。
        NodeReplReviewEvidenceMode::Disabled
    }
}