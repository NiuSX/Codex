// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态哈希类型
use super::WorldStateHash;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入多代理使用提示状态类型
use super::multi_agent_usage_hint::MultiAgentUsageHintState;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入多代理模式指令类型
use crate::context::multi_agent_mode_instructions::MultiAgentModeInstructions;
// 引入多代理模式类型
use codex_protocol::config_types::MultiAgentMode;
// 引入内容条目元数据类型
use codex_protocol::models::ContentItemMetadata;
// 引入内容条目命名空间类型
use codex_protocol::models::ContentItemNamespace;
// 引入截断策略类型
use codex_utils_output_truncation::TruncationPolicy;
// 引入文本截断函数
use codex_utils_output_truncation::truncate_text;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;

// 多代理模式指令的最大令牌数
const MULTI_AGENT_MODE_MAX_TOKENS: usize = 400;

/// 当前对模型可见的生效多代理模式。
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct MultiAgentModeState {
    // 可选的多代理模式
    mode: Option<MultiAgentMode>,
    // 可选的使用提示指纹哈希
    #[serde(default, skip_serializing_if = "Option::is_none")]
    usage_hint_hash: Option<WorldStateHash>,
    // 可选的内容命名空间（不序列化）
    #[serde(skip)]
    namespace: Option<ContentItemNamespace>,
}

// 多代理模式状态实现块
impl MultiAgentModeState {
    // 从可选模式构造状态，自定义提示按令牌上限截断
    pub(crate) fn new(mode: Option<MultiAgentMode>) -> Self {
        Self {
            mode: mode.map(|mode| match mode {
                MultiAgentMode::Custom(hint_text) => MultiAgentMode::Custom(truncate_text(
                    &hint_text,
                    TruncationPolicy::Tokens(MULTI_AGENT_MODE_MAX_TOKENS),
                )),
                mode @ (MultiAgentMode::ExplicitRequestOnly | MultiAgentMode::Proactive) => mode,
            }),
            usage_hint_hash: None,
            namespace: None,
        }
    }

    // 设置内容命名空间
    pub(crate) fn with_namespace(mut self, namespace: ContentItemNamespace) -> Self {
        self.namespace = Some(namespace);
        self
    }

    // 附加使用提示的指纹哈希
    pub(crate) fn with_usage_hint(mut self, usage_hint: &MultiAgentUsageHintState) -> Self {
        self.usage_hint_hash = Some(usage_hint.fingerprint.clone());
        self
    }
}

// 为多代理模式状态实现世界状态节 trait
impl WorldStateSection for MultiAgentModeState {
    // 节标识常量
    const ID: &'static str = "multi_agent_mode";
    // 快照类型为自身
    type Snapshot = Self;

    // 判断片段是否为旧版多代理模式指令格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer" && MultiAgentModeInstructions::matches_text(text)
    }

    // 支持保留片段匹配器
    fn has_retained_fragment_matcher() -> bool {
        true
    }

    // 判断保留片段是否匹配
    fn matches_retained_fragment(role: &str, text: &str) -> bool {
        Self::matches_legacy_fragment(role, text)
    }

    // 渲染与上一快照的差异，按模式变化决定更新
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 根据当前模式与上一状态确定需渲染的模式
        let mode = match (&self.mode, previous) {
            // 模式与提示哈希均未变时无需更新
            (Some(mode), PreviousSectionState::Known(previous))
                if previous.mode.as_ref() == Some(mode)
                    && previous.usage_hint_hash == self.usage_hint_hash =>
            {
                return (None, Vec::new());
            }
            // 当前有模式时渲染当前模式
            (Some(mode), _) => mode.clone(),
            // 当前无模式但上一模式曾启用了主动委托时，回退为仅显式请求
            (None, PreviousSectionState::Known(previous))
                if previous.mode.as_ref().is_some_and(|mode| match mode {
                    MultiAgentMode::Proactive => true,
                    MultiAgentMode::Custom(hint) => !hint.is_empty(),
                    MultiAgentMode::ExplicitRequestOnly => false,
                }) =>
            {
                // 自定义提示也可能启用了主动委托
                MultiAgentMode::ExplicitRequestOnly
            }
            // 上一状态未知时保守回退为仅显式请求
            (None, PreviousSectionState::Unknown) => MultiAgentMode::ExplicitRequestOnly,
            // 无模式且上一状态无或为已知 ExplicitRequestOnly 时无需更新
            (None, PreviousSectionState::Absent | PreviousSectionState::Known(_)) => {
                return (Some(self.clone()), Vec::new());
            }
        };

        // 由模式构造指令片段并附加工具元数据
        let fragment = MultiAgentModeInstructions::from_mode(mode).map(|instructions| {
            Box::new(instructions.with_metadata(ContentItemMetadata::tool(self.namespace.clone())))
                as super::WorldStateFragment
        });
        (
            Some(self.clone()),
            WorldStateUpdate::optional_boxed_fragment(fragment),
        )
    }
}

// 测试模块：多代理模式测试
#[cfg(test)]
#[path = "multi_agent_mode_tests.rs"]
mod tests;