//! Implements shared controller operations using the existing local runtime helpers.
//! Runtime loading, message delivery and shared state remain in their existing modules.
//!
//! 本模块为 `LocalAgentControl` 实现 `AgentControl` trait，
//! 即“共享控制器”的统一接口。它本身不重复实现运行时加载、
//! 消息投递和共享状态管理，而是复用已有的本地运行时辅助函数
//! （runtime / spawn / registry / mailboxes 等）。

use super::LocalAgentControl;
use super::spawn::SpawnInitialInput;
use crate::agent::api::AgentConfigUpdate;
use crate::agent::api::AgentControl;
use crate::agent::api::AgentInfo;
use crate::agent::api::AgentInput;
use crate::agent::api::AgentTarget;
use crate::agent::api::AgentTurnOutcome;
use crate::agent::api::DeliveryReceipt;
use crate::agent::api::SendRequest;
use crate::agent::api::SpawnRequest;
use crate::agent::types::AgentExecutionGuard;
use crate::agent::types::LiveAgent;
use crate::agent::types::MessageDeliveryMode;
use crate::agent_communication::AgentCommunicationContext;
use crate::agent_communication::AgentCommunicationKind;
use crate::codex_thread::GuardianRootSnapshot;
use crate::codex_thread::ThreadConfigSnapshot;
use crate::rollout_budget::RolloutBudgetReminder;
use codex_protocol::AgentPath;
use codex_protocol::SessionId;
use codex_protocol::ThreadId;
use codex_protocol::error::CodexErr;
use codex_protocol::error::Result;
use codex_protocol::protocol::MultiAgentVersion;
use codex_protocol::protocol::Op;
use codex_protocol::protocol::SessionSource;
use codex_protocol::protocol::TokenUsage;
use codex_rollout_trace::ThreadTraceContext;
use futures::future::BoxFuture;
use std::collections::HashSet;

impl AgentControl for LocalAgentControl {
    /// 返回本控制器使用的 rollout 预算（Budget）的共享引用。
    /// 返回 `Arc` 的克隆，调用方与运行时共享同一份预算状态。
    fn native_rollout_budget(&self) -> Option<std::sync::Arc<crate::RolloutBudget>> {
        Some(std::sync::Arc::clone(&self.runtime.rollout_budget))
    }

    /// 返回本控制器的会话 ID（SessionId），用于标识当前 agent 会话。
    fn identity(&self) -> SessionId {
        self.session_id()
    }

    /// 把调用方给出的 target 字符串解析为一个具体的 `ThreadId`。
    ///
    /// 参数：
    /// - `caller`：发起解析的线程 ID（用于注册根会话关系）。
    /// - `parent`：可选的父线程 ID。
    /// - `source`：会话来源（决定解析 agent 引用时的命名空间/上下文）。
    /// - `target`：目标字符串，可能是线程 ID 字面量，也可能是 agent 路径。
    ///
    /// 解析顺序：
    /// 1. 先把 caller/parent 注册为会话根关系；
    /// 2. 如果 target 本身能直接解析成 ThreadId，就直接返回；
    /// 3. 否则按 agent 引用（路径）异步解析。
    fn resolve<'a>(
        &'a self,
        caller: ThreadId,
        parent: Option<ThreadId>,
        source: &'a SessionSource,
        target: &'a str,
    ) -> BoxFuture<'a, Result<ThreadId>> {
        Box::pin(async move {
            self.runtime.register_session_root(caller, parent);
            if let Ok(thread_id) = ThreadId::from_string(target) {
                return Ok(thread_id);
            }
            self.runtime
                .resolve_agent_reference(caller, source, target)
                .await
        })
    }

    /// 生成（spawn）一个新的子 agent，并返回其运行实例和线程配置快照。
    ///
    /// 关键点：spawn 的初始输入必须能够“启动子 agent 的这一轮 turn”，
    /// 因此 `Message` 类型的输入只接受 `TriggerTurn` 模式。
    fn spawn(
        &self,
        request: SpawnRequest,
    ) -> BoxFuture<'_, Result<(LiveAgent, ThreadConfigSnapshot)>> {
        Box::pin(async move {
            let SpawnRequest {
                caller,
                config,
                input,
                source,
                options,
            } = request;

            // 将通用 AgentInput 转换为 spawn 专用的初始输入类型。
            let input = match input {
                AgentInput::UserInput(input) => SpawnInitialInput::UserInput(input),
                AgentInput::Message {
                    message,
                    mode,
                    source_tool_call_id,
                } => {
                    // 只有 TriggerTurn 模式才能作为 spawn 的初始输入；
                    // QueueOnly 只是排队，不会触发子 agent 的首轮执行。
                    if mode != MessageDeliveryMode::TriggerTurn {
                        return Err(CodexErr::InvalidRequest(
                            "spawn input must start the child turn".to_string(),
                        ));
                    }

                    // 从 source 中拿到接收方（即被 spawn 的子 agent）的规范路径。
                    let recipient = source.get_agent_path().ok_or_else(|| {
                        CodexErr::InvalidRequest(
                            "spawned agent is missing a canonical task name".to_string(),
                        )
                    })?;

                    // 子 agent 路径形如 "parent/child"，取父路径部分作为消息的 author。
                    let author = recipient
                        .as_str()
                        .rsplit_once('/')
                        .and_then(|(parent, _)| AgentPath::try_from(parent).ok())
                        .ok_or_else(|| {
                            CodexErr::InvalidRequest("spawn input needs a child path".to_string())
                        })?;

                    // 构造跨 agent 通信形式的初始输入，并附带通信上下文
                    // （类型为 Spawn，记录发送者线程和工具调用 ID）。
                    SpawnInitialInput::InterAgentCommunication(
                        message.into_communication(author, recipient, mode),
                        AgentCommunicationContext {
                            kind: AgentCommunicationKind::Spawn,
                            sender_thread_id: caller,
                            source_tool_call_id,
                        },
                    )
                }
            };

            // 复用内部 spawn 实现；这里显式传入 source 作为父来源。
            Box::pin(self.spawn_agent_internal(config, input, Some(source), options)).await
        })
    }

    /// 向目标 agent 发送输入或消息，并返回投递回执。
    ///
    /// 根据输入类型分两条路径：
    /// - `UserInput`：普通用户输入，必要时先确保 agent 已加载；
    /// - `Message`：跨 agent 通信消息，需要区分 QueueOnly / TriggerTurn。
    fn send(&self, request: SendRequest) -> BoxFuture<'_, Result<DeliveryReceipt>> {
        Box::pin(async move {
            let SendRequest {
                caller,
                target,
                resume_config,
                input,
                mut start_options,
            } = request;

            // 先把 target 解析成确定的 ThreadId。
            let target = self.resolve_target(caller, &target)?;

            // metadata 用于回执中描述接收方；submission_id 标识本次提交。
            let (metadata, submission_id) = match input {
                AgentInput::UserInput(input) => {
                    let receiver = self.get_agent_metadata(target);

                    // 若接收方已有元数据，说明它可能处于冷恢复/未加载状态，
                    // 需要先确保以 V2 方式加载后再投递。
                    // `_residency_pin` 是一个驻留守卫：持有期间防止 agent 被驱逐，
                    // 这里只在本分支作用域内持有，确保发送完成前 agent 不被回收。
                    let _residency_pin = if receiver.is_some() {
                        self.ensure_v2_agent_loaded(resume_config, target, /*parent*/ None)
                            .await?
                    } else {
                        None
                    };

                    let submission_id = self.send_input(target, input, start_options).await?;
                    (receiver.unwrap_or_default(), submission_id)
                }
                AgentInput::Message {
                    message,
                    mode,
                    source_tool_call_id,
                } => {
                    // 确保接收方和调用方都已在注册表中已知（拿得到 agent_path）。
                    let receiver = self.runtime.ensure_agent_known(target)?;
                    let author = self
                        .runtime
                        .ensure_agent_known(caller)?
                        .agent_path
                        .unwrap_or_else(AgentPath::root);

                    // 业务约束：TriggerTurn 模式的 follow-up 任务不能发给根 agent。
                    if mode == MessageDeliveryMode::TriggerTurn
                        && receiver.agent_path.as_ref().is_some_and(AgentPath::is_root)
                    {
                        return Err(CodexErr::UnsupportedOperation(
                            "Follow-up tasks can't target the root agent".to_string(),
                        ));
                    }

                    // 接收方必须有 agent_path，否则无法构造通信消息。
                    let receiver_path = receiver.agent_path.clone().ok_or_else(|| {
                        CodexErr::UnsupportedOperation(
                            "target agent is missing an agent_path".to_string(),
                        )
                    })?;

                    // 冷恢复的子 agent 收到任何消息都会惰性重新加载；
                    // 只有“被本地驱逐”的接收方可以在不加载的情况下保留邮件。
                    // 已加载的接收方直接进入投递流程，投递时会在获取驻留锁时
                    // 拒绝与正在进行的驱逐竞争的发送。
                    //
                    // 判断是否需要在发送前加载：
                    // 1. TriggerTurn 模式必须加载（要真正触发一轮执行）；
                    // 2. 或者目标线程当前不可获取，且它不在“已驱逐环境”记录中
                    //    （即属于冷恢复而非本地驱逐）。
                    let _residency_pin = if mode == MessageDeliveryMode::TriggerTurn
                        || (self.runtime.upgrade()?.get_thread(target).await.is_err()
                            && self.runtime.registry.evicted_environments(target).is_none())
                    {
                        self.ensure_v2_agent_loaded(resume_config, target, /*parent*/ None)
                            .await?
                    } else {
                        None
                    };

                    // 构造跨 agent 通信消息体。
                    let communication = message.into_communication(author, receiver_path, mode);

                    // 根据投递模式确定通信类型，并调整启动选项：
                    // - QueueOnly：只排队，不关联父 turn，类型为普通 Message；
                    // - TriggerTurn：触发一轮新 turn，类型为 Followup。
                    let kind = match mode {
                        MessageDeliveryMode::QueueOnly => {
                            start_options.parent_turn_id = None;
                            AgentCommunicationKind::Message
                        }
                        MessageDeliveryMode::TriggerTurn => AgentCommunicationKind::Followup,
                    };

                    let submission_id = self
                        .send_inter_agent_communication(
                            target,
                            communication,
                            AgentCommunicationContext {
                                kind,
                                sender_thread_id: caller,
                                source_tool_call_id,
                            },
                            start_options,
                        )
                        .await?;

                    (receiver, submission_id)
                }
            };

            // 返回投递回执：目标线程、接收方元数据、提交 ID。
            Ok(DeliveryReceipt {
                thread_id: target,
                metadata,
                submission_id,
            })
        })
    }

    /// 取走指定 agent 的邮箱中的所有待处理消息（全部取出，过滤器恒为 true）。
    fn take_mailbox(&self, agent: ThreadId) -> Vec<crate::PendingAgentMessage> {
        self.runtime.mailboxes.take(agent, |_| true)
    }

    /// 订阅指定 agent 邮箱的“是否有新消息”通知通道。
    fn watch_mailbox(&self, agent: ThreadId) -> tokio::sync::watch::Receiver<bool> {
        self.runtime.mailboxes.watch(agent)
    }

    /// 确保某个子 agent 已经加载。
    ///
    /// 这里先从父线程的会话配置中取出配置快照，再以该配置加载子 agent，
    /// 保证子 agent 的配置与父会话一致。
    fn ensure_child_loaded(&self, parent: ThreadId, child: ThreadId) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            let parent = self.runtime.upgrade()?.get_thread(parent).await?;
            let config = parent.session.get_config().await.as_ref().clone();
            self.ensure_v2_agent_loaded(config, child, Some(parent))
                .await
                .map(drop) // 只关心加载是否成功，丢弃返回的守卫
        })
    }

    /// 中断目标 agent 的执行。
    ///
    /// 行为随多 agent 协议版本不同：
    /// - Disabled/V1：先获取快照，再发送 `Op::Interrupt`，返回中断前的快照；
    /// - V2：走专门的 `interrupt_spawned_agent` 路径（处理 spawn 出来的 agent）。
    fn interrupt(
        &self,
        caller: ThreadId,
        target: AgentTarget,
        version: MultiAgentVersion,
    ) -> BoxFuture<'_, Result<AgentInfo>> {
        Box::pin(async move {
            let target = self.resolve_target(caller, &target)?;
            match version {
                MultiAgentVersion::Disabled | MultiAgentVersion::V1 => {
                    let snapshot = self.inspect_agent(target).await?;
                    self.interrupt_agent(target, Op::Interrupt).await?;
                    Ok(snapshot)
                }
                MultiAgentVersion::V2 => self.interrupt_spawned_agent(caller, target).await,
            }
        })
    }

    /// 列出可见的 agent 列表，可按路径前缀过滤。
    ///
    /// 先注册 caller/parent 的会话根关系，再委托给 `list_agents`。
    fn list<'a>(
        &'a self,
        caller: ThreadId,
        parent: Option<ThreadId>,
        source: &'a SessionSource,
        path_prefix: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Vec<LiveAgent>>> {
        Box::pin(async move {
            self.runtime.register_session_root(caller, parent);
            self.list_agents(source, path_prefix).await
        })
    }

    /// 返回某个父 agent 的直接子 agent 路径列表。
    ///
    /// 结果包含两部分来源：
    /// 1. 注册表中所有 live agent 的路径，筛选出以 `parent_path/` 开头
    ///    且剩余部分不再含 `/` 的（即直接子级）；
    /// 2. 当前已打开线程的 spawn 子级（从 open thread 的 spawn children 读取）。
    ///
    /// 排序规则：先按字母序排序；再按“是否已加载”稳定排序，
    /// 使已加载的子 agent 排在前面（同组内仍保持字母序）。
    fn child_agent_paths(&self, parent: ThreadId) -> BoxFuture<'_, Vec<AgentPath>> {
        Box::pin(async move {
            // 父 agent 必须已有 agent_path，否则无法判断子级前缀。
            let Some(parent_path) = self
                .runtime
                .registry
                .agent_metadata_for_thread(parent)
                .and_then(|metadata| metadata.agent_path)
            else {
                return Vec::new();
            };

            // 直接子级路径前缀形如 "parent/".
            let parent_prefix = format!("{parent_path}/");

            // 来源 1：注册表中的 live agents。
            let mut agent_paths = self
                .runtime
                .registry
                .live_agents()
                .into_iter()
                .filter_map(|metadata| metadata.agent_path)
                .filter(|path| {
                    path.as_str()
                        .strip_prefix(&parent_prefix)
                        .is_some_and(|name| !name.contains('/'))
                })
                .collect::<Vec<_>>();

            // 来源 2：已打开线程的 spawn 子级路径集合（用于判断是否已加载）。
            let loaded_paths = self
                .runtime
                .open_thread_spawn_children(parent)
                .await
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(_, metadata)| metadata.agent_path)
                .collect::<HashSet<_>>();

            agent_paths.sort();

            // 稳定排序：已加载的排在前面，组内保持前面的字母序。
            agent_paths.sort_by_key(|path| !loaded_paths.contains(path));
            agent_paths
        })
    }

    /// 检查当前是否还有执行容量来接纳一轮 turn（准入检查）。
    fn check_turn_admission(
        &self,
        version: MultiAgentVersion,
        source: &SessionSource,
    ) -> Result<()> {
        self.ensure_execution_capacity(version, source)
    }

    /// 尝试为准入的 turn 获取执行守卫（ExecutionGuard）。
    /// 返回 `Some` 表示获得执行许可，守卫释放时结束占用。
    fn admit_turn(
        &self,
        version: MultiAgentVersion,
        source: &SessionSource,
    ) -> Option<AgentExecutionGuard> {
        self.execution_guard(version, source)
    }

    /// 记录 token 用量和 hook 单位消耗，用于 rollout 预算统计。
    fn record_usage(
        &self,
        usage: Option<TokenUsage>,
        hook_units: f64,
    ) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move { self.record_rollout_budget_usage(usage.as_ref(), hook_units) })
    }

    /// 一轮 turn 结束后的回调：根据结束结果通知父 agent。
    fn turn_finished<'a>(
        &'a self,
        outcome: AgentTurnOutcome,
        trace: &'a ThreadTraceContext,
    ) -> BoxFuture<'a, ()> {
        Box::pin(self.notify_parent_of_terminal_turn(outcome, trace))
    }

    /// 返回根 agent 当前使用的 service tier（服务层级）。
    fn service_tier(&self) -> Option<String> {
        self.root_service_tier()
    }

    /// 将配置更新向下传播到相关 agent。
    /// 目前只有 ServiceTier 一种更新，直接设置根 agent 的 service tier。
    fn propagate_config_update(&self, update: AgentConfigUpdate) {
        match update {
            AgentConfigUpdate::ServiceTier(tier) => self.set_root_service_tier(tier),
        }
    }

    /// 获取某个 agent 的 guardian 包（根用户授权快照）。
    fn get_guardian_package(&self, agent: ThreadId) -> BoxFuture<'_, Option<GuardianRootSnapshot>> {
        Box::pin(self.root_user_authorization(agent))
    }

    /// 查询某个 agent 在指定窗口下是否有待发送的预算提醒。
    ///
    /// 显式写 `LocalAgentControl::` 是为了调用与 trait 方法同名的
    /// 固有方法，避免递归调用自身。
    fn pending_budget_reminder<'a>(
        &'a self,
        agent: ThreadId,
        window: &'a str,
    ) -> BoxFuture<'a, Option<RolloutBudgetReminder>> {
        Box::pin(async move { LocalAgentControl::pending_budget_reminder(self, agent, window) })
    }

    /// 标记某条预算提醒已在指定窗口投递，避免重复提醒。
    fn mark_budget_reminder_delivered<'a>(
        &'a self,
        agent: ThreadId,
        window: &'a str,
        reminder: RolloutBudgetReminder,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            LocalAgentControl::mark_budget_reminder_delivered(self, agent, window, reminder);
        })
    }
}