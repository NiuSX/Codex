use super::ContextualUserFragment;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;

// 表示用户主动中断当前轮次时的提示信息。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TurnAborted {
    // 保存中断后需要提供给模型的指导文本。
    pub(crate) guidance: String,
}

impl TurnAborted {
    // 用户主动中断上一轮时使用的详细提示。
    pub(crate) const INTERRUPTED_GUIDANCE: &'static str = "The user interrupted the previous turn on purpose. Any running unified exec processes may still be running in the background. If any tools/commands were aborted, they may have partially executed.";
    // 不强调用户身份的中断提示。
    pub(crate) const INTERRUPTED_NEUTRAL_GUIDANCE: &'static str = "The previous turn was interrupted on purpose. Any running unified exec processes may still be running in the background. If any tools/commands were aborted, they may have partially executed.";

    // 根据传入的提示内容创建中断状态。
    pub(crate) fn new(guidance: impl Into<String>) -> Self {
        Self {
            guidance: guidance.into(),
        }
    }
}

impl ContextualUserFragment for TurnAborted {
    // 返回中断消息对应的内容类型标识。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("generic.turn_aborted".to_string())
    }

    // 指定该消息的角色为用户。
    fn role(&self) -> &'static str {
        "user"
    }

    // 返回中断消息使用的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义中断消息在内容中的包裹标记。
    fn type_markers() -> (&'static str, &'static str) {
        ("<turn_aborted>", "</turn_aborted>")
    }

    // 将提示文本转换为内容项，并在前后添加换行符。
    fn body(&self) -> ContentItem {
        input_text(format!("\n{}\n", self.guidance))
    }
}