//! 将最新保留的 Apps 片段与选定模型的措辞进行对齐。
//! 持久化的可用性位使旧客户端能够恢复其内置指引。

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
// 引入内置 Apps 指令类型
use crate::context::AppsInstructions;
// 引入目录 Apps 指令类型
use crate::context::CatalogAppsInstructions;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入已解析 Apps 指令类型
use codex_prompts::ResolvedAppsInstructions;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;

// 替换提示：新的 Apps 使用指令将替换所有先前提供的指令
const REPLACEMENT_NOTICE: &str =
    "\nThese Apps usage instructions replace all previously provided Apps usage instructions.\n\n";
// 移除提示：先前的 Apps 使用指令不再适用
const REMOVAL_NOTICE: &str = "\nThe previously provided Apps usage instructions no longer apply.\n";

// Apps 指令状态
#[derive(Clone, Debug)]
pub(crate) struct AppsInstructionsState {
    // 是否可用
    available: bool,
    // 已解析的 Apps 指令
    resolved: ResolvedAppsInstructions,
}

// Apps 指令快照枚举，支持两种序列化形式
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum AppsInstructionsSnapshot {
    /// 目录化之前的读取器在值为 false 时追加其内置指令。
    BundledAvailable(bool),
    /// 读取现有目录检查点。当目录措辞与内置措辞逐字节相同时仍使用此形式：
    /// 旧读取器可保留它，而新读取器必须记住其目录来源，以防 Apps 变为不可用。
    Catalog {
        // 可选的指令哈希
        instructions: Option<WorldStateHash>,
        // 是否来自目录
        catalog: bool,
    },
}

/// 保留历史中仍然适用的指令。
enum RetainedGuidance<'a> {
    // 无指令
    None,
    // 内置指令
    Bundled,
    // 目录指令文本
    Catalog(&'a str),
}

// 保留指令实现块
impl<'a> RetainedGuidance<'a> {
    // 从上一快照与保留片段恢复应保留的指令
    fn recover(
        previous: PreviousSectionState<'_, AppsInstructionsSnapshot>,
        retained: Option<&'a str>,
        bundled: &'a str,
        catalog_selected: bool,
    ) -> Self {
        // 引入快照枚举变体
        use AppsInstructionsSnapshot::BundledAvailable;
        use AppsInstructionsSnapshot::Catalog;

        // 世界状态匹配器已检查过 developer 角色与两个标记
        // 从保留片段提取正文（去除首尾标记）
        let body = retained.map(str::trim).map(|text| {
            let (open, close) = if CatalogAppsInstructions::matches_text(text) {
                CatalogAppsInstructions::type_markers()
            } else {
                AppsInstructions::type_markers()
            };
            &text[open.len()..text.len() - close.len()]
        });
        // 无保留正文时依据上一快照推断
        let Some(body) = body else {
            return match previous {
                PreviousSectionState::Absent
                | PreviousSectionState::Known(BundledAvailable(false)) => Self::None,
                PreviousSectionState::Unknown
                | PreviousSectionState::Known(BundledAvailable(true)) => Self::Bundled,
                PreviousSectionState::Known(Catalog {
                    instructions: None, ..
                }) => Self::None,
                PreviousSectionState::Known(Catalog {
                    instructions: Some(_),
                    ..
                }) => Self::Bundled,
            };
        };
        // 之前的目录检查点带有哈希，用于区分内容恰似提示语的文本
        let saved_literal = matches!(previous, PreviousSectionState::Known(Catalog { instructions: Some(hash), .. })
            if (body == REMOVAL_NOTICE || body.starts_with(REPLACEMENT_NOTICE)) && *hash == fingerprint(body));
        // 判断保留指令的实际措辞
        let wording = if saved_literal {
            body
        } else if body == REMOVAL_NOTICE {
            return Self::None;
        } else {
            body.strip_prefix(REPLACEMENT_NOTICE).unwrap_or(body)
        };
        // 措辞与内置不同则视为目录指令
        if wording != bundled {
            return Self::Catalog(wording);
        }
        match previous {
            // 上一快照明确来自目录时保留目录来源
            PreviousSectionState::Known(Catalog { catalog: true, .. }) => Self::Catalog(wording),
            // 旧客户端可能在不附加退役提示的情况下禁用 Apps；正常恢复内置措辞，
            // 但显式目录选择优先
            PreviousSectionState::Known(
                BundledAvailable(false)
                | Catalog {
                    instructions: None,
                    catalog: false,
                },
            ) if !catalog_selected => Self::None,
            _ => Self::Bundled,
        }
    }
}

// 计算文本的世界状态哈希指纹
fn fingerprint(text: &str) -> WorldStateHash {
    WorldStateHash::from_json(&serde_json::Value::String(text.to_owned()))
}

// Apps 指令状态实现块
impl AppsInstructionsState {
    // 以可用性与已解析指令构造状态
    pub(crate) fn new(available: bool, resolved: ResolvedAppsInstructions) -> Self {
        Self {
            available,
            resolved,
        }
    }
}

// 为 Apps 指令状态实现世界状态节 trait
impl WorldStateSection for AppsInstructionsState {
    // 节标识常量
    const ID: &'static str = "apps_instructions";
    // 快照类型
    type Snapshot = AppsInstructionsSnapshot;
    // 需要最新片段
    const NEEDS_LATEST_FRAGMENT: bool = true;

    // 判断片段是否为旧版 Apps 指令格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer"
            && (AppsInstructions::matches_text(text) || CatalogAppsInstructions::matches_text(text))
    }

    // 支持保留片段匹配器
    fn has_retained_fragment_matcher() -> bool {
        true
    }

    // 判断保留片段是否匹配
    fn matches_retained_fragment(role: &str, text: &str) -> bool {
        Self::matches_legacy_fragment(role, text)
    }

    // 渲染差异，无保留片段时调用保留差异渲染
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        self.render_retained_diff(previous, None)
    }

    // 结合保留片段渲染与上一快照的差异
    fn render_retained_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
        retained: Option<&str>,
    ) -> SectionTransition<Self::Snapshot> {
        // 取内置 Apps 指令默认文本
        let bundled = AppsInstructions::default().0;
        // 是否使用目录覆盖
        let catalog = self.resolved.catalog_override;
        // 恢复上一状态应保留的指令
        let previous = RetainedGuidance::recover(previous, retained, &bundled, catalog);
        // 可用且非空时取已解析的使用指令
        let instructions = self
            .available
            .then_some(self.resolved.usage_instructions.as_str())
            .filter(|text| !text.is_empty());
        // 判断当前指令是否与内置相同
        let is_bundled = instructions == Some(bundled.as_str());
        // 依据目录标志与内置判断构造快照
        let snapshot = if catalog && is_bundled {
            AppsInstructionsSnapshot::Catalog {
                instructions: Some(fingerprint(&bundled)),
                catalog: true,
            }
        } else {
            AppsInstructionsSnapshot::BundledAvailable(is_bundled)
        };
        // 取上一状态对应的措辞文本
        let previous_wording = match previous {
            RetainedGuidance::None => None,
            RetainedGuidance::Bundled => Some(bundled.as_str()),
            RetainedGuidance::Catalog(text) => Some(text),
        };
        // 措辞未变时无需更新
        if previous_wording == instructions {
            return (Some(snapshot), Vec::new());
        }
        // 构造需发送的指令正文
        let body = match instructions {
            // 近似提示语的文本即使首次出现也需加替换前缀，
            // 使恢复时能精确剥离一层并保留所提供文本的每个字节
            Some(text)
                if previous_wording.is_some()
                    || text.starts_with(REPLACEMENT_NOTICE)
                    || text == REMOVAL_NOTICE =>
            {
                format!("{REPLACEMENT_NOTICE}{text}")
            }
            // 其余情况原样输出
            Some(text) => text.to_owned(),
            // 目录模式或此前为目录指令时发送移除提示
            None if catalog || matches!(previous, RetainedGuidance::Catalog(_)) => {
                REMOVAL_NOTICE.to_owned()
            }
            // 其余无指令情况无需更新
            None => return (Some(snapshot), Vec::new()),
        };
        // 按是否内置选择对应片段类型构造更新
        let update = if is_bundled {
            WorldStateUpdate::fragment(AppsInstructions(body))
        } else {
            WorldStateUpdate::fragment(CatalogAppsInstructions(body))
        };
        (Some(snapshot), vec![update])
    }
}

// 测试模块：Apps 指令测试
#[cfg(test)]
#[path = "apps_instructions_tests.rs"]
mod tests;