//! 使持久模式的开发者指令保持最新，而不重复未变化的上下文。
//! 模式变更会退役先前指令；调用方提供已解析的指令模板。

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
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;

// 替换提示：新的持久模式指令将替换所有先前提供的指令
const REPLACEMENT_NOTICE: &str = "These persistent-mode instructions replace all previously provided persistent-mode instructions.";
// 移除提示：先前的持久模式指令不再适用
const REMOVAL_NOTICE: &str =
    "The previously provided persistent-mode instructions no longer apply.";

// 持久模式状态
#[derive(Clone, Debug)]
pub(crate) struct PersistentModeState {
    // 指令文本
    instructions: String,
}

// 为持久模式状态实现带上下文用户片段 trait
impl ContextualUserFragment for PersistentModeState {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("persistent_mode.instructions".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回持久模式的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        ("<persistent_mode>", "</persistent_mode>")
    }

    // 返回带换行包裹的正文内容
    fn body(&self) -> ContentItem {
        input_text(format!("\n{}\n", self.instructions))
    }
}

// 持久模式快照
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PersistentModeSnapshot {
    // 保持为对象：JSON null 会删除该节并丢失其禁用状态
    instructions: Option<WorldStateHash>,
}

// 持久模式状态实现块
impl PersistentModeState {
    // 根据启用标志、指令模板与异步发送可用性构造状态
    pub(crate) fn new(
        enabled: bool,
        instructions_template: &str,
        send_user_message_async_available: bool,
    ) -> Self {
        // 启用时替换模板中的审批请求渠道占位符，否则置空
        let instructions = if enabled {
            instructions_template.trim().replace(
                "{{ approval_request_channel }}",
                if send_user_message_async_available {
                    " via functions.send_user_message_async"
                } else {
                    ""
                },
            )
        } else {
            String::new()
        };
        Self { instructions }
    }
}

// 为持久模式状态实现世界状态节 trait
impl WorldStateSection for PersistentModeState {
    // 节标识常量
    const ID: &'static str = "persistent_mode";
    // 快照类型
    type Snapshot = PersistentModeSnapshot;

    // 判断片段是否为旧版持久模式指令格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer" && Self::matches_text(text)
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
        // 非空指令时计算指纹构造快照
        let current = PersistentModeSnapshot {
            instructions: (!self.instructions.is_empty())
                .then(|| WorldStateHash::from_fragment(self)),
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
        // 根据当前指令与上一状态决定发送的文本
        let instructions = match (self.instructions.as_str(), previous_had_instructions) {
            // 无新指令且之前也无指令时无需更新
            ("", false) => return (Some(current), Vec::new()),
            // 无新指令且之前有指令时发送移除提示
            ("", true) => REMOVAL_NOTICE.to_string(),
            // 之前有指令时附加替换提示
            (instructions, true) => format!("{REPLACEMENT_NOTICE}\n\n{instructions}"),
            // 首次提供时原样发送
            (instructions, false) => instructions.to_string(),
        };
        (
            Some(current),
            vec![WorldStateUpdate::fragment(Self { instructions })],
        )
    }
}

// 测试模块：持久模式测试
#[cfg(test)]
#[path = "persistent_mode_tests.rs"]
mod tests;