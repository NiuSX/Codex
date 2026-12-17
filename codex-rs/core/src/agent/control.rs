//! 本地代理控制器的模块根：`LocalAgentControl` 门面、代理间通信投递与派生辅助。

use crate::TurnInputRequest;                           // 回合输入请求（user_input / on_start 等）
use crate::TurnInputSubmission;                        // 回合输入提交结果（Started/Accepted/Steered/NotSubmitted）
use crate::TurnStartOptions;                           // 回合启动选项
use crate::agent::AgentStatus;                         // agent 状态
use crate::agent::role::DEFAULT_ROLE_NAME;             // 默认角色名
use crate::agent::role::resolve_role_config;           // 解析角色配置
use crate::agent::status::is_final;                    // 判断状态是否为终态
use crate::agent::types::AgentMetadata;                // agent 元数据
use crate::agent::types::LiveAgent;                    // 存活的 agent
use crate::agent_communication::AgentCommunicationContext; // 代理通信上下文（kind + sender）
use crate::agent_communication::AgentCommunicationKind; // 代理通信种类（Result / CompletionWatcher 等）
use crate::agent_communication::MessageDelivery;       // 消息投递（发布与生命周期贡献者）
use crate::config::Config;                             // 配置
use crate::config::RolloutBudgetConfig;                // rollout 预算配置
use crate::context::ContextualUserFragment;            // 上下文用户片段
use crate::context::SubagentNotification;              // 子代理通知片段
use crate::environment_selection::TurnEnvironmentSnapshot; // 回合环境快照
use crate::session_prefix::format_inter_agent_completion_message; // 格式化代理间完成消息
use crate::thread_manager::ResumeThreadWithHistoryOptions; // 带历史恢复线程的选项
use crate::thread_manager::ThreadIdGenerator;          // 线程 ID 生成器
use crate::thread_manager::ThreadManagerState;         // 线程管理器状态
use crate::thread_manager::default_thread_id_generator; // 默认线程 ID 生成器
use crate::turn_timing::now_unix_timestamp_ms;         // 当前 Unix 时间戳（毫秒）
use codex_history::InitialHistory;                     // 初始历史
use codex_history::ResumedHistory;                     // 恢复的历史
use codex_protocol::AgentPath;                         // agent 路径
use codex_protocol::SessionId;                         // 会话 ID
use codex_protocol::ThreadId;                          // 线程 ID
use codex_protocol::error::CodexErr;                   // Core 统一错误
use codex_protocol::error::CodexErrorDetails;          // 错误详情（用于细分错误）
use codex_protocol::error::Result as CodexResult;      // 结果别名
use codex_protocol::items::SubAgentActivityItem;       // 子代理活动项
use codex_protocol::items::TurnItem;                   // 回合项
use codex_protocol::models::ContentItemMetadata;       // 内容项元数据（工具命名空间等）
use codex_protocol::models::ContentItemNamespace;      // 内容项命名空间
use codex_protocol::protocol::Event;                   // 事件
use codex_protocol::protocol::EventMsg;                // 事件消息
use codex_protocol::protocol::HasLegacyEvent;          // 可生成旧版事件的 trait
use codex_protocol::protocol::InterAgentCommunication; // 代理间通信
use codex_protocol::protocol::ItemCompletedEvent;      // 项完成事件
use codex_protocol::protocol::ItemStartedEvent;        // 项开始事件
use codex_protocol::protocol::MultiAgentVersion;       // 多 agent 版本
use codex_protocol::protocol::Op;                      // 操作（Op）
use codex_protocol::protocol::SessionSource;           // 会话来源
use codex_protocol::protocol::SubAgentSource;          // 子代理来源（ThreadSpawn 等）
use codex_protocol::protocol::ThreadHistoryMode;       // 线程历史模式
use codex_protocol::protocol::ThreadSource;            // 线程来源
use codex_protocol::user_input::UserInput;             // 用户输入项
use codex_thread_store::ReadThreadParams;              // 读取线程参数
use codex_user_input::ResolvedUserInput;               // 已解析的用户输入
use futures::StreamExt;                                 // 流扩展（用于 updates.next()）
use std::collections::VecDeque;                        // 双端队列
use std::sync::Arc;                                    // 原子引用计数
use std::sync::Weak;                                   // 弱引用
use tracing::Instrument;                               // tracing 的 Instrument（附加 span）
use tracing::warn;                                     // 警告日志宏
use uuid::Uuid;                                        // UUID 生成

// 从子模块按可见性重导出（部分 crate 内、部分 agent 模块内可见）。
pub(crate) use self::runtime::AgentControlInit;       // agent 控制初始化（Provided 等）
pub(crate) use self::runtime::AgentTreeMembership;    // agent 树成员关系
pub(crate) use self::runtime::AgentTreeShutdownState; // agent 树关闭状态
pub(crate) use self::runtime::AgentTreeTeardownGuard; // agent 树拆卸守卫
pub(crate) use self::runtime::LocalAgentRuntime;      // 本地 agent 运行时
pub(crate) use self::watch::StatusSubscription;       // 状态订阅
pub(in crate::agent) use spawn::effective_spawn_config; // 计算生效 spawn 配置
pub(in crate::agent) use spawn::fresh_child_history_and_tools; // 新子代理历史与工具
pub(in crate::agent) use spawn::inherited_dynamic_tools; // 继承动态工具
pub(in crate::agent) use spawn_guard::PendingSpawn;   // 待完成的 spawn
pub(in crate::agent) use spawn_guard::SpawnOwner;     // spawn 所有者

// 子模块按职责拆分：api 对外接口、runtime 运行时状态、spawn 派生、residency 驻留与 mailbox 邮箱等。
mod api;                                               // 对外 API
mod budget;                                            // 预算相关
mod completion;                                        // 完成通知
mod delivery;                                          // 投递
mod execution;                                         // 执行
mod guardian_root_evidence;                            // Guardian 根证据
mod inspection;                                        // 检查（状态查询等）
mod interrupt;                                         // 中断
mod legacy;                                            // 旧版兼容
mod mailbox;                                           // 邮箱（淘汰线程的消息队列）
mod residency;                                         // 驻留（线程加载/淘汰）
pub use residency::ThreadEvictionOutcome;              // 线程淘汰结果（公开）
mod resume;                                            // 恢复
mod root_handoff;                                      // 根切换
mod runtime;                                           // 运行时状态
mod runtime_context;                                   // 运行时上下文
mod sender_context;                                    // 发送方上下文
mod service_tier;                                      // 服务层级
mod spawn;                                             // 派生（spawn）
mod spawn_guard;                                       // 派生守卫
mod spawn_telemetry;                                   // 派生遥测
mod target;                                            // 目标解析
mod user_authorization;                                // 用户授权
mod watch;                                             // 状态观察/订阅

pub use guardian_root_evidence::GuardianRootEvidence;  // Guardian 根证据（公开）

/// 本地 agent 树的每会话控制器句柄。
///
/// 句柄保留会话身份，并共享其所属树的 `LocalAgentRuntime`。
/// 本地启动在创建或恢复子代理时会保留该状态。
#[derive(Clone)]
pub(crate) struct LocalAgentControl {
    /// session_id 等于根线程的 ID。
    session_id: SessionId,
    /// 本地 agent 运行时（共享的树状态）。
    pub(crate) runtime: LocalAgentRuntime,
}

/// 为控制器提供默认实例：无父管理器、默认线程 ID 生成器、不配置预算。
impl Default for LocalAgentControl {
    fn default() -> Self {
        Self::new(
            Weak::default(),
            default_thread_id_generator(),
            /*rollout_budget*/ None,
        )
    }
}

/// 控制器的主体操作：投递输入、转发代理间通信、查询状态与列举存活代理。
impl LocalAgentControl {
    /// 构造一个新的 `LocalAgentControl`，可通过给定的管理器状态来 spawn 或向 agent 发送消息。
    pub(crate) fn new(
        manager: Weak<ThreadManagerState>,
        thread_id_generator: ThreadIdGenerator,
        rollout_budget: Option<RolloutBudgetConfig>,
    ) -> Self {
        Self {
            session_id: SessionId::default(),
            runtime: LocalAgentRuntime::new(manager, thread_id_generator, rollout_budget),
        }
    }

    /// 绑定会话 ID 与最大线程数，并初始化执行并发限制器。
    pub(crate) fn with_session_id(mut self, session_id: SessionId, max_threads: usize) -> Self {
        self.session_id = session_id;
        self.runtime.agent_execution_limiter.initialize(max_threads);
        self
    }

    /// 返回本控制器所属的会话 ID。
    pub(crate) fn session_id(&self) -> SessionId {
        self.session_id
    }

    /// 向已存在的 agent 线程发送富用户输入项。
    ///
    /// 流程：升级运行时 → 取线程 → 调用 `start_or_steer_resolved_turn` 提交用户输入：
    /// - `Started { turn_id }`：返回新回合 ID；
    /// - `Accepted`：不应出现（用户输入会返回回合结果），用 `unreachable!` 标注；
    /// - `Steered`：MAv1 向模型暴露一个不透明的 `submission_id`，
    ///   旧 `Op::UserInput` 路径每次 steer 返回新 ID，而 turn-input API 返回当前回合 ID；
    ///   为保持工具可见 ID 唯一，这里生成一个新 UUID（不向 Core 添加 submission receipt）；
    /// - `NotSubmitted`：转换为 `InvalidRequest`；
    /// - 其他错误：透传。
    /// 最后经 `handle_thread_request_result` 处理（内部死亡时清理）。
    pub(crate) async fn send_input(
        &self,
        agent_id: ThreadId,
        input: Vec<ResolvedUserInput>,
        start_options: TurnStartOptions,
    ) -> CodexResult<String> {
        // 升级运行时并取线程。
        let state = self.runtime.upgrade()?;
        let thread = state.get_thread(agent_id).await?;
        // 提交用户输入并映射结果。
        let result = match thread
            .start_or_steer_resolved_turn(
                TurnInputRequest::<ResolvedUserInput>::user_input(input).on_start(start_options),
            )
            .await
        {
            Ok(TurnInputSubmission::Started { turn_id, .. }) => Ok(turn_id),
            Ok(TurnInputSubmission::Accepted) => unreachable!("user input returns a turn outcome"),
            Ok(TurnInputSubmission::Steered { .. }) => {
                // MAv1 向模型暴露不透明的 submission_id。旧 Op::UserInput 路径每次 steer
                // 返回新 ID，而 turn-input API 返回活动回合 ID。为保持工具可见 ID 唯一，
                // 这里生成新的 UUID（不向 Core 添加 submission receipt）。
                Ok(Uuid::now_v7().to_string())
            }
            Ok(TurnInputSubmission::NotSubmitted { reason }) => Err(CodexErr::InvalidRequest(
                format!("turn input was not submitted: {reason:?}"),
            )),
            Err(err) => Err(err),
        };
        // 统一结果处理（含内部死亡清理）。
        self.handle_thread_request_result(agent_id, &state, result)
            .await
    }

    /// 向指定代理投递代理间通信；需要触发新一轮时先做执行容量校验。
    pub(crate) async fn send_inter_agent_communication(
        &self,
        agent_id: ThreadId,
        communication: InterAgentCommunication,
        agent_communication_context: AgentCommunicationContext,
        start_options: TurnStartOptions,
    ) -> CodexResult<String> {
        let state = self.runtime.upgrade()?;
        // 若通信需要触发回合，先校验执行容量。
        if communication.trigger_turn {
            let thread = state.get_thread(agent_id).await?;
            thread
                .ensure_execution_capacity_for_turn_start(self)
                .await?;
        }
        // 容量校验通过后提交通信。
        self.send_inter_agent_communication_after_capacity_check(
            agent_id,
            &state,
            communication,
            agent_communication_context,
            start_options,
        )
        .await
    }

    /// 为子代理活动项补发 ItemStarted 与 ItemCompleted 事件及对应的旧版事件。
    pub(crate) async fn emit_sub_agent_activity(
        &self,
        thread_id: ThreadId,
        turn_id: String,
        item: SubAgentActivityItem,
    ) -> CodexResult<()> {
        let state = self.runtime.upgrade()?;
        let thread = state.get_thread(thread_id).await?;
        // 记录开始时间戳并发送 ItemStarted。
        let started_at_ms = now_unix_timestamp_ms();
        let item = TurnItem::SubAgentActivity(item);
        thread
            .session
            .send_event_raw(Event {
                id: turn_id.clone(),
                msg: EventMsg::ItemStarted(ItemStartedEvent {
                    thread_id,
                    turn_id: turn_id.clone(),
                    item: item.clone(),
                    started_at_ms,
                }),
            })
            .await;
        // 记录完成时间戳并发送 ItemCompleted。
        let completed_at_ms = now_unix_timestamp_ms();
        let completed = ItemCompletedEvent {
            content_token_count: None,
            thread_id,
            turn_id: turn_id.clone(),
            item,
            started_at_ms: Some(started_at_ms),
            completed_at_ms,
        };
        thread
            .session
            .send_event_raw(Event {
                id: turn_id.clone(),
                msg: EventMsg::ItemCompleted(completed.clone()),
            })
            .await;
        // 为该完成事件补发旧版事件（不显示原始 agent 推理）。
        for legacy in completed.as_legacy_events(/*show_raw_agent_reasoning*/ false) {
            thread
                .session
                .send_event_raw(Event {
                    id: turn_id.clone(),
                    msg: legacy,
                })
                .await;
        }
        Ok(())
    }

    /// 容量校验通过后的通信提交入口，当前直接转交真正提交逻辑。
    async fn send_inter_agent_communication_after_capacity_check(
        &self,
        agent_id: ThreadId,
        state: &Arc<ThreadManagerState>,
        communication: InterAgentCommunication,
        context: AgentCommunicationContext,
        start_options: TurnStartOptions,
    ) -> CodexResult<String> {
        self.submit_inter_agent_communication(
            agent_id,
            state,
            communication,
            context,
            start_options,
        )
        .await
    }

    /// 在已加载线程或淘汰邮箱之间选择投递路径，并保持驻留锁到投递完成。
    ///
    /// 关键点：
    /// - 计算 `terminal_result`（通信种类是否为 Result）与 `publish` 闭包（消息投递 + 生命周期贡献者，
    ///   Result 时附带未确认结果跟踪）；
    /// - 读取线程表（`threads.read()`），尝试取得线程及其驻留读锁（Result 时需要驻留锁）；
    /// - 若“不触发回合”且（线程不存在，或 Result 但未取得驻留锁），则走淘汰邮箱路径：
    ///   非 Result 时先做启动准入，必要时确保 agent 已知，生成 submission_id，
    ///   将消息入队，发出通信发送事件并返回；
    /// - 否则取得线程（不存在则 `ThreadNotFound`），若没有驻留锁则 pin V2 驻留；
    /// - 构造投递并调用 `submit_loaded_agent_communication` 提交，其中通过
    ///   `send_pinned_op` 把操作与驻留锁、投递一并发送；
    /// - 最后经 `handle_thread_request_result` 处理结果。
    async fn submit_inter_agent_communication(
        &self,
        agent_id: ThreadId,
        state: &Arc<ThreadManagerState>,
        communication: InterAgentCommunication,
        context: AgentCommunicationContext,
        start_options: TurnStartOptions,
    ) -> CodexResult<String> {
        // 是否为终态结果通信。
        let terminal_result = context.kind == AgentCommunicationKind::Result;
        // 构造投递发布闭包（Result 时附带未确认结果跟踪）。
        let publish = || {
            MessageDelivery::publish(
                context.sender_thread_id,
                context.source_tool_call_id.clone(),
                state.extensions.message_lifecycle_contributors(),
                terminal_result.then_some(&self.runtime.unconfirmed_results),
            )
        };
        // 计算日志内容（不记录原始敏感内容）。
        let log_content = crate::agent_communication::send_log_content(&communication);
        let (thread, guard) = {
            // 在 reload 被隔离（fenced）期间，选择已加载的提交队列或淘汰邮箱。
            let threads = state.threads.read().await;
            let thread = threads.get(&agent_id);
            // Result 通信需要驻留读锁；尝试获取。
            let guard = thread
                .filter(|_| terminal_result)
                .and_then(|thread| Arc::clone(&thread.residency_gate).try_read_owned().ok());
            if !communication.trigger_turn
                && (thread.is_none() || (terminal_result && guard.is_none()))
            {
                // 正在上报结果的子代理在发布结果前已持有成员关系。
                let _membership = (!terminal_result)
                    .then(|| self.runtime.admit_start())
                    .transpose()?;
                if thread.is_none() {
                    self.runtime.ensure_agent_known(agent_id)?;
                }
                let submission_id = Uuid::now_v7().to_string();
                // 将消息入队到淘汰邮箱。
                self.runtime.mailboxes.enqueue(
                    agent_id,
                    Some(submission_id.clone()),
                    vec![crate::PendingAgentMessage::new(communication, publish())],
                )?;
                drop(threads);
                // 发出通信发送事件并返回。
                crate::agent_communication::emit_agent_communication_send(
                    &submission_id,
                    &context,
                    log_content.as_deref(),
                    agent_id,
                );
                return Ok(submission_id);
            }
            (
                thread.cloned().ok_or(CodexErr::ThreadNotFound(agent_id))?,
                guard,
            )
        };
        // 若无驻留锁：Result 分支已 touch V2 收件方，否则 pin V2 驻留。
        let guard = match guard {
            Some(guard) => {
                self.runtime.touch_v2_recipient(&thread);
                Some(guard)
            }
            None => self.runtime.pin_v2_residency(&thread).await?,
        };
        // 构造投递闭包。
        let delivery = publish();
        // 提交到已加载的 agent 通信路径。
        let result = submit_loaded_agent_communication(
            agent_id,
            communication,
            context,
            log_content.as_deref(),
            start_options,
            |op, parent_turn_id, root_turn_id| {
                state.send_pinned_op(&thread, op, parent_turn_id, root_turn_id, guard, delivery)
            },
        )
        .await;
        // 统一结果处理。
        self.handle_thread_request_result(agent_id, state, result)
            .await
    }

    /// 中断已存在 agent 线程的当前任务。
    pub(crate) async fn interrupt_agent(&self, agent_id: ThreadId, op: Op) -> CodexResult<String> {
        let state = self.runtime.upgrade()?;
        self.handle_thread_request_result(
            agent_id,
            &state,
            state
                .send_op(
                    agent_id, op, /*parent_turn_id*/ None, /*root_turn_id*/ None,
                    /*message_delivery*/ None,
                )
                .await,
        )
        .await
    }

    /// 代理内部死亡时清理线程、驻留与派生登记，然后返回原始结果。
    async fn handle_thread_request_result(
        &self,
        agent_id: ThreadId,
        state: &Arc<ThreadManagerState>,
        result: CodexResult<String>,
    ) -> CodexResult<String> {
        // 若错误为 InternalAgentDied：移除线程、忘记 V2 驻留、释放已派生线程登记。
        if result
            .as_ref()
            .is_err_and(|err| matches!(err.details(), CodexErrorDetails::InternalAgentDied))
        {
            let _ = state.remove_thread(&agent_id).await;
            self.forget_v2_residency(agent_id);
            self.runtime.registry.release_spawned_thread(agent_id);
        }
        result
    }

    /// 获取 `agent_id` 的最后已知状态；不可用时返回 `NotFound`。
    pub(crate) async fn get_status(&self, agent_id: ThreadId) -> AgentStatus {
        // 运行时升级失败视为无 agent。
        let Ok(state) = self.runtime.upgrade() else {
            // 升级失败时无可用 agent。
            return AgentStatus::NotFound;
        };
        let Ok(thread) = state.get_thread(agent_id).await else {
            return AgentStatus::NotFound;
        };
        thread.agent_status().await
    }

    /// 从注册表读取代理元数据，不加载运行时。
    pub(crate) fn get_agent_metadata(&self, agent_id: ThreadId) -> Option<AgentMetadata> {
        self.runtime.registry.agent_metadata_for_thread(agent_id)
    }

    /// 按路径前缀列举存活代理，根代理排在最前。
    ///
    /// 流程：
    /// 1. 解析路径前缀（相对于调用方当前路径，默认根路径）；
    /// 2. 从注册表取存活 agent 并按（路径、ID）排序；
    /// 3. 若前缀匹配根，则把根线程放在最前（含其状态）；
    /// 4. 遍历存活 agent，过滤不匹配前缀的，取线程与状态后加入结果。
    pub(crate) async fn list_agents(
        &self,
        current_session_source: &SessionSource,
        path_prefix: Option<&str>,
    ) -> CodexResult<Vec<LiveAgent>> {
        let state = self.runtime.upgrade()?;
        // 解析路径前缀（相对于调用方路径，默认根）。
        let resolved_prefix = path_prefix
            .map(|prefix| {
                current_session_source
                    .get_agent_path()
                    .unwrap_or_else(AgentPath::root)
                    .resolve(prefix)
                    .map_err(CodexErr::UnsupportedOperation)
            })
            .transpose()?;

        // 取得存活 agent 并按路径、ID 排序。
        let mut live_agents = self.runtime.registry.live_agents();
        live_agents.sort_by(|left, right| {
            left.agent_path
                .as_deref()
                .unwrap_or_default()
                .cmp(right.agent_path.as_deref().unwrap_or_default())
                .then_with(|| {
                    left.agent_id
                        .map(|id| id.to_string())
                        .unwrap_or_default()
                        .cmp(&right.agent_id.map(|id| id.to_string()).unwrap_or_default())
                })
        });

        let root_path = AgentPath::root();
        let mut agents = Vec::with_capacity(live_agents.len().saturating_add(1));
        // 若前缀匹配根，则先加入根线程。
        if resolved_prefix
            .as_ref()
            .is_none_or(|prefix| agent_matches_prefix(Some(&root_path), prefix))
            && let Some(root_thread_id) = self.runtime.registry.agent_id_for_path(&root_path)
            && let Ok(root_thread) = state.get_thread(root_thread_id).await
        {
            agents.push(LiveAgent {
                thread_id: root_thread_id,
                metadata: AgentMetadata {
                    agent_id: Some(root_thread_id),
                    agent_path: Some(root_path),
                    ..Default::default()
                },
                status: root_thread.agent_status().await,
            });
        }

        // 遍历存活 agent，过滤前缀并加入结果。
        for metadata in live_agents {
            let Some(thread_id) = metadata.agent_id else {
                continue;
            };
            if resolved_prefix
                .as_ref()
                .is_some_and(|prefix| !agent_matches_prefix(metadata.agent_path.as_ref(), prefix))
            {
                continue;
            }

            let Ok(thread) = state.get_thread(thread_id).await else {
                continue;
            };
            agents.push(LiveAgent {
                thread_id,
                metadata,
                status: thread.agent_status().await,
            });
        }

        Ok(agents)
    }

    /// 为从另一线程 spawn 的子代理启动一个分离的观察器（watcher）。
    ///
    /// 仅对 `SubAgentSource::ThreadSpawn` 启用（此时存在父线程且可接收完成通知）。
    ///
    /// 流程：
    /// 1. 启动准入并转为拆卸守卫（teardown guard），以便任务结束时清理；
    /// 2. 订阅子代理状态更新，直到终态或树关闭（优先检查 shutdown）；
    /// 3. 若状态非终态，或为 `Shutdown` 且树正在关闭（视为生命周期交接而非结果），则返回；
    /// 4. 若子代理使用 V2 且存在路径：格式化代理间完成消息，
    ///    构造不触发回合的 `InterAgentCommunication` 并以 CompletionWatcher 类型发送给父线程；
    /// 5. 否则：按父线程的多 agent 版本确定命名空间，向父线程注入
    ///    `SubagentNotification` 片段（不触发回合）。
    fn maybe_start_completion_watcher(
        &self,
        child_thread_id: ThreadId,
        session_source: Option<SessionSource>,
        child_reference: String,
        child_agent_path: Option<AgentPath>,
    ) {
        // 仅 ThreadSpawn 来源需要完成观察器。
        let Some(SessionSource::SubAgent(SubAgentSource::ThreadSpawn {
            parent_thread_id, ..
        })) = session_source
        else {
            return;
        };
        let Ok(membership) = self.runtime.admit_start() else {
            return;
        };
        // 转为拆卸守卫（任务结束时 complete 清理）。
        let teardown = membership.into_teardown_guard("completion_watcher", Some(child_thread_id));
        let control = self.clone();
        let watcher = async move {
            // 订阅状态更新，等待终态或关闭。
            let status = match control.subscribe_status(child_thread_id).await {
                Ok(mut updates) => {
                    let mut final_status = None;
                    while let Some(Ok(snapshot)) = tokio::select! {
                        // 优先检查树关闭：关闭时直接返回。
                        biased;
                        _ = control.runtime.shutdown.cancelled() => return,
                        update = updates.next() => update,
                    } {
                        // 状态为终态时记录并跳出。
                        if let Some(status) = snapshot.status()
                            && is_final(status)
                        {
                            final_status = Some(status.clone());
                            break;
                        }
                    }
                    match final_status {
                        Some(status) => status,
                        None => control.get_status(child_thread_id).await,
                    }
                }
                // 订阅失败时回退查询当前状态。
                Err(_) => control.get_status(child_thread_id).await,
            };
            // 树关闭是生命周期交接，而非父代理的子代理结果。
            if !is_final(&status)
                || (matches!(&status, AgentStatus::Shutdown)
                    && control.runtime.shutdown.is_cancelled())
            {
                return;
            }

            let Ok(state) = control.runtime.upgrade() else {
                return;
            };
            let child_thread = state.get_thread(child_thread_id).await.ok();
            // 默认视为 V2（子线程不可用时）。
            let child_uses_multi_agent_v2 = match child_thread.as_ref() {
                Some(child_thread) => {
                    child_thread.multi_agent_version() == Some(MultiAgentVersion::V2)
                }
                None => true,
            };
            // V2 且存在路径：经代理间完成消息发送给父线程。
            if child_agent_path.is_some() && child_uses_multi_agent_v2 {
                let Some(child_agent_path) = child_agent_path.clone() else {
                    return;
                };
                // 从子路径推导父路径（取最后一个 '/' 之前的部分）。
                let Some(parent_agent_path) = child_agent_path
                    .as_str()
                    .rsplit_once('/')
                    .and_then(|(parent, _)| AgentPath::try_from(parent).ok())
                else {
                    return;
                };
                // 格式化完成消息（无则返回）。
                let Some(message) = format_inter_agent_completion_message(
                    parent_agent_path.clone(),
                    child_agent_path.clone(),
                    &status,
                ) else {
                    return;
                };
                // 构造不触发回合的代理间通信。
                let communication = InterAgentCommunication::new(
                    child_agent_path,
                    parent_agent_path,
                    Vec::new(),
                    message,
                    /*trigger_turn*/ false,
                );
                let context = AgentCommunicationContext::new(
                    AgentCommunicationKind::CompletionWatcher,
                    child_thread_id,
                );
                // 发送给父线程（忽略错误）。
                let _ = control
                    .send_inter_agent_communication(
                        parent_thread_id,
                        communication,
                        context,
                        TurnStartOptions::default(),
                    )
                    .await;
                return;
            }
            // 非 V2 路径：向父线程注入子代理通知片段。
            let Ok(parent_thread) = state.get_thread(parent_thread_id).await else {
                return;
            };
            let config = parent_thread.config().await;
            // 按父线程多 agent 版本确定内容项命名空间。
            let namespace = match parent_thread
                .multi_agent_version()
                .unwrap_or_else(|| config.multi_agent_version_from_features())
            {
                MultiAgentVersion::Disabled => None,
                MultiAgentVersion::V1 => Some(ContentItemNamespace::MultiAgentV1),
                MultiAgentVersion::V2 => Some(
                    config
                        .multi_agent_v2
                        .tool_namespace
                        .clone()
                        .map(ContentItemNamespace::from)
                        .unwrap_or(ContentItemNamespace::Functions),
                ),
            };
            // 注入子代理通知片段（不触发回合）。
            parent_thread
                .inject_fragment_without_turn(
                    SubagentNotification::new(child_reference.as_str(), status)
                        .with_metadata(ContentItemMetadata::tool(namespace)),
                )
                .await;
        };
        // 启动观察器任务，结束后 complete 拆卸守卫。
        tokio::spawn(async move {
            watcher.await;
            teardown.complete();
        });
    }

    /// 在派生预留中占用代理路径与昵称，生成代理元数据。
    fn prepare_agent_metadata(
        &self,
        reservation: &mut crate::agent::registry::SpawnReservation,
        config: &Config,
        agent_path: Option<AgentPath>,
        agent_role: Option<String>,
        preferred_agent_nickname: Option<String>,
    ) -> CodexResult<AgentMetadata> {
        // 预留代理路径（若提供）。
        if let Some(agent_path) = agent_path.as_ref() {
            reservation.reserve_agent_path(agent_path)?;
        }
        // 生成候选昵称并按偏好预留。
        let candidate_names = spawn::agent_nickname_candidates(config, agent_role.as_deref());
        let candidate_name_refs: Vec<&str> = candidate_names.iter().map(String::as_str).collect();
        let agent_nickname = Some(reservation.reserve_agent_nickname_with_preference(
            &candidate_name_refs,
            preferred_agent_nickname.as_deref(),
        )?);
        Ok(AgentMetadata {
            agent_id: None,
            agent_path,
            agent_nickname,
            agent_role,
        })
    }

    /// 组装子代理的会话来源与元数据；深度为 1 时登记根线程。
    #[allow(clippy::too_many_arguments)]
    fn prepare_thread_spawn(
        &self,
        reservation: &mut crate::agent::registry::SpawnReservation,
        config: &Config,
        parent_thread_id: ThreadId,
        depth: i32,
        agent_path: Option<AgentPath>,
        agent_role: Option<String>,
        preferred_agent_nickname: Option<String>,
    ) -> CodexResult<(SessionSource, AgentMetadata)> {
        // 深度为 1 时登记根线程。
        if depth == 1 {
            self.runtime.registry.register_root_thread(parent_thread_id);
        }
        // 准备代理元数据。
        let agent_metadata = self.prepare_agent_metadata(
            reservation,
            config,
            agent_path,
            agent_role,
            preferred_agent_nickname,
        )?;
        // 构造 ThreadSpawn 来源的会话来源。
        let session_source = SessionSource::SubAgent(SubAgentSource::ThreadSpawn {
            parent_thread_id,
            depth,
            agent_path: agent_metadata.agent_path.clone(),
            agent_nickname: agent_metadata.agent_nickname.clone(),
            agent_role: agent_metadata.agent_role.clone(),
        });
        Ok((session_source, agent_metadata))
    }

    /// 从父线程继承环境快照；没有父线程时返回空。
    async fn inherited_environments_for_source(
        &self,
        state: &Arc<ThreadManagerState>,
        session_source: Option<&SessionSource>,
    ) -> Option<TurnEnvironmentSnapshot> {
        let parent_thread_id = session_source?.parent_thread_id()?;
        let parent_thread = state.get_thread(parent_thread_id).await.ok()?;
        Some(parent_thread.session.inherited_environment_snapshot().await)
    }

    /// 发布后返回 true；来源或配置跳过时返回 false。
    ///
    /// 仅对非 ephemeral、有父线程且存在 agent 图存储时，写入 thread-spawn 边。
    /// 写入失败记录警告并返回 Fatal 错误。
    async fn persist_thread_spawn_edge_for_source(
        &self,
        ephemeral: bool,
        child_thread_id: ThreadId,
        session_source: Option<&SessionSource>,
    ) -> CodexResult<bool> {
        // 无父线程则跳过。
        let Some(parent_thread_id) = session_source.and_then(SessionSource::parent_thread_id)
        else {
            return Ok(false);
        };
        // ephemeral 线程不持久化。
        if ephemeral {
            return Ok(false);
        }
        let state = self.runtime.upgrade()?;
        // 无 agent 图存储则跳过。
        let Some(agent_graph_store) = state.agent_graph_store() else {
            return Ok(false);
        };
        // 创建 span 并执行 upsert。
        let span = tracing::info_span!("agent.spawn.upsert_thread_spawn_edge").or_current();
        let upsert = span.in_scope(|| {
            agent_graph_store.upsert_thread_spawn_edge(
                parent_thread_id,
                child_thread_id,
                codex_agent_graph_store::ThreadSpawnEdgeStatus::Open,
            )
        });
        if let Err(err) = upsert.instrument(span).await {
            warn!("failed to persist thread-spawn edge: {err}");
            return Err(CodexErr::Fatal(
                "failed to persist spawned agent relationship".to_string(),
            ));
        }
        Ok(true)
    }
}

/// 按会话来源定位父线程，再继承其执行策略。
async fn inherited_exec_policy_for_source(
    state: &ThreadManagerState,
    session_source: Option<&SessionSource>,
    child_config: &Config,
) -> Option<Arc<crate::exec_policy::ExecPolicyManager>> {
    let parent_thread_id = session_source?.parent_thread_id()?;
    let parent_thread = state.get_thread(parent_thread_id).await.ok()?;
    inherited_exec_policy_for_parent(&parent_thread, child_config).await
}

/// 父子共用执行策略时返回父策略的共享引用，否则返回空。
pub(in crate::agent) async fn inherited_exec_policy_for_parent(
    parent_thread: &crate::CodexThread,
    child_config: &Config,
) -> Option<Arc<crate::exec_policy::ExecPolicyManager>> {
    let parent_config = parent_thread.session.get_config().await;
    // 若不共用父执行策略，返回空。
    if !crate::exec_policy::child_uses_parent_exec_policy(&parent_config, child_config) {
        return None;
    }

    Some(Arc::clone(&parent_thread.session.services.exec_policy))
}

/// 判断代理路径是否等于给定前缀或位于其子树下。
fn agent_matches_prefix(agent_path: Option<&AgentPath>, prefix: &AgentPath) -> bool {
    // 根前缀匹配一切。
    if prefix.is_root() {
        return true;
    }

    agent_path.is_some_and(|agent_path| {
        agent_path == prefix
            || agent_path
                .as_str()
                .strip_prefix(prefix.as_str())
                .is_some_and(|suffix| suffix.starts_with('/'))
    })
}

/// 把用户输入渲染成简短文本预览，图片与音频等以占位符表示。
pub(crate) fn render_input_preview(input: &[UserInput]) -> String {
    input
        .iter()
        .map(|item| match item {
            UserInput::Text { text, .. } => text.clone(),
            UserInput::Image { .. } => "[image]".to_string(),
            UserInput::LocalImage { path, .. } => {
                format!("[local_image:{}]", path.display())
            }
            UserInput::Audio { .. } => "[audio]".to_string(),
            UserInput::LocalAudio { path } => {
                format!("[local_audio:{}]", path.display())
            }
            UserInput::Skill { name, path, .. } => {
                format!("[skill:${name}]({})", path.display())
            }
            UserInput::Mention { name, path, .. } => format!("[mention:${name}]({path})"),
            _ => "[input]".to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 取线程派生来源中的深度；非派生来源返回空。
fn thread_spawn_depth(session_source: &SessionSource) -> Option<i32> {
    match session_source {
        SessionSource::SubAgent(SubAgentSource::ThreadSpawn { depth, .. }) => Some(*depth),
        _ => None,
    }
}

/// 共享已加载收件方的提交流程，同时由调用方保留驻留与失败处理。
async fn submit_loaded_agent_communication<F>(
    agent_id: ThreadId,
    communication: InterAgentCommunication,
    context: AgentCommunicationContext,
    log_content: Option<&str>,
    start_options: TurnStartOptions,
    submit: impl FnOnce(Op, Option<String>, Option<String>) -> F,
) -> CodexResult<String>
where
    F: std::future::Future<Output = CodexResult<String>>,
{
    // 仅触发回合时携带 parent/root turn id。
    let (parent_turn_id, root_turn_id) = if communication.trigger_turn {
        (
            start_options.parent_turn_id.clone(),
            start_options.root_turn_id.clone(),
        )
    } else {
        (None, None)
    };
    // 通过 submit 闭包提交操作。
    let submission_id = submit(
        Op::InterAgentCommunication {
            communication,
            start_options,
        },
        parent_turn_id,
        root_turn_id,
    )
    .await?;
    // 发出通信发送事件。
    crate::agent_communication::emit_agent_communication_send(
        &submission_id,
        &context,
        log_content,
        agent_id,
    );
    Ok(submission_id)
}
#[cfg(test)]
#[path = "control_tests.rs"]                         // 测试模块位于同目录的 control_tests.rs
mod tests;