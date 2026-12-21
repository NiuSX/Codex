//! 在目录变更、旧版快照与保留历史之间跟踪字面的通用插件措辞。
//! 仅内置可用性的变化保留其先前的静默移除行为。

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
// 引入可用插件指令类型
use crate::context::AvailablePluginsInstructions;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入已解析的通用插件消息类型
use codex_prompts::ResolvedGenericPluginMessages;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入响应条目类型
use codex_protocol::models::ResponseItem;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;
// 引入 JSON 值类型
use serde_json::Value;

// 替换前缀：新的插件使用指令将替换所有先前提供的指令
const REPLACEMENT_PREFIX: &str = "\nThese plugin usage instructions replace all previously provided plugin usage instructions.\n\n";
// 移除正文：先前的插件使用指令不再适用
const REMOVAL_BODY: &str = "\nThe previously provided plugin usage instructions no longer apply.\n";

// 仅目录退役需要此额外检查点，以区别于旧版静默禁用内置指引的行为；旧客户端读取主 bool 字段
pub(super) const RETIRED_CHECKPOINT_ID: &str = "plugins_instructions_catalog_retired";

// 判断快照是否为目录退役检查点
pub(super) fn is_retired_checkpoint(snapshot: &Value) -> bool {
    snapshot.get("instructions").is_none() && snapshot.get("catalog") == Some(&Value::Bool(true))
}

// 插件指令状态
#[derive(Clone, Debug)]
pub(crate) struct PluginsInstructionsState {
    // 是否可用
    available: bool,
    // 已解析的通用插件消息
    resolved: ResolvedGenericPluginMessages,
    // 可选的保留正文
    retained_body: Option<String>,
}

/// 旧客户端只读取可用性；指引禁用时保持写入 false。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum PluginsInstructionsSnapshot {
    // 当前格式：指令哈希与目录标志
    Current {
        // 可选的指令哈希
        instructions: Option<WorldStateHash>,
        // 是否来自目录
        catalog: bool,
    },
    // 旧版格式：仅可用性布尔值
    Legacy(bool),
}

// 插件指令状态实现块
impl PluginsInstructionsState {
    // 从可用性、已解析消息与历史条目构造状态
    pub(crate) fn new<'a>(
        available: bool,
        resolved: ResolvedGenericPluginMessages,
        history: impl DoubleEndedIterator<Item = &'a ResponseItem>,
    ) -> Self {
        // 取插件指令的起止标记
        let (open, close) = AvailablePluginsInstructions::type_markers();
        // 从历史中查找最近一条匹配的插件指令并提取正文
        let retained_body = history.rev().find_map(|item| match item {
            ResponseItem::Message { role, content, .. } if role == "developer" => {
                content.iter().rev().find_map(|content| match content {
                    ContentItem::InputText { text }
                        if AvailablePluginsInstructions::matches_text(text) =>
                    {
                        let text = text.trim();
                        text.get(open.len()..text.len() - close.len())
                            .map(str::to_owned)
                    }
                    _ => None,
                })
            }
            _ => None,
        });
        Self {
            available,
            resolved,
            retained_body,
        }
    }
}

// 为插件指令状态实现世界状态节 trait
impl WorldStateSection for PluginsInstructionsState {
    // 节标识常量
    const ID: &'static str = "plugins_instructions";
    // 快照类型
    type Snapshot = PluginsInstructionsSnapshot;

    // 判断片段是否为旧版插件指令格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer" && AvailablePluginsInstructions::matches_text(text)
    }

    // 支持保留片段匹配器
    fn has_retained_fragment_matcher() -> bool {
        true
    }

    // 判断保留片段是否匹配
    fn matches_retained_fragment(role: &str, text: &str) -> bool {
        Self::matches_legacy_fragment(role, text)
    }

    // 渲染与上一快照的差异，处理目录变更与保留历史
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 引入快照枚举变体
        use PluginsInstructionsSnapshot::Current;
        use PluginsInstructionsSnapshot::Legacy;

        // JSON 哈希保留 CRLF 及其他字面字节，与片段哈希不同
        let fingerprint =
            |text: &str| WorldStateHash::from_json(&serde_json::Value::String(text.to_string()));
        // 可用时渲染插件指令文本
        let rendered = self
            .available
            .then(|| AvailablePluginsInstructions::from(self.resolved.clone()).0);
        let instructions = rendered.as_deref();
        let current_hash = instructions.map(fingerprint);
        // 目录选择即使可用性被关闭也可能退役保留指引
        let catalog = self.resolved.catalog_override;
        // 取内置插件指令默认文本
        let bundled = AvailablePluginsInstructions::default().0;
        // 从上一状态解析上一哈希与目录标志
        let (mut previous_hash, mut previous_catalog) = match previous {
            PreviousSectionState::Absent | PreviousSectionState::Known(Legacy(false)) => {
                (None, false)
            }
            PreviousSectionState::Unknown | PreviousSectionState::Known(Legacy(true)) => {
                (Some(fingerprint(&bundled)), false)
            }
            PreviousSectionState::Known(Current {
                instructions,
                catalog,
            }) => (instructions.clone(), *catalog),
        };
        // 有保留正文时据此校正上一状态
        if !matches!(previous, PreviousSectionState::Absent)
            && let Some(body) = self.retained_body.as_deref()
        {
            // 目录字段位于 "## Plugins" 正文内、任何过渡性前缀之后
            let retained = (body != REMOVAL_BODY)
                .then(|| body.strip_prefix(REPLACEMENT_PREFIX).unwrap_or(body));
            // 保留文本与内置不同则视为目录指引
            let retained_catalog = retained != Some(bundled.as_str());
            // 旧版 false 快照可与保留的目录指引共存，而仅内置的禁用故意保留旧的内置文本
            if previous_hash.is_some() || previous_catalog || catalog || retained_catalog {
                previous_hash = retained.map(fingerprint);
                previous_catalog |= retained_catalog;
            }
        }
        // 构造当前快照，区分目录退役与旧版静默禁用
        let current = if self.available {
            Current {
                instructions: current_hash.clone(),
                catalog,
            }
        } else if previous_catalog || (catalog && previous_hash.is_some()) {
            Current {
                instructions: None,
                catalog: true,
            }
        } else {
            Legacy(false)
        };
        // 哈希未变时无需更新
        if previous_hash == current_hash {
            return (Some(current), Vec::new());
        }
        // 根据当前指令与上一状态决定发送的正文
        let body = match instructions {
            // 之前有指令时附加替换前缀
            Some(text) if previous_hash.is_some() => format!("{REPLACEMENT_PREFIX}{text}"),
            // 首次提供时原样发送
            Some(text) => text.to_string(),
            // 目录模式下的移除发送移除正文
            None if previous_hash.is_some() && (previous_catalog || catalog) => {
                REMOVAL_BODY.to_string()
            }
            // 其余无指令情况无需更新
            None => return (Some(current), Vec::new()),
        };
        // 500/2,000 字节的字段余量可为下方所有框架内容留出 4 KiB 以内的空间
        (
            Some(current),
            vec![WorldStateUpdate::fragment(AvailablePluginsInstructions(
                body,
            ))],
        )
    }
}

// 测试模块：插件指令测试
#[cfg(test)]
#[path = "plugins_instructions_tests.rs"]
mod tests;