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
// 引入带来源的配置值类型
use codex_config::Sourced;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入内容条目元数据类型
use codex_protocol::models::ContentItemMetadata;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入由令牌估算字节数的函数
use codex_utils_string::approx_bytes_for_tokens;
// 引入由字节数估算令牌数的函数
use codex_utils_string::approx_tokens_from_byte_count;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;
// 引入标准 IO 模块
use std::io;

// 托管开发者指令的最大令牌数
const MAX_MANAGED_DEVELOPER_INSTRUCTIONS_TOKENS: usize = 10_000;
// 替换提示：新的托管开发者指令将替换所有先前提供的指令
const REPLACEMENT_NOTICE: &str = "These managed developer instructions replace all previously provided managed developer instructions.";
// 移除提示：先前的托管开发者指令不再适用
const REMOVAL_NOTICE: &str =
    "The previously provided managed developer instructions no longer apply.";

/// 由需求拥有的开发者消息，与客户端指令分开保存。
#[derive(Clone, Debug)]
pub(crate) struct ManagedDeveloperInstructions {
    // 指令文本
    instructions: String,
}

// 为托管开发者指令实现带上下文用户片段 trait
impl ContextualUserFragment for ManagedDeveloperInstructions {
    // 返回标记为来自附加需求的元数据
    fn content_metadata(&self) -> ContentItemMetadata {
        ContentItemMetadata::developer_instructions(/*from_additional_requirements*/ true)
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("managed_config.developer_instructions".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回托管开发者指令的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        (
            "<managed_developer_instructions>",
            "</managed_developer_instructions>",
        )
    }

    // 返回带换行包裹的正文内容
    fn body(&self) -> ContentItem {
        input_text(format!("\n{}\n", self.instructions))
    }
}

/// 拒绝超大的策略，而非静默丢弃其部分指令。
pub(crate) fn validate_managed_developer_instructions(
    requirement: Option<&Sourced<String>>,
) -> io::Result<()> {
    // 无需求时直接通过
    let Some(requirement) = requirement else {
        return Ok(());
    };
    // 预留已有会话接收新策略时所用提示的额外开销
    let overhead = ManagedDeveloperInstructions {
        instructions: format!("{REPLACEMENT_NOTICE}\n\n"),
    }
    .render()
    .into_text()
    .unwrap_or_default()
    .len();
    // 计算含开销的渲染字节数
    let rendered_bytes = requirement.value.len().saturating_add(overhead);
    // 超出模型上下文令牌上限时报错
    if rendered_bytes > approx_bytes_for_tokens(MAX_MANAGED_DEVELOPER_INSTRUCTIONS_TOKENS) {
        let estimated_tokens = approx_tokens_from_byte_count(rendered_bytes);
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "`additional_developer_instructions` from {} exceeds the model-context limit of {MAX_MANAGED_DEVELOPER_INSTRUCTIONS_TOKENS} estimated tokens ({estimated_tokens} including context markers)",
                requirement.source,
            ),
        ));
    }
    Ok(())
}

/// 保留的模型历史中当前可见的托管策略。
#[derive(Clone, Debug)]
pub(crate) struct ManagedDeveloperInstructionsState {
    // 可选的托管开发者指令
    instructions: Option<ManagedDeveloperInstructions>,
}

// 托管开发者指令快照
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ManagedDeveloperInstructionsSnapshot {
    // 可选的指令指纹哈希
    instructions: Option<WorldStateHash>,
}

// 托管开发者指令状态实现块
impl ManagedDeveloperInstructionsState {
    // 从可选需求构造状态，空字符串视为无指令
    pub(crate) fn new(requirement: Option<&Sourced<String>>) -> Self {
        Self {
            instructions: requirement
                .filter(|requirement| !requirement.value.is_empty())
                .map(|requirement| ManagedDeveloperInstructions {
                    instructions: requirement.value.clone(),
                }),
        }
    }
}

// 为托管开发者指令状态实现世界状态节 trait
impl WorldStateSection for ManagedDeveloperInstructionsState {
    // 节标识常量
    const ID: &'static str = "managed_developer_instructions";
    // 快照类型
    type Snapshot = ManagedDeveloperInstructionsSnapshot;

    // 判断片段是否为旧版托管开发者指令格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer" && ManagedDeveloperInstructions::matches_text(text)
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
        // 计算当前指令指纹构造快照
        let current = ManagedDeveloperInstructionsSnapshot {
            instructions: self
                .instructions
                .as_ref()
                .map(WorldStateHash::from_fragment),
        };
        // 快照未变化时无需更新
        if matches!(previous, PreviousSectionState::Known(previous) if previous == &current) {
            return (None, Vec::new());
        }
        // 判断上一快照是否已含指令（未知时保守视为含）
        let previous_had_instructions = match previous {
            PreviousSectionState::Absent => false,
            PreviousSectionState::Unknown => true,
            PreviousSectionState::Known(previous) => previous.instructions.is_some(),
        };
        // 根据当前指令与上一状态决定发送的片段
        let fragment = match (&self.instructions, previous_had_instructions) {
            // 首次提供时原样输出
            (Some(instructions), false) => instructions.clone(),
            // 之前有指令时附加替换提示
            (Some(instructions), true) => ManagedDeveloperInstructions {
                instructions: format!("{REPLACEMENT_NOTICE}\n\n{}", instructions.instructions),
            },
            // 无新指令且之前有指令时输出移除提示
            (None, true) => ManagedDeveloperInstructions {
                instructions: REMOVAL_NOTICE.to_string(),
            },
            // 无新指令且之前也无指令时无需更新
            (None, false) => return (Some(current), Vec::new()),
        };
        (
            Some(current),
            vec![WorldStateUpdate::fragment(fragment).standalone()],
        )
    }
}

// 测试模块：托管开发者指令测试
#[cfg(test)]
#[path = "managed_developer_instructions_tests.rs"]
mod tests;