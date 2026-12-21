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
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入已解析协作模式消息类型
use codex_prompts::ResolvedCollaborationModeMessages;
// 引入已解析模型消息类型
use codex_prompts::ResolvedModelMessages;
// 引入去除更新计划指令的函数
use codex_prompts::without_update_plan_instructions;
// 引入模式种类类型
use codex_protocol::config_types::ModeKind;
// 引入设置类型
use codex_protocol::config_types::Settings;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入协作模式关闭标签常量
use codex_protocol::protocol::COLLABORATION_MODE_CLOSE_TAG;
// 引入协作模式开启标签常量
use codex_protocol::protocol::COLLABORATION_MODE_OPEN_TAG;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;

/// 当前对模型可见的协作模式指令。
#[derive(Clone, Debug)]
pub(crate) struct CollaborationModeState {
    // 协作模式快照
    snapshot: CollaborationModeSnapshot,
    // 可选的指令文本
    instructions: Option<String>,
}

// 协作模式状态实现块
impl CollaborationModeState {
    // 从协作模式、设置、已解析消息等构造状态
    pub(crate) fn from_collaboration_mode(
        mode: Option<ModeKind>,
        settings: &Settings,
        messages: ResolvedCollaborationModeMessages<'_>,
        update_plan_enabled: bool,
        custom_model_catalog: bool,
    ) -> Self {
        // 取内置协作模式消息
        let bundled = ResolvedModelMessages::bundled().collaboration_modes();
        // 在 Plan 之前，仅当自定义文本会胜过目录时才保留它
        let supplied = settings.developer_instructions.as_deref().filter(|text| {
            !text.is_empty()
                && (mode.is_some()
                    || (messages.default.catalog_override().is_none()
                        && *text != bundled.default.text()))
        });
        // 按模式选取目录指令覆盖
        let catalog_instructions = match mode {
            None if supplied.is_none() => messages.initial.filter(|text| !text.is_empty()),
            None => None,
            Some(ModeKind::Default) => messages.default.catalog_override(),
            Some(ModeKind::Plan) => messages.plan.catalog_override(),
        };
        // 目录指令优先，其次为自定义提供的文本
        let instructions = catalog_instructions.or(supplied).map(str::to_string);
        // 未启用更新计划时，从内置指令中剥离相关引导
        let instructions = instructions.map(|instructions| {
            if update_plan_enabled {
                return instructions;
            }
            // 判断指令是否为内置文本
            let builtin = match catalog_instructions {
                Some(_) => !custom_model_catalog,
                None => {
                    // 无目录覆盖时，模式设置可能包含内置预设或自定义文本；
                    // 仅将整串与内置预设比较，以便识别可剥离更新计划引导的内置文本，
                    // 自定义指令保持不变
                    instructions == bundled.default.text() || instructions == bundled.plan.text()
                }
            };
            if builtin {
                without_update_plan_instructions(&instructions)
            } else {
                instructions
            }
        });
        // 保留空状态快照，使移除指令时仅清除一次保留历史
        let fragment = CollaborationModeInstructions {
            instructions: instructions.clone().unwrap_or_default(),
        };
        // 构造当前快照并记录指令指纹
        let snapshot = CollaborationModeSnapshot::Current {
            mode: mode.unwrap_or(ModeKind::Default),
            model: settings.model.clone(),
            instructions: Some(WorldStateHash::from_fragment(&fragment)),
        };
        Self {
            snapshot,
            instructions,
        }
    }
}

// 协作模式快照枚举，支持新旧两种序列化形式
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum CollaborationModeSnapshot {
    // 当前格式：模式、模型与可选的指令哈希
    Current {
        // 模式种类
        mode: ModeKind,
        // 模型名
        model: String,
        // 旧版对象快照没有指令哈希
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<WorldStateHash>,
    },
    // 旧版格式：仅模式种类
    Legacy(ModeKind),
}

// 为协作模式状态实现世界状态节 trait
impl WorldStateSection for CollaborationModeState {
    // 节标识常量
    const ID: &'static str = "collaboration_mode";
    // 快照类型
    type Snapshot = CollaborationModeSnapshot;

    // 判断片段是否为旧版协作模式指令格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer" && CollaborationModeInstructions::matches_text(text)
    }

    // 支持保留片段匹配器
    fn has_retained_fragment_matcher() -> bool {
        true
    }

    // 判断保留片段是否匹配
    fn matches_retained_fragment(role: &str, text: &str) -> bool {
        Self::matches_legacy_fragment(role, text)
    }

    // 渲染与上一快照的差异，生成更新列表与新快照
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 克隆当前快照
        let current = self.snapshot.clone();
        // 判断快照是否未变化
        let unchanged = match previous {
            PreviousSectionState::Absent => self.instructions.is_none(),
            PreviousSectionState::Unknown => false,
            PreviousSectionState::Known(previous) => {
                previous == &self.snapshot
                    || (self.instructions.as_deref().is_none_or(str::is_empty)
                        && matches!(
                            (previous, &self.snapshot),
                            (
                                CollaborationModeSnapshot::Current {
                                    instructions: Some(previous_hash),
                                    ..
                                },
                                CollaborationModeSnapshot::Current {
                                    instructions: Some(current_hash),
                                    ..
                                },
                            ) if previous_hash == current_hash
                        ))
            }
        };
        // 未变化时仅返回快照不产生更新
        if unchanged {
            return (Some(current), Vec::new());
        }

        // 生成指令片段更新
        (
            Some(current),
            vec![WorldStateUpdate::fragment(CollaborationModeInstructions {
                instructions: self.instructions.clone().unwrap_or_default(),
            })],
        )
    }
}

// 协作模式指令片段
#[derive(Debug, Clone, PartialEq)]
struct CollaborationModeInstructions {
    // 指令文本
    instructions: String,
}

// 为协作模式指令实现带上下文用户片段 trait
impl ContextualUserFragment for CollaborationModeInstructions {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("collaboration_mode.instructions".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回协作模式指令的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        (COLLABORATION_MODE_OPEN_TAG, COLLABORATION_MODE_CLOSE_TAG)
    }

    // 返回正文内容条目
    fn body(&self) -> ContentItem {
        input_text(self.instructions.clone())
    }
}

// 测试模块：协作模式测试
#[cfg(test)]
#[path = "collaboration_mode_tests.rs"]
mod tests;