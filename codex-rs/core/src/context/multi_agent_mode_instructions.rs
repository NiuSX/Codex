use super::ContextualUserFragment;
use codex_prompts::ResolvedModelMessages;
use codex_protocol::config_types::MultiAgentMode;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;
use codex_protocol::protocol::MULTI_AGENT_MODE_CLOSE_TAG;
use codex_protocol::protocol::MULTI_AGENT_MODE_OPEN_TAG;

// 多智能体模式指令结构体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MultiAgentModeInstructions {
    multi_agent_mode: MultiAgentMode,
}

impl MultiAgentModeInstructions {
    // 根据多智能体模式创建指令实例，空自定义提示时不创建。
    pub(super) fn from_mode(multi_agent_mode: MultiAgentMode) -> Option<Self> {
        if matches!(
            &multi_agent_mode,
            MultiAgentMode::Custom(hint_text) if hint_text.is_empty()
        ) {
            return None;
        }

        Some(Self { multi_agent_mode })
    }
}

impl ContextualUserFragment for MultiAgentModeInstructions {
    // 返回多智能体模式指令的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("multi_agent.mode_instructions".to_string())
    }

    // 指定指令内容的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回多智能体指令的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 获取多智能体模式对应的标记符。
    fn type_markers() -> (&'static str, &'static str) {
        (MULTI_AGENT_MODE_OPEN_TAG, MULTI_AGENT_MODE_CLOSE_TAG)
    }

    // 根据当前模式生成对应的指令文本。
    fn body(&self) -> ContentItem {
        // 有效多智能体模式包含配置覆盖和目录覆盖的 Custom 类型。
        // 其他模式则明确使用内置指令文本。
        let bundled = ResolvedModelMessages::bundled().multi_agent();
        input_text(
            match &self.multi_agent_mode {
                // 使用自定义提示文本。
                MultiAgentMode::Custom(hint_text) => hint_text.as_str(),
                // 使用仅响应明确请求的内置指令。
                MultiAgentMode::ExplicitRequestOnly => bundled.explicit.text(),
                // 使用主动协作模式的内置指令。
                MultiAgentMode::Proactive => bundled.proactive.text(),
            }
            .to_owned(),
        )
    }
}