//! 跟踪模型可见的权限指令与已批准命令前缀的变化。

// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态上下文片段类型
use super::WorldStateContextFragment;
// 引入世界状态哈希类型
use super::WorldStateHash;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入已批准命令前缀保存片段类型
use crate::context::ApprovedCommandPrefixSaved;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入权限指令类型
use crate::context::PermissionsInstructions;
// 引入 XML 转义文本追加函数
use crate::context::environment_context::push_xml_escaped_text;
// 引入执行策略类型
use codex_execpolicy::Policy;
// 引入渲染后的世界状态片段类型
use codex_extension_api::RenderedWorldStateFragment;
// 引入审批提示上下文类型
use codex_prompts::ApprovalPromptContext;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入权限配置文件类型
use codex_protocol::models::PermissionProfile;
// 引入格式化允许前缀的函数
use codex_protocol::models::format_allow_prefixes;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入文件系统沙箱策略上下文类型
use codex_protocol::permissions::FileSystemSandboxPolicyContext;
// 引入审批策略类型
use codex_protocol::protocol::AskForApproval;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;
// 引入有序映射类型
use std::collections::BTreeMap;
// 引入有序集合类型
use std::collections::BTreeSet;
// 引入路径类型
use std::path::Path;

/// 当前对模型可见的权限指令。
#[derive(Clone, Debug)]
pub(crate) struct PermissionsState {
    // 可选的已保存前缀标题
    saved_prefix_heading: Option<String>,
    // 权限快照
    snapshot: PermissionsSnapshot,
    // None 表示无作用域文本：旧版描述或线程默认回退
    descriptions: BTreeMap<Option<String>, PermissionDescription>,
}

/// 单个权限描述及其比较值，不含已保存前缀。
#[derive(Clone, Debug)]
pub(crate) struct PermissionDescription {
    // 权限指令
    instructions: PermissionsInstructions,
    // 指令指纹哈希
    fingerprint: WorldStateHash,
}

// 权限快照枚举，支持新旧三种序列化形式
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum PermissionsSnapshot {
    // 按环境分组的作用域快照
    Scoped {
        // 环境 ID 到指纹哈希的映射
        environments: BTreeMap<String, WorldStateHash>,
        // 可选的线程默认指纹哈希
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_defaults: Option<WorldStateHash>,
        // 已批准的命令前缀集合
        approved_command_prefixes: BTreeSet<Vec<String>>,
    },
    // 当前单作用域格式快照
    Current {
        // 指令指纹哈希
        instructions: WorldStateHash,
        // 已批准的命令前缀集合
        approved_command_prefixes: BTreeSet<Vec<String>>,
    },
    // 旧版格式快照，仅含指令哈希
    Legacy(WorldStateHash),
}

// 权限描述实现块
impl PermissionDescription {
    // 从权限配置文件、审批策略等构造权限描述并计算指纹
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        permission_profile: &PermissionProfile,
        approval_policy: AskForApproval,
        approval_context: ApprovalPromptContext<'_>,
        exec_policy: &Policy,
        cwd: &Path,
        paths: Option<&FileSystemSandboxPolicyContext<'_>>,
        exec_permission_approvals_enabled: bool,
        request_permissions_tool_enabled: bool,
    ) -> Self {
        // 定义按给定策略构造权限指令的闭包
        let build_instructions = |exec_policy| {
            PermissionsInstructions::from_permission_profile(
                permission_profile,
                approval_policy,
                approval_context,
                exec_policy,
                cwd,
                paths,
                exec_permission_approvals_enabled,
                request_permissions_tool_enabled,
            )
        };
        let instructions = build_instructions(exec_policy);
        // 用空策略构造不含已批准前缀的指令以计算指纹
        let instructions_without_approved_prefixes = build_instructions(&Policy::empty());
        Self {
            instructions,
            fingerprint: WorldStateHash::from_fragment(&instructions_without_approved_prefixes),
        }
    }
}

// 权限状态实现块
impl PermissionsState {
    // 从描述映射、执行策略、审批上下文与按环境标志构造状态
    pub(crate) fn new(
        descriptions: BTreeMap<Option<String>, PermissionDescription>,
        exec_policy: &Policy,
        approval_context: ApprovalPromptContext<'_>,
        per_environment: bool,
    ) -> Self {
        // 收集已批准的命令前缀集合
        let approved_command_prefixes = exec_policy.get_allowed_prefixes().into_iter().collect();
        // 按是否按环境分组构造对应快照
        let snapshot = if per_environment {
            PermissionsSnapshot::Scoped {
                environments: descriptions
                    .iter()
                    .filter_map(|(id, description)| {
                        Some((id.clone()?, description.fingerprint.clone()))
                    })
                    .collect(),
                thread_defaults: descriptions
                    .get(&None)
                    .map(|description| description.fingerprint.clone()),
                approved_command_prefixes,
            }
        } else {
            PermissionsSnapshot::Current {
                instructions: descriptions[&None].fingerprint.clone(),
                approved_command_prefixes,
            }
        };
        Self {
            saved_prefix_heading: approval_context
                .approved_command_prefix_saved_heading()
                .map(str::to_owned),
            snapshot,
            descriptions,
        }
    }

    // 判断是否存在非空权限指令
    fn has_instructions(&self) -> bool {
        self.descriptions
            .values()
            .any(|description| !description.instructions.is_empty())
    }
}

// 为权限状态实现世界状态节 trait
impl WorldStateSection for PermissionsState {
    // 节标识常量
    const ID: &'static str = "permissions";
    // 快照类型
    type Snapshot = PermissionsSnapshot;

    // 判断片段是否为旧版权限指令格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer" && PermissionsInstructions::matches_text(text)
    }

    // 仅在存在指令时需要保留片段匹配器
    fn has_current_retained_fragment_matcher(&self) -> bool {
        // 初始为空的指令可以拥有检查点而没有片段
        self.has_instructions()
    }

    // 判断保留片段是否匹配
    fn matches_retained_fragment(role: &str, text: &str) -> bool {
        Self::matches_legacy_fragment(role, text)
    }

    // 渲染与上一快照的差异，处理作用域描述与前缀变化
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 快照完全相同时无需更新
        if let PreviousSectionState::Known(previous) = &previous
            && *previous == &self.snapshot
        {
            return (None, Vec::new());
        }
        let current = self.snapshot.clone();
        // 首次出现且无指令时仅记录快照
        if matches!(previous, PreviousSectionState::Absent) && !self.has_instructions() {
            return (Some(current), Vec::new());
        }
        // 处理作用域快照的差异
        if let PermissionsSnapshot::Scoped {
            approved_command_prefixes,
            ..
        } = &self.snapshot
        {
            let mut updates = Vec::new();
            let mut previous_descriptions = BTreeMap::new();
            let mut previous_prefixes = None;
            // 从上一作用域快照提取环境描述与前缀
            if let PreviousSectionState::Known(PermissionsSnapshot::Scoped {
                environments,
                thread_defaults,
                approved_command_prefixes,
            }) = previous
            {
                previous_descriptions.extend(
                    environments
                        .iter()
                        .map(|(id, hash)| (Some(id.clone()), hash)),
                );
                previous_descriptions.extend(thread_defaults.as_ref().map(|hash| (None, hash)));
                previous_prefixes = Some(approved_command_prefixes);
            }
            // 环境仍被选中但不再就绪时撤回其旧描述，即便环境上下节被禁用
            for id in previous_descriptions
                .keys()
                .filter(|id| !self.descriptions.contains_key(*id))
            {
                updates.push(scoped_permissions_update(
                    id.as_deref(),
                    /*instructions*/ None,
                ));
            }
            // 切换模型可能使已保存的命令批准失效，需与各环境其他规则分开跟踪
            // 新增只发简短通知，移除则需重新发送完整当前规则
            let prefixes_removed = previous_prefixes
                .is_some_and(|prefixes| !prefixes.is_subset(approved_command_prefixes));
            for (id, description) in &self.descriptions {
                // 前缀被移除或描述指纹变化时输出完整作用域描述
                if prefixes_removed
                    || previous_descriptions.get(id).copied() != Some(&description.fingerprint)
                {
                    updates.push(scoped_permissions_update(
                        id.as_deref(),
                        Some(&description.instructions),
                    ));
                }
            }
            // 已保存前缀适用于所有环境，包括自身描述未变的环境
            // 若为移除则改由上面刷新完整文本
            if !prefixes_removed
                && let Some(previous_prefixes) = previous_prefixes
                && previous_prefixes != approved_command_prefixes
            {
                let added = approved_command_prefixes
                    .difference(previous_prefixes)
                    .cloned()
                    .collect();
                if let Some(prefixes) = format_allow_prefixes(added) {
                    updates.push(WorldStateUpdate::fragment(ApprovedCommandPrefixSaved::new(
                        prefixes,
                        self.saved_prefix_heading.as_deref(),
                    )));
                }
            }
            return (Some(current), updates);
        }
        // 以下为非作用域快照的处理，取无作用域指令
        let instructions = &self.descriptions[&None].instructions;
        // 上一为作用域快照时撤回各作用域描述并发送当前指令
        if let PreviousSectionState::Known(PermissionsSnapshot::Scoped {
            environments,
            thread_defaults,
            ..
        }) = &previous
        {
            let mut updates = environments
                .keys()
                .map(|id| Some(id.as_str()))
                .chain(thread_defaults.as_ref().map(|_| None))
                .map(|id| scoped_permissions_update(id, /*instructions*/ None))
                .collect::<Vec<_>>();
            updates.push(WorldStateUpdate::fragment(instructions.clone()));
            return (Some(current), updates);
        }
        // 比较上一当前格式快照与当前快照
        match (previous, &self.snapshot) {
            (
                PreviousSectionState::Known(PermissionsSnapshot::Current {
                    instructions: previous_instructions,
                    approved_command_prefixes: previous_prefixes,
                }),
                PermissionsSnapshot::Current {
                    instructions,
                    approved_command_prefixes,
                },
            ) if previous_instructions == instructions => {
                // 指令未变且仅新增前缀时只发送前缀通知
                if previous_prefixes.is_subset(approved_command_prefixes) {
                    let added_prefixes = approved_command_prefixes
                        .difference(previous_prefixes)
                        .cloned()
                        .collect();
                    if let Some(prefixes) = format_allow_prefixes(added_prefixes) {
                        return (
                            Some(current),
                            vec![WorldStateUpdate::fragment(ApprovedCommandPrefixSaved::new(
                                prefixes,
                                self.saved_prefix_heading.as_deref(),
                            ))],
                        );
                    }
                }
            }
            // 旧版哈希与当前指令指纹相同时无需更新
            (
                PreviousSectionState::Known(PermissionsSnapshot::Legacy(previous)),
                PermissionsSnapshot::Current { .. },
            ) if previous == &WorldStateHash::from_fragment(instructions) => {
                return (Some(current), Vec::new());
            }
            _ => {}
        }

        // 其余情况发送完整当前指令
        (
            Some(current),
            vec![WorldStateUpdate::fragment(instructions.clone())],
        )
    }
}

/// 为环境的规则加标签；无环境 ID 时为线程默认值。
/// 指令缺失时撤回该作用域的先前描述。
fn scoped_permissions_update(
    environment_id: Option<&str>,
    instructions: Option<&PermissionsInstructions>,
) -> WorldStateUpdate {
    let mut text = String::new();
    // 有环境 ID 时用 environment 标签，否则用 thread_defaults 标签
    let end = if let Some(id) = environment_id {
        text.push_str("<environment id=\"");
        push_xml_escaped_text(&mut text, id);
        text.push_str("\">\n");
        "</environment>"
    } else {
        text.push_str("<thread_defaults>\n");
        "</thread_defaults>"
    };
    if let Some(instructions) = instructions {
        // 取指令正文文本追加到标签内
        let ContentItem::InputText { text: body } = instructions.body() else {
            unreachable!("permission instructions are text")
        };
        text.push_str(&body);
    } else {
        // 指令缺失时输出撤回提示
        text.push_str("The previous permission description for this scope is no longer current.\n");
    }
    text.push_str(end);
    WorldStateUpdate::fragment(WorldStateContextFragment {
        fragment: RenderedWorldStateFragment::new(
            "developer",
            PermissionsInstructions::type_markers(),
            input_text(text),
        ),
        content_kind: ContentItemKind("permissions.instructions".to_string()),
    })
}

// 测试模块：权限测试
#[cfg(test)]
#[path = "permissions_tests.rs"]
mod tests;