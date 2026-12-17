//! 宿主输入：用于子代理启动，以及仅限根（root-only）的能力限制。

use super::admission::AgentTurnAdmission;              // 回合准入 trait（宿主容量申请）
use super::usage::AgentUsageAccounting;                // agent 用量记账 trait
use crate::agent::api::AgentControl;                   // agent 控制（Controller 侧协调）
use crate::agents_md_manager::SessionInstructions;     // 会话指令（来自 AGENTS.md）
use crate::exec_policy::ExecPolicyManager;             // exec 策略管理器
use codex_execpolicy::Policy;                          // exec 策略
use codex_execpolicy::RequirementsExecPolicy;          // 托管要求（requirements）exec 策略
use codex_protocol::SessionId;                         // 会话 ID
use codex_protocol::ThreadId;                          // 线程 ID
use codex_protocol::capabilities::SelectedCapabilityRoot; // 选中的能力根
use codex_protocol::config_types::ApprovalsReviewer;   // 审批复核人
use codex_protocol::dynamic_tools::DynamicToolSpec;    // 动态工具声明
use codex_protocol::models::BaseInstructions;          // 基础指令（含文本与来源）
use codex_protocol::models::PermissionProfile;         // 权限配置档案
use codex_protocol::protocol::AskForApproval;          // 审批策略（询问/拒绝等）
use codex_protocol::protocol::TurnEnvironmentRequest;  // 回合环境请求
use codex_utils_absolute_path::AbsolutePathBuf;        // 绝对路径
use std::sync::Arc;                                    // 原子引用计数

/// 将某线程的“仅限根（root-only）能力”限制为原生子代理的受限状态。
///
/// 使用要点：
/// - 受信任的宿主在线程启动时的 [`codex_extension_api::ExtensionDataInit`] 中提供此标记，
///   冷恢复（cold-resume）线程时同样需要提供；
/// - Core 在启动时**一次性**捕获它；
/// - 嵌入方（embeddings）可在扩展启动与 MCP 投影（projection）期间读取它，
///   以应用自己的仅限根限制；
/// - 会话归属（session attribution）、agent 谱系（lineage）与线程的权限配置档案
///   来自其常规启动输入；
/// - 原生子代理**始终**受限。
///
/// 对于 agent fork：
/// - 宿主还必须提供带有原生 agent-fork 来源（provenance）的历史；
/// - 这会把复制的消息标记为“继承（inherited）”，并排除源（source）的 Guardian 检查点；
/// - 为 Guardian 获取当前根证据是宿主的另一项独立职责。
#[derive(Clone, Copy, Debug)]
pub struct RestrictRootCapabilities;

/// 根（root）的会话 ID，由受信任的宿主为新子代理或已准备的 fork 提供。
///
/// 使用要点：
/// - 将其插入线程启动时的 [`codex_extension_api::ExtensionDataInit`]；
/// - 子代理保留自己**独立**的线程 ID；
/// - 恢复（resumed）的线程从持久化元数据中取得会话 ID；
/// - 原生子代理从它们的 controller 取得会话 ID；
/// - 若要限制根能力，还需同时提供 [`RestrictRootCapabilities`]。
#[derive(Clone, Copy, Debug)]
pub struct InheritedSessionId(pub SessionId);

/// 在宿主树（host's tree）中预留的新子代理 ID。
///
/// 使用要点：
/// - 宿主负责提交成员关系（commits membership）、串行化启动尝试，
  ///   并对重试去重（deduplicates retries）；
/// - Core 从调用（invocation）与子代理请求中推导出父、会话与路径；
/// - 默认由 controller 提供运行时协调（runtime coordination）；
/// - 若要使用宿主拥有的准入与记账，启动贡献者（startup contributor）必须显式选择
///   `AgentRuntimeOwnership::Host`。
pub struct HostThreadSpawnReservation {
    /// 预留的子代理线程 ID。
    pub thread_id: ThreadId,
    /// agent 控制（Controller 侧协调接口）。
    pub control: Arc<dyn AgentControl>,
    /// 宿主拥有子代理的准入提供者；生命周期贡献者（lifecycle contributor）也可以安装它。
    pub turn_admission: Option<Arc<dyn AgentTurnAdmission>>,
    /// 宿主拥有子代理的可选用量记账。若预留与贡献者均未提供，
    /// 宿主拥有的子代理将**禁用**记账；Controller 拥有的子代理保留其 controller 的记账。
    pub usage_accounting: Option<Arc<dyn AgentUsageAccounting>>,
}

/// 从工具调用中捕获的父输入，供宿主启动或 fork 子代理使用。
///
/// 使用要点：
/// - 宿主负责绑定目标（destination）的服务并应用请求的子代理设置；
/// - 仓库指令（repository instructions）在**目标处**被发现（而非继承）。
pub struct PreparedChildContext {
    /// 发起者标识。
    pub originator: String,
    /// 生效的父基础指令，包含其是自定义（custom）还是模型拥有（model-owned）的来源信息。
    /// 应将 `text` 与 `provenance` 一并应用到目标配置，使模型拥有的指令保留其正常的
    /// 模型切换行为；随后再应用请求的子代理覆盖。
    pub base_instructions: BaseInstructions,
    /// 按原生继承规则得到的开发者指令，包含 V2 子代理覆盖（override）。
    /// 请求的子代理角色覆盖会在此继承值之后应用。
    pub developer_instructions: Option<String>,
    /// 用户指令。
    pub user_instructions: Option<String>,
    /// 线程指令。
    pub thread_instructions: Option<String>,
    /// 工作目录。
    pub cwd: AbsolutePathBuf,
    /// 回合环境请求列表。
    pub environments: Vec<TurnEnvironmentRequest>,
    /// 选中的能力根列表。
    pub selected_capability_roots: Vec<SelectedCapabilityRoot>,
    /// 解析后的权限配置档案。
    pub resolved_permission_profile: PermissionProfile,
    /// 审批策略。
    pub approval_policy: AskForApproval,
    /// 审批复核人。
    pub approvals_reviewer: ApprovalsReviewer,
    /// 准备时刻的父 exec 策略。仅在与策略来源兼容时才继承。
    pub exec_policy: Arc<Policy>,
    /// 用于加载该策略的托管要求（在任何会话修正之前）。
    pub exec_policy_source_requirements: Option<Arc<RequirementsExecPolicy>>,
    /// 新子代理可继承的当前工具声明；宿主负责提供它们的执行路由。
    pub dynamic_tools: Vec<DynamicToolSpec>,
    /// 禁用的插件 ID 列表。
    pub disabled_plugin_ids: Vec<String>,
}

/// crate 内部使用的子代理继承信息（从父传递给子代理）。
pub(crate) struct PreparedChildInheritance {
    /// 传给子代理的 service tier（若设置）。
    pub(crate) spawn_service_tier: Option<String>,
    /// 会话指令（来自 AGENTS.md）。
    pub(crate) instructions: SessionInstructions,
    /// 继承的 exec 策略管理器（若设置）。
    pub(crate) exec_policy: Option<Arc<ExecPolicyManager>>,
    /// 发起者标识。
    pub(crate) originator: String,
    /// fork 时的 attachment 来源（父线程 ID）；仅 fork 模式设置。
    pub(crate) attachment_source: Option<ThreadId>,
}