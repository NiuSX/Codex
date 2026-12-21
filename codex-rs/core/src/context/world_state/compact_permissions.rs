// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入已批准命令前缀保存消息前缀常量
use crate::context::APPROVED_COMMAND_PREFIX_SAVED_MESSAGE_PREFIX;
// 引入已批准命令前缀保存片段类型
use crate::context::ApprovedCommandPrefixSaved;
// 引入执行策略类型
use codex_execpolicy::Policy;
// 引入格式化允许前缀的函数
use codex_protocol::models::format_allow_prefixes;
// 引入有序集合类型
use std::collections::BTreeSet;

/// 无需完整权限说明即可见的新近批准命令前缀。
#[derive(Clone, Debug)]
pub(crate) struct CompactPermissionsState {
    // 可选的已保存前缀标题
    saved_prefix_heading: Option<String>,
    // 已批准的命令前缀集合
    prefixes: BTreeSet<Vec<String>>,
}

// 紧凑权限状态实现块
impl CompactPermissionsState {
    // 从执行策略与可选标题构造状态
    pub(crate) fn new(exec_policy: &Policy, saved_prefix_heading: Option<&str>) -> Self {
        Self {
            saved_prefix_heading: saved_prefix_heading.map(str::to_owned),
            prefixes: exec_policy.get_allowed_prefixes().into_iter().collect(),
        }
    }
}

// 为紧凑权限状态实现世界状态节 trait
impl WorldStateSection for CompactPermissionsState {
    // 节标识常量
    const ID: &'static str = "approved_command_prefixes";
    // 快照类型为前缀集合
    type Snapshot = BTreeSet<Vec<String>>;

    // 判断片段是否为旧版已批准前缀保存格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer"
            && text
                .trim_start()
                .starts_with(APPROVED_COMMAND_PREFIX_SAVED_MESSAGE_PREFIX)
    }

    // 渲染与上一快照的差异，仅输出新增的前缀
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 克隆当前前缀集合作为快照
        let current = self.prefixes.clone();
        // 计算相对上一快照新增的前缀
        let added_prefixes = match previous {
            PreviousSectionState::Known(previous) => self
                .prefixes
                .difference(previous)
                .cloned()
                .collect::<Vec<_>>(),
            PreviousSectionState::Absent | PreviousSectionState::Unknown => {
                return (Some(current), Vec::new());
            }
        };
        // 将新增前缀格式化为可选片段
        let fragment: Option<super::WorldStateFragment> = format_allow_prefixes(added_prefixes)
            .filter(|prefixes| !prefixes.is_empty())
            .map(|prefixes| {
                Box::new(ApprovedCommandPrefixSaved::new(
                    prefixes,
                    self.saved_prefix_heading.as_deref(),
                )) as _
            });
        (
            Some(current),
            WorldStateUpdate::optional_boxed_fragment(fragment),
        )
    }
}

// 测试模块：紧凑权限测试
#[cfg(test)]
#[path = "compact_permissions_tests.rs"]
mod tests;