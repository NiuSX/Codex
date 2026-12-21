// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入已加载的 AGENTS.md 类型
use crate::agents_md::LoadedAgentsMd;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入用户指令类型
use crate::context::UserInstructions;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;

// 替换提示：新的 AGENTS.md 指令将替换所有先前提供的指令
const REPLACEMENT_NOTICE: &str =
    "These AGENTS.md instructions replace all previously provided AGENTS.md instructions.";
// 移除提示：先前的 AGENTS.md 指令不再适用
const REMOVAL_NOTICE: &str = "The previously provided AGENTS.md instructions no longer apply.";

/// 当前对模型可见的 AGENTS.md 指令。
#[derive(Clone, Debug, Default)]
pub(crate) struct AgentsMdState {
    // 可选的用户指令
    instructions: Option<UserInstructions>,
}

/// 持久化的模型可见 AGENTS.md 状态，不含文件系统来源信息。
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct AgentsMdSnapshot {
    // 可选目录
    directory: Option<String>,
    // 可选文本
    text: Option<String>,
}

// AGENTS.md 状态实现块
impl AgentsMdState {
    // 从已加载的 AGENTS.md 构造状态
    pub(crate) fn new(loaded: Option<&LoadedAgentsMd>) -> Self {
        Self {
            instructions: loaded.map(LoadedAgentsMd::contextual_user_fragment),
        }
    }
}

// 为 AGENTS.md 状态实现世界状态节 trait
impl WorldStateSection for AgentsMdState {
    // 节标识常量
    const ID: &'static str = "agents_md";
    // 快照类型
    type Snapshot = AgentsMdSnapshot;

    // 判断片段是否为旧版用户指令格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "user" && UserInstructions::matches_text(text)
    }

    // 渲染与上一快照的差异，生成更新列表与新快照
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 由当前指令构造快照，无指令时用默认值
        let current = match &self.instructions {
            Some(instructions) => AgentsMdSnapshot {
                directory: instructions.directory.clone(),
                text: Some(instructions.text.clone()),
            },
            None => AgentsMdSnapshot::default(),
        };
        // 快照未变化时无需更新
        if matches!(previous, PreviousSectionState::Known(previous) if previous == &current) {
            return (None, Vec::new());
        }

        // 判断上一快照是否可能已含指令（未知时保守视为含）
        let previous_may_contain_instructions = match previous {
            PreviousSectionState::Known(previous) => previous.text.is_some(),
            PreviousSectionState::Unknown => true,
            PreviousSectionState::Absent => false,
        };
        // 根据当前指令与上一状态决定渲染的指令内容
        let instructions = match (&self.instructions, previous_may_contain_instructions) {
            // 有新指令且之前已有指令时附加替换提示
            (Some(instructions), true) => UserInstructions {
                directory: instructions.directory.clone(),
                text: format!("{REPLACEMENT_NOTICE}\n\n{}", instructions.text),
            },
            // 有新指令且之前无指令时原样输出
            (Some(instructions), false) => instructions.clone(),
            // 无新指令且之前有指令时输出移除提示
            (None, true) => UserInstructions {
                directory: None,
                text: REMOVAL_NOTICE.to_string(),
            },
            // 无新指令且之前无指令时仅返回快照
            (None, false) => return (Some(current), Vec::new()),
        };
        (
            Some(current),
            vec![WorldStateUpdate::fragment(instructions)],
        )
    }
}

// 测试模块：AGENTS.md 测试
#[cfg(test)]
#[path = "agents_md_tests.rs"]
mod tests;