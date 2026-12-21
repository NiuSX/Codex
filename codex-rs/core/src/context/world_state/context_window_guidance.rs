// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入上下文窗口指引类型
use crate::context::ContextWindowGuidance;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;

// 替换提示：新的上下文窗口指引将替换所有先前提供的指引
const REPLACEMENT_NOTICE: &str =
    "This context-window guidance replaces all previously provided context-window guidance.";
// 移除提示：先前的上下文窗口指引不再适用
const REMOVAL_NOTICE: &str = "The previously provided context-window guidance no longer applies.";

/// 管理当前上下文窗口的模型可见指引。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContextWindowGuidanceState {
    // 空字符串表示无指引
    message: String,
}

// 上下文窗口指引状态实现块
impl ContextWindowGuidanceState {
    // 从可选消息构造状态，空白消息视为无指引
    pub(crate) fn new(message: Option<&str>) -> Self {
        Self {
            message: message
                .filter(|message| !message.trim().is_empty())
                .unwrap_or_default()
                .to_string(),
        }
    }
}

// 为上下文窗口指引状态实现世界状态节 trait
impl WorldStateSection for ContextWindowGuidanceState {
    // 节标识常量
    const ID: &'static str = "context_window_guidance";
    // 快照类型为消息字符串
    type Snapshot = String;

    // 判断片段是否为旧版上下文窗口指引格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer" && ContextWindowGuidance::matches_text(text)
    }

    // 支持保留片段匹配器
    fn has_retained_fragment_matcher() -> bool {
        true
    }

    // 判断保留片段是否匹配
    fn matches_retained_fragment(role: &str, text: &str) -> bool {
        Self::matches_legacy_fragment(role, text)
    }

    // 渲染与上一快照的差异，按需附加替换或移除提示
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 与上一快照相同时无需更新
        if matches!(previous, PreviousSectionState::Known(previous) if previous == &self.message) {
            return (None, Vec::new());
        }
        // 判断上一快照是否可能已含指引
        let previous_may_contain_guidance = match previous {
            PreviousSectionState::Known(previous) => !previous.is_empty(),
            PreviousSectionState::Unknown => true,
            PreviousSectionState::Absent => false,
        };
        // 根据当前消息与上一状态决定发送的文本
        let message = if self.message.is_empty() {
            // 无新指引且之前也无指引时无需更新
            if !previous_may_contain_guidance {
                return (Some(self.message.clone()), Vec::new());
            }
            // 之前有指引时发送移除提示
            REMOVAL_NOTICE.to_string()
        } else if previous_may_contain_guidance {
            // 之前有指引时附加替换提示
            format!("{REPLACEMENT_NOTICE}\n\n{}", self.message)
        } else {
            // 首次提供时原样发送
            self.message.clone()
        };
        (
            Some(self.message.clone()),
            vec![WorldStateUpdate::fragment(ContextWindowGuidance::new(
                &message,
            ))],
        )
    }
}

// 测试模块：上下文窗口指引测试
#[cfg(test)]
#[path = "context_window_guidance_tests.rs"]
mod tests;