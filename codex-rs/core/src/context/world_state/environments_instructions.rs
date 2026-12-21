// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入环境指引片段类型
use crate::context::EnvironmentsInstructions;

/// 通用执行环境指引是否对模型可见。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EnvironmentsInstructionsState {
    // 是否启用环境指引
    enabled: bool,
}

// 环境指引状态实现块
impl EnvironmentsInstructionsState {
    // 以启用标志构造状态
    pub(crate) fn new(enabled: bool) -> Self {
        Self { enabled }
    }
}

// 为环境指引状态实现世界状态节 trait
impl WorldStateSection for EnvironmentsInstructionsState {
    // 节标识常量
    const ID: &'static str = "environments_instructions";
    // 快照类型为布尔值
    type Snapshot = bool;

    // 判断片段是否为旧版环境指引格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer" && EnvironmentsInstructions::matches_text(text)
    }

    // 支持保留片段匹配器
    fn has_retained_fragment_matcher() -> bool {
        true
    }

    // 判断保留片段是否匹配
    fn matches_retained_fragment(role: &str, text: &str) -> bool {
        Self::matches_legacy_fragment(role, text)
    }

    // 渲染与上一快照的差异，仅在首次启用时输出指引
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 当前快照为启用标志
        let current = self.enabled;
        // 未启用、已启用过或上一状态未知时均不输出
        if !self.enabled
            || matches!(previous, PreviousSectionState::Known(previous) if *previous)
            || matches!(previous, PreviousSectionState::Unknown)
        {
            return (Some(current), Vec::new());
        }

        (
            Some(current),
            vec![WorldStateUpdate::fragment(EnvironmentsInstructions)],
        )
    }
}

// 测试模块：环境指引测试
#[cfg(test)]
#[path = "environments_instructions_tests.rs"]
mod tests;