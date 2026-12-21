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
// 引入实时结束指令类型
use crate::context::RealtimeEndInstructions;
// 引入实时开始指令类型
use crate::context::RealtimeStartInstructions;
// 引入带指令的实时开始片段类型
use crate::context::RealtimeStartWithInstructions;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;

/// 当前对模型可见的实时对话状态。
#[derive(Clone, Debug)]
pub(crate) struct RealtimeState {
    // 实时快照
    snapshot: RealtimeSnapshot,
    // 可选的开始指令
    start_instructions: Option<String>,
    // 可选的结束指令
    end_instructions: Option<String>,
}

// 实时快照
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct RealtimeSnapshot {
    // 是否处于活动状态
    active: bool,
}

// 实时状态实现块
impl RealtimeState {
    // 从活动标志与开始、结束指令构造状态
    pub(crate) fn new(
        active: bool,
        start_instructions: Option<&str>,
        end_instructions: Option<&str>,
    ) -> Self {
        Self {
            snapshot: RealtimeSnapshot { active },
            start_instructions: start_instructions.map(str::to_string),
            end_instructions: end_instructions.map(str::to_string),
        }
    }

    // 渲染开始片段，有自定义指令时使用带指令版本
    fn render_start(&self) -> super::WorldStateFragment {
        match self.start_instructions.as_deref() {
            Some(instructions) => Box::new(RealtimeStartWithInstructions::new(instructions)),
            None => Box::new(RealtimeStartInstructions),
        }
    }

    // 根据上一活动状态与当前状态渲染转换片段
    fn render_transition(&self, previous_active: bool) -> Option<super::WorldStateFragment> {
        match (previous_active, self.snapshot.active) {
            // 由非活动转为活动时输出开始片段
            (false, true) => Some(self.render_start()),
            // 由活动转为非活动时输出结束片段
            (true, false) => Some(match self.end_instructions.as_deref() {
                Some(instructions) => {
                    Box::new(RealtimeEndInstructions::with_instructions(instructions))
                }
                None => Box::new(RealtimeEndInstructions::new()),
            }),
            // 状态未变时不输出
            (false, false) | (true, true) => None,
        }
    }
}

// 为实时状态实现世界状态节 trait
impl WorldStateSection for RealtimeState {
    // 节标识常量
    const ID: &'static str = "realtime";
    // 快照类型
    type Snapshot = RealtimeSnapshot;

    // 判断片段是否为旧版实时开始指令格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer" && RealtimeStartInstructions::matches_text(text)
    }

    // 支持保留片段匹配器
    fn has_retained_fragment_matcher() -> bool {
        true
    }

    // 判断保留片段是否匹配
    fn matches_retained_fragment(role: &str, text: &str) -> bool {
        Self::matches_legacy_fragment(role, text)
    }

    // 渲染与上一快照的差异，按活动状态变化输出片段
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 根据上一状态确定是否输出片段
        let fragment = match previous {
            // 快照未变化时无需更新
            PreviousSectionState::Known(previous) if previous == &self.snapshot => {
                return (None, Vec::new());
            }
            // 已知上一状态时渲染状态转换片段
            PreviousSectionState::Known(previous) => self.render_transition(previous.active),
            // 无上一状态且当前活动时输出开始片段
            PreviousSectionState::Absent | PreviousSectionState::Unknown
                if self.snapshot.active =>
            {
                Some(self.render_start())
            }
            // 无上一状态且当前非活动时不输出
            PreviousSectionState::Absent | PreviousSectionState::Unknown => None,
        };
        (
            Some(self.snapshot.clone()),
            WorldStateUpdate::optional_boxed_fragment(fragment),
        )
    }
}

// 测试模块：实时测试
#[cfg(test)]
#[path = "realtime_tests.rs"]
mod tests;