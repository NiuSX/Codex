//! 协调一个 agent 树（agent tree），与其线程运行在何处无关。
//!
//! 该 trait 及其请求使用共享的 agent 类型与已捕获的设置。存活线程（live threads）
//! 与回合上下文保留在运行时中。实现方负责成员关系（membership）、加载（loading）、
//! 投递（delivery）与共享资源。这些 Rust 契约**不**定义线上协议（wire protocol）。

use crate::agent::types::AgentExecutionGuard;          // 执行守卫（任务结束时释放容量）
use crate::agent::types::AgentMessage;                 // agent 消息
use crate::agent::types::AgentMetadata;                // agent 元数据
use crate::agent::types::LiveAgent;                    // 存活的 agent
use crate::agent::types::MessageDeliveryMode;          // 消息投递模式（queue-only / follow-up 等）
use crate::agent::types::SpawnAgentOptions;            // spawn agent 的选项
use crate::codex_thread::GuardianRootSnapshot;         // Guardian 根快照
use crate::codex_thread::ThreadConfigSnapshot;         // 线程配置快照
use crate::config::Config;                             // 配置
use crate::rollout_budget::RolloutBudgetReminder;      // rollout 预算提醒
use codex_protocol::AgentPath;                         // agent 路径
use codex_protocol::SessionId;                         // 会话 ID
use codex_protocol::ThreadId;                          // 线程 ID
use codex_protocol::error::Result;                     // 结果类型
use codex_protocol::protocol::AgentStatus;             // agent 状态
use codex_protocol::protocol::CodexErrorInfo;          // 错误信息（用于选择父通知中的指引）
use codex_protocol::protocol::MultiAgentVersion;       // 多 agent 协议版本
use codex_protocol::protocol::SessionSource;           // 会话来源
use codex_protocol::protocol::TokenUsage;              // token 用量
use codex_protocol::turn_input::TurnStartOptions;      // 回合启动选项
use codex_rollout_trace::ThreadTraceContext;           // 线程追踪上下文（诊断 trace）
use codex_tool_call_id::ToolCallId;                    // 工具调用 ID
use codex_user_input::ResolvedUserInput;               // 已解析的用户输入
use futures::future::BoxFuture;                        // 装箱的异步 future

// 保持动态派发（dynamic dispatch）作为该契约的编译期属性。
const _: Option<&dyn AgentControl> = None;

/// 通过本地或宿主后端协调 agent 操作与共享状态。
///
/// 使用要点：
/// - 实现方保留现有的唤醒模式（wake modes），并把加载与投递封装在完整的操作之后；
/// - “投递成功”表示已接受（accepted），**不是**已被模型读取；
/// - 本地后端保留其现有的尽力而为（best-effort）上报与运行时观察策略；
/// - 远程所有权、重试与恢复属于独立的后端工作；
/// - 装箱的 Send future 允许调用方使用 `Arc<dyn AgentControl>`。
pub trait AgentControl: Send + Sync {
    /// 仅当本 controller 确实拥有原生计费（native billing）时才暴露账户；
    /// 外部 controller 保留自己的账本，无需提供数值读取。
    fn native_rollout_budget(&self) -> Option<std::sync::Arc<crate::RolloutBudget>> {
        None
    }

    /// 返回本 controller 的身份（会话 ID）。
    fn identity(&self) -> SessionId;

    /// 相对于调用方已捕获的来源（source）解析 ID 或名称，**不加载**。
    ///
    /// 本地后端会在解析前惰性注册没有父的调用方（包括直接 ID 的情形）；
    /// 将解析保持分离，可保留工具错误与分析（analytics）的顺序。
    fn resolve<'a>(
        &'a self,
        caller: ThreadId,
        parent: Option<ThreadId>,
        source: &'a SessionSource,
        target: &'a str,
    ) -> BoxFuture<'a, Result<ThreadId>>;

    /// 启动一个子代理并接受其初始输入，返回其生效设置。
    ///
    /// 约束与语义：
    /// - 在 future 返回接受凭据（acceptance receipt）之前，应保留临时子代理（provisional-child）所有权；
    /// - 一旦返回，调用方的取消**不会**撤回已被接受的子代理；
    /// - 随后的工具结果或传输发布属于调用方，在此边界之外；
    /// - V2 快照会针对已捕获的启动元数据解析 effort，而不改变子代理配置的 effort
    ///   （例如 Ultra 仍会启用主动行为）。
    fn spawn(
        &self,
        request: SpawnRequest,
    ) -> BoxFuture<'_, Result<(LiveAgent, ThreadConfigSnapshot)>>;

    /// 解析、必要时重新加载并接受输入。
    ///
    /// 语义：
    /// - agent 消息保留其归属（attribution）与唤醒模式：仅入队（queue-only）的消息不启动工作，
    ///   后续消息（follow-ups）不能以根为目标；
    /// - 旧式用户输入可以指向 agent 注册表之外的已加载线程。
    fn send(&self, request: SendRequest) -> BoxFuture<'_, Result<DeliveryReceipt>>;

    /// 按顺序取出已入队、不启动回合的邮件，且**不加载**收件方。
    /// 这是内存操作，不执行任何 I/O；返回即把所有权转移给调用方。
    fn take_mailbox(&self, agent: ThreadId) -> Vec<crate::PendingAgentMessage>;

    /// 观察是否有未读邮件可用。应在首次读取之前订阅，以免漏掉到达事件；
    /// 通知不会消费邮件，也不会启动回合。
    fn watch_mailbox(&self, agent: ThreadId) -> tokio::sync::watch::Receiver<bool>;

    /// 通过其存活的直接父代理加载一个已记录的 V2 子代理，**不发送输入**。
    /// 实现方校验所有权，并在父代理当前权限下恢复子代理；
    /// 成功后子代理可通过其线程管理器进行附着（attachment）。
    fn ensure_child_loaded(&self, parent: ThreadId, child: ThreadId) -> BoxFuture<'_, Result<()>>;

    /// 停止当前工作并返回中断前的快照。
    /// V2 会拒绝根/自身目标，并容忍已知未加载的 agent；
    /// 其他模式保留直接 ID 的中断行为。
    fn interrupt(
        &self,
        caller: ThreadId,
        target: AgentTarget,
        version: MultiAgentVersion,
    ) -> BoxFuture<'_, Result<AgentInfo>>;

    /// 使用调用方已捕获的来源解析路径前缀，列出已加载的 agent。
    /// 本地后端会惰性注册没有父的调用方；格式化由调用方负责。
    fn list<'a>(
        &'a self,
        caller: ThreadId,
        parent: Option<ThreadId>,
        source: &'a SessionSource,
        path_prefix: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Vec<LiveAgent>>>;

    /// 为 V2 模型上下文返回已知的直接子代理，**包含未加载的 agent**。
    /// 排序：已加载子代理在前，每组内按字母序；未知父返回空。
    /// 本操作读取现有成员关系，不注册父、也不加载子代理。
    fn child_agent_paths(&self, parent: ThreadId) -> BoxFuture<'_, Vec<AgentPath>>;

    /// 在接受工作前检查容量。此为建议性检查（advisory），**不**预留槽位。
    fn check_turn_admission(
        &self,
        version: MultiAgentVersion,
        source: &SessionSource,
    ) -> Result<()>;

    /// 追踪一个回合的执行，直到其守卫（guard）被丢弃。
    /// 本地准入保留现有的独立容量检查与运行计数；它**不**原子地预留容量。
    /// 根回合与非 V2 回合不返回守卫。
    fn admit_turn(
        &self,
        version: MultiAgentVersion,
        source: &SessionSource,
    ) -> Option<AgentExecutionGuard>;

    /// 为单次推理响应记账（包括压缩 compaction）。每次调用都记录用量；
    /// 调用方只上报一次。`SessionBudgetExceeded` 表示用量已记录且共享预算现已耗尽。
    fn record_usage(&self, usage: Option<TokenUsage>, hook_units: f64)
    -> BoxFuture<'_, Result<()>>;

    /// 向父代理报告终态结果，并向任务发起方报告完成活动。
    /// 本地投递保持尽力而为，并使用上报运行时的诊断 trace；**不**去重。
    fn turn_finished<'a>(
        &'a self,
        outcome: AgentTurnOutcome,
        trace: &'a ThreadTraceContext,
    ) -> BoxFuture<'a, ()>;

    /// 读取最新的共享 service tier，用于常规运行时配置更新点。
    fn service_tier(&self) -> Option<String>;

    /// 与运行时根拥有的配置更新同步地发布一项共享设置。
    fn propagate_config_update(&self, update: AgentConfigUpdate);

    /// 为某个 worker 读取现有的有界根证据（bounded root evidence）。
    /// 本地后端对根、非 V2 树或不可用的根运行时返回 `None`。
    fn get_guardian_package(&self, agent: ThreadId) -> BoxFuture<'_, Option<GuardianRootSnapshot>>;

    /// 获取某 agent 在某窗口的待处理预算提醒（若存在）。
    fn pending_budget_reminder<'a>(
        &'a self,
        agent: ThreadId,
        window: &'a str,
    ) -> BoxFuture<'a, Option<RolloutBudgetReminder>>;

    /// 仅在把提醒插入该 agent 历史之后才确认（acknowledge）。
    fn mark_budget_reminder_delivered<'a>(
        &'a self,
        agent: ThreadId,
        window: &'a str,
        reminder: RolloutBudgetReminder,
    ) -> BoxFuture<'a, ()>;
}

/// 引用（Reference）相对于已注册的调用方解析；ID 保留各操作既有的查找策略，
/// 包括对未注册的已加载线程的旧式访问。
#[derive(Clone, Debug)]
pub enum AgentTarget {
    /// 直接以线程 ID 指定目标。
    Id(ThreadId),
    /// 以字符串引用（相对于调用方解析）指定目标。
    Reference(String),
}

/// 观察现有注册表元数据与运行时快照，**不加载** agent。
/// 已知身份在卸载后仍然存活；未加载（unloaded）不等于已完成（completed）。
/// 缺失的 agent 是操作错误，而不是带有 `AgentStatus::NotFound` 的已加载快照。
#[derive(Clone, Debug)]
pub enum AgentInfo {
    /// 已加载：携带存活的 agent 与配置快照。
    Loaded {
        agent: LiveAgent,
        config: Box<ThreadConfigSnapshot>,
    },
    /// 成员关系已知，但没有运行时被加载；元数据标识该已知 agent。
    Unloaded(AgentMetadata),
}

impl AgentInfo {
    /// 返回该 agent 的元数据（无论已加载还是未加载）。
    pub fn metadata(&self) -> &AgentMetadata {
        match self {
            Self::Loaded { agent, .. } => &agent.metadata,
            Self::Unloaded(metadata) => metadata,
        }
    }

    /// 返回该 agent 的状态；未加载时为 `None`。
    pub fn status(&self) -> Option<&AgentStatus> {
        match self {
            Self::Loaded { agent, .. } => Some(&agent.status),
            Self::Unloaded(_) => None,
        }
    }
}

/// 用户输入会启动或引导（steer）一个回合；agent 消息保留其发送者与唤醒模式。
pub enum AgentInput {
    /// 用户输入（已解析）。
    UserInput(Vec<ResolvedUserInput>),
    /// agent 消息。
    Message {
        /// 消息内容。
        message: AgentMessage,
        /// 投递模式。
        mode: MessageDeliveryMode,
        /// 当收件方把该消息提交到历史时，要关联的原生工具调用。
        source_tool_call_id: Option<ToolCallId>,
    },
}

/// 启动（spawn）一个 agent 的请求。
pub struct SpawnRequest {
    /// 调用方线程 ID。
    pub caller: ThreadId,
    /// 配置。
    pub config: Config,
    /// 启动即开始工作；消息输入必须使用 `TriggerTurn`。
    pub input: AgentInput,
    /// 会话来源。
    pub source: SessionSource,
    /// spawn 选项。
    pub options: SpawnAgentOptions,
}

/// 向某个 agent 发送输入的请求。
pub struct SendRequest {
    /// 调用方线程 ID。
    pub caller: ThreadId,
    /// 目标 agent。
    pub target: AgentTarget,
    /// 若需恢复收件方，则使用的已捕获调用方设置。
    pub resume_config: Config,
    /// 输入内容。
    pub input: AgentInput,
    /// 回合启动选项。
    pub start_options: TurnStartOptions,
}

/// 投递凭据（receipt）。
pub struct DeliveryReceipt {
    /// 收件方线程 ID。
    pub thread_id: ThreadId,
    /// 投递期间捕获的收件方身份，用于活动与工具输出。
    pub metadata: AgentMetadata,
    /// 接受标识，**不是**收件方已处理该输入的证据。
    pub submission_id: String,
}

/// 一个回合的结果（用于完成上报）。
#[derive(Clone)]
pub struct AgentTurnOutcome {
    /// 线程 ID。
    pub thread_id: ThreadId,
    /// 回合 ID。
    pub turn_id: String,
    /// 会话来源。
    pub source: SessionSource,
    /// 父回合 ID（若存在）。
    pub parent_turn_id: Option<String>,
    /// 发起该回合的 agent 路径（若存在）。
    pub initiating_agent_path: Option<AgentPath>,
    /// agent 状态。
    pub status: AgentStatus,
    /// 类型化原因，用于在父通知中选择指引（guidance）。
    pub error_info: Option<CodexErrorInfo>,
}

/// 整棵树共享的设置。`None` 的 service tier 表示恢复默认 tier。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentConfigUpdate {
    /// 更新共享的 service tier。
    ServiceTier(Option<String>),
}