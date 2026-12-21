//! 在两种窗口模式下拥有模型上下文。普通窗口保留模型切换行为；
//! 增量窗口记录基准并刷新指令，而不替换其前缀。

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
// 引入基础指令片段类型
use crate::context::BaseInstructionsFragment;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入模型指令片段类型
use crate::context::ModelInstructions;
// 引入模型切换指令片段类型
use crate::context::ModelSwitchInstructions;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;

/// 普通窗口与旧版 rollout 仅记录模型。
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum ModelInstructionsSnapshot {
    // 含指令哈希的完整快照
    WithInstructions {
        // 模型名
        model: String,
        // 指令指纹哈希
        instructions: WorldStateHash,
    },
    // 仅含模型名的旧版快照
    ModelOnly(String),
}

/// 与当前窗口相关的模型标识与指令。
#[derive(Clone, Debug)]
pub(crate) struct ModelInstructionsState {
    /// 当前跟踪格式由窗口模式选择，与已保存状态无关。
    snapshot: ModelInstructionsSnapshot,
    /// 保存的模型快照不可用时普通窗口的回退模型。
    previous_model: Option<String>,
    // 指令文本
    instructions: String,
    // 是否抑制模型变更通知
    suppress_model_change_announcements: bool,
}

// 模型指令状态实现块
impl ModelInstructionsState {
    // 为普通窗口构造状态，仅跟踪模型
    pub(crate) fn new(model: &str, previous_model: Option<&str>, instructions: String) -> Self {
        Self {
            snapshot: ModelInstructionsSnapshot::ModelOnly(model.to_string()),
            previous_model: previous_model.map(str::to_string),
            instructions,
            suppress_model_change_announcements: false,
        }
    }

    // 为增量工具模式构造状态，记录模型与指令哈希
    pub(crate) fn for_incremental_tools(
        model: &str,
        instructions: String,
        suppress_model_change_announcements: bool,
    ) -> Self {
        // 将指令包装为基础指令片段以计算哈希
        let instructions = BaseInstructionsFragment(instructions);
        let instructions_hash = WorldStateHash::from_fragment(&instructions);
        Self {
            snapshot: ModelInstructionsSnapshot::WithInstructions {
                model: model.to_string(),
                instructions: instructions_hash,
            },
            previous_model: None,
            instructions: instructions.0,
            suppress_model_change_announcements,
        }
    }
}

// 为模型指令状态实现世界状态节 trait
impl WorldStateSection for ModelInstructionsState {
    // 节标识常量
    const ID: &'static str = "model";
    // 快照类型
    type Snapshot = ModelInstructionsSnapshot;

    // 判断片段是否为旧版模型切换指令格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer" && ModelSwitchInstructions::matches_text(text)
    }

    // 仅普通窗口的仅模型快照需要保留片段匹配器
    fn has_current_retained_fragment_matcher(&self) -> bool {
        matches!(self.snapshot, ModelInstructionsSnapshot::ModelOnly(_))
    }

    // 判断保留片段是否匹配
    fn matches_retained_fragment(role: &str, text: &str) -> bool {
        Self::matches_legacy_fragment(role, text)
    }

    // 渲染与上一快照的差异，按窗口模式决定更新方式
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 取出模型名与可选的指令哈希
        let (model, instructions_hash) = match &self.snapshot {
            ModelInstructionsSnapshot::ModelOnly(model) => (model, None),
            ModelInstructionsSnapshot::WithInstructions {
                model,
                instructions,
            } => (model, Some(instructions)),
        };
        // 增量模式且比较状态缺失时重新声明完整设置
        if instructions_hash.is_some() && !matches!(previous, PreviousSectionState::Known(_)) {
            // 指令为空时无需输出
            if self.instructions.is_empty() {
                return (Some(self.snapshot.clone()), Vec::new());
            }
            return (
                Some(self.snapshot.clone()),
                vec![WorldStateUpdate::prefix_item(ContextualUserFragment::into(
                    BaseInstructionsFragment(self.instructions.clone()),
                ))],
            );
        }
        // 解析上一模型与上一指令哈希
        let (previous_model, previous_instructions_hash) = match previous {
            PreviousSectionState::Known(ModelInstructionsSnapshot::ModelOnly(model)) => {
                (Some(model), None)
            }
            PreviousSectionState::Known(ModelInstructionsSnapshot::WithInstructions {
                model,
                instructions,
            }) if instructions_hash.is_some() => (Some(model), Some(instructions)),
            // 普通窗口对未识别的增量快照保留其回退模型
            PreviousSectionState::Known(ModelInstructionsSnapshot::WithInstructions { .. })
            | PreviousSectionState::Unknown
            | PreviousSectionState::Absent => (self.previous_model.as_ref(), None),
        };
        // 判断模型是否变更
        let model_changed = previous_model.is_some_and(|previous| previous != model);
        // 旧版仅模型快照仅在模型变更时刷新指令
        let instructions_changed = instructions_hash.is_some_and(|current| {
            previous_instructions_hash.map_or(model_changed, |previous| previous != current)
        });
        // 判断是否需要通知模型变更
        let announce_model = model_changed && !self.suppress_model_change_announcements;
        // 增量模式下无需通知也无需刷新时仅更新快照
        if instructions_hash.is_some() && !announce_model && !instructions_changed {
            return (model_changed.then(|| self.snapshot.clone()), Vec::new());
        }
        // 按是否增量模式构造对应片段
        let fragment: Option<super::WorldStateFragment> = if instructions_hash.is_some() {
            Some(Box::new(ModelInstructions {
                model: announce_model.then(|| model.clone()),
                instructions: instructions_changed.then(|| self.instructions.clone()),
            }))
        } else {
            (model_changed && !self.instructions.is_empty()).then(|| {
                Box::new(ModelSwitchInstructions::new(self.instructions.clone()))
                    as super::WorldStateFragment
            })
        };
        (
            Some(self.snapshot.clone()),
            WorldStateUpdate::optional_standalone_boxed_fragment(fragment),
        )
    }
}

// 测试模块：模型测试
#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;