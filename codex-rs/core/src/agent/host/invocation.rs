//! 将宿主子代理（host child）的准备与启动绑定到一次存活的工具调用（tool invocation）上。

use super::spawn::create_spawn;                        // 实际创建并启动子代理
use super::types::HostThreadSpawnReservation;          // 宿主线程 spawn 的预留（容量/槽位）
use super::types::PreparedChildContext;                // 已准备好的子代理上下文（可继承给子代理）
use crate::agent::child_config::inherited_developer_instructions; // 继承的开发者指令
use crate::agent::control::inherited_dynamic_tools;    // 继承的动态工具
use crate::codex_thread::CodexThread;                  // Core 线程
use crate::function_tool::FunctionCallError;           // 函数工具调用错误
use crate::session::session::Session;                  // 会话
use crate::session::step_context::StepContext;         // 步骤上下文
use crate::session::turn_context::TurnContext;         // 回合上下文
use crate::thread_spawn::ThreadCreateRequest;          // 线程创建请求
use crate::thread_spawn::ThreadSpawnError;             // 线程 spawn 错误
use crate::thread_spawn::ThreadSpawnResult;            // 线程 spawn 结果
use crate::tools::context::ToolInvocation;             // 工具调用（含步骤上下文与取消令牌）
use codex_protocol::error::CodexErr;                    // Core 统一错误
use codex_protocol::error::Result as CodexResult;      // 结果别名
use codex_protocol::protocol::MultiAgentVersion;       // 多 agent 协议版本
use std::collections::HashMap;                         // 哈希表
use std::collections::hash_map::Entry;                 // 哈希表条目（空闲/占用）
use std::future::Future;                               // Future trait
use std::sync::Arc;                                    // 原子引用计数
use std::sync::Mutex;                                  // 互斥锁
use std::sync::MutexGuard;                             // 互斥锁守卫
use std::sync::PoisonError;                            // 锁中毒错误（用于容错恢复）
use std::sync::Weak;                                   // 弱引用
use tokio_util::sync::CancellationToken;               // 取消令牌

/// 一次工具调用的上下文：弱引用其步骤上下文，并携带一个“已结束”取消令牌。
struct InvocationContext {
    /// 步骤上下文的弱引用；步骤结束后会失效。
    step: Weak<StepContext>,
    /// 标记该工具调用是否已结束的取消令牌。
    finished: Mutex<CancellationToken>,
}

impl InvocationContext {
    /// 获取 `finished` 取消令牌的锁守卫。
    ///
    /// 若锁已中毒（持有者 panic），则通过 `PoisonError::into_inner` 恢复内部值，
    /// 避免因锁中毒而 panic。
    fn finished(&self) -> MutexGuard<'_, CancellationToken> {
        self.finished.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// 安装在线程扩展数据中，用于启用实时 V2 工具查找，并要求每个回合内的活动调用 ID 唯一。
/// 宿主 spawn 的子代理会继承这个 opt-in 设置。
pub struct HostToolInvocationLookup;

/// 按 `(turn_id, call_id)` 索引的活动调用上下文表。
/// 使用弱引用，避免在调用结束后仍持有上下文。
#[derive(Default)]
struct InvocationContexts(Mutex<HashMap<(String, String), Weak<InvocationContext>>>);

/// 对某一次工具调用的句柄，仅在其发起运行时上有效，直到调度（dispatch）结束。
/// 它弱持有运行时与步骤；子代理准备阶段会捕获历史与策略。
pub struct ToolInvocationContext {
    /// 发起该调用的会话的弱引用。
    session: Weak<Session>,
    /// 工具调用 ID。
    call_id: String,
    /// 该调用的上下文（Arc 持有，弱引用存于全局表中）。
    context: Arc<InvocationContext>,
}

impl ToolInvocationContext {
    /// 将“发布”与“撤销发起工具调用”两个动作排序，避免并发竞争。
    ///
    /// 若调用已结束（取消令牌已取消），返回 `Preparation` 错误；
    /// 否则返回锁守卫，供调用方在持锁期间完成发布。
    pub(super) fn lock_active(
        &self,
    ) -> Result<MutexGuard<'_, CancellationToken>, ThreadSpawnError> {
        let finished = self.context.finished();
        if finished.is_cancelled() {
            return Err(ThreadSpawnError::Preparation(
                "spawning tool call finished".into(),
            ));
        }
        Ok(finished)
    }
}

/// 根据线程、回合 ID 与调用 ID 查找当前活动的工具调用上下文。
///
/// 查找流程：从线程扩展数据取出 `InvocationContexts` → 加锁查表 →
/// 弱引用升级为 `Arc` → 过滤掉已取消的上下文 → 否则返回 `InvalidRequest`。
pub(crate) fn tool_invocation(
    thread: &CodexThread,
    turn_id: &str,
    call_id: &str,
) -> CodexResult<ToolInvocationContext> {
    let context = thread
        .session
        .services
        .thread_extension_data
        .get::<InvocationContexts>()
        .and_then(|contexts| {
            contexts
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&(turn_id.to_owned(), call_id.to_owned()))
                .and_then(Weak::upgrade)
        })
        .filter(|context| !context.finished().is_cancelled())
        .ok_or_else(|| CodexErr::InvalidRequest("tool call is not active".into()))?;
    Ok(ToolInvocationContext {
        session: Arc::downgrade(&thread.session),
        call_id: call_id.to_owned(),
        context,
    })
}

/// 预留的调用：持有上下文表与键，Drop 时从表中移除。
pub(crate) struct ReservedInvocation {
    contexts: Arc<InvocationContexts>,
    key: (String, String),
}

/// 保持该次调度的 ID 处于预留状态，直到其终止回调返回。
///
/// 内部为 `Mutex<Option<ReservedInvocation>>`：
/// - `reserve` 时写入 `Some(...)`；
/// - `take` 时取出并清空；
/// - `Drop` 时（通过 `ReservedInvocation` 的 Drop）释放表中条目。
#[derive(Default)]
pub(crate) struct InvocationReservation(Mutex<Option<ReservedInvocation>>);

impl InvocationReservation {
    /// 为该工具调用预留唯一 ID。
    ///
    /// 仅当多 agent 版本为 V2 且已安装 `HostToolInvocationLookup` 时才生效；
    /// 否则直接返回 `Ok(())`（不参与预留逻辑）。
    ///
    /// 若 `(turn_id, call_id)` 已被占用，返回 `RespondToModel` 错误，
    /// 提示调用 ID 在本回合内已处于活动状态。
    pub(crate) fn reserve(
        &self,
        session: &Session,
        turn: &TurnContext,
        call_id: &str,
    ) -> Result<(), FunctionCallError> {
        // 非 V2 或未 opt-in 时，无需预留，直接放行。
        if turn.multi_agent_version != MultiAgentVersion::V2
            || session
                .services
                .thread_extension_data
                .get::<HostToolInvocationLookup>()
                .is_none()
        {
            return Ok(());
        }

        // 获取或初始化上下文表。
        let contexts = session
            .services
            .thread_extension_data
            .get_or_init(InvocationContexts::default);
        let key = (turn.sub_id.clone(), call_id.to_owned());
        // 加锁并尝试占用该键。
        match contexts
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(key.clone())
        {
            // 键空闲：插入占位弱引用（Weak::new），待 activate 时再替换为真实弱引用。
            Entry::Vacant(entry) => {
                entry.insert(Weak::new());
            }
            // 键已占用：说明同回合内已有相同调用 ID 处于活动状态，报错。
            Entry::Occupied(_) => {
                return Err(FunctionCallError::RespondToModel(format!(
                    "tool call ID {call_id} is already active in this turn"
                )));
            }
        }
        // 记录预留，Drop 时清理。
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(ReservedInvocation { contexts, key });
        Ok(())
    }

    /// 激活该调用：构造真实的 `InvocationContext`，替换表中的占位弱引用，
    /// 并返回 `InvocationGuard`（Drop 时撤销）。
    pub(crate) fn activate(&self, invocation: &ToolInvocation) -> Option<InvocationGuard> {
        let reservation = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let reservation = reservation.as_ref()?;
        // 以当前步骤上下文与取消令牌的子令牌构造调用上下文。
        let context = Arc::new(InvocationContext {
            step: Arc::downgrade(&invocation.step_context),
            finished: Mutex::new(invocation.cancellation_token.child_token()),
        });
        let mut contexts = reservation
            .contexts
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // 用真实弱引用替换占位；若键不存在则返回 None。
        *contexts.get_mut(&reservation.key)? = Arc::downgrade(&context);
        Some(InvocationGuard(context))
    }

    /// 取出预留（并清空内部状态），供外部在适当阶段接管释放时机。
    pub(crate) fn take(&self) -> Option<ReservedInvocation> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// 在执行结束时撤销宿主访问，包括栈展开（unwinding）或取消（cancellation）场景。
pub(crate) struct InvocationGuard(Arc<InvocationContext>);

impl Drop for InvocationGuard {
    fn drop(&mut self) {
        // 取消 `finished` 令牌，使后续查找/发布都失败。
        self.0.finished().cancel();
    }
}

impl Drop for ReservedInvocation {
    fn drop(&mut self) {
        // 从全局表中移除该键，释放调用 ID 预留。
        self.contexts
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.key);
    }
}

/// 创建并启动一个宿主子代理。
///
/// 在“存活调用”保护下执行：先准备设置与任务名，再调用 `create_spawn` 实际启动。
pub(crate) async fn create(
    thread: &CodexThread,
    invocation: &ToolInvocationContext,
    request: ThreadCreateRequest,
    reservation: HostThreadSpawnReservation,
) -> Result<ThreadSpawnResult, ThreadSpawnError> {
    with_live_invocation(thread, invocation, |step| async move {
        // 准备线程 spawn 所需的设置与任务名。
        let (settings, task_name) =
            crate::thread_spawn::prepare(&thread.session, &step, &invocation.call_id, request)
                .await?;
        // 实际创建并启动子代理。
        Box::pin(create_spawn(
            thread,
            invocation,
            settings,
            task_name,
            reservation,
        ))
        .await
    })
    .await
}

/// 准备子代理的继承上下文（`PreparedChildContext`）。
///
/// 在“存活调用”保护下执行，捕获：
/// 动态工具、originator、基础指令、开发者指令、用户/线程指令、cwd、
/// 继承环境、能力根、权限配置、审批策略与审批人、exec 策略及其来源要求、
/// 禁用插件 ID 等。
pub(crate) async fn prepare(
    thread: &CodexThread,
    invocation: &ToolInvocationContext,
) -> Result<PreparedChildContext, ThreadSpawnError> {
    with_live_invocation(thread, invocation, |step| async move {
        let turn = &step.turn;
        // 继承动态工具（按当前配置与多 agent 版本过滤）。
        let dynamic_tools =
            inherited_dynamic_tools(thread, &turn.config, turn.multi_agent_version).await;
        // 升级本地 agent 运行时；并校验线程仍存在且同一。
        let state = thread.session.services.local_agent_runtime.upgrade()?;
        if !std::ptr::eq(
            state.get_thread(thread.session.thread_id).await?.as_ref(),
            thread,
        ) {
            return Err(CodexErr::ThreadNotFound(thread.session.thread_id).into());
        }
        // 读取已加载的 AGENTS.md 指令（若存在）。
        let instructions = step.loaded_agents_md.as_deref();
        // 读取当前工作目录（该字段已弃用，但此处仍使用）。
        #[allow(deprecated)]
        let cwd = turn.cwd.clone();
        // 对 exec 策略做快照，并取得其来源要求。
        let (exec_policy, exec_policy_source_requirements) =
            thread.session.services.exec_policy.snapshot();
        Ok(PreparedChildContext {
            // 发起者标识。
            originator: turn.originator.clone(),
            // 基础指令（来自会话）。
            base_instructions: thread.session.get_base_instructions().await,
            // 继承的开发者指令。
            developer_instructions: inherited_developer_instructions(turn),
            // 用户指令（来自已加载 AGENTS.md）。
            user_instructions: instructions
                .and_then(|md| md.user_instructions.as_ref())
                .map(|entry| entry.text.clone()),
            // 线程指令（来自已加载 AGENTS.md）。
            thread_instructions: instructions
                .and_then(|md| md.thread_instructions.as_ref())
                .map(|entry| entry.text.clone()),
            // 工作目录。
            cwd,
            // 可继承的环境请求。
            environments: step.inherited_environments.inheritable_requests(),
            // 选中的能力根（capability roots）。
            selected_capability_roots: step.inherited_environments.selected_capability_roots(),
            // 解析后的权限配置档案。
            resolved_permission_profile: turn.config.permissions.permission_profile().clone(),
            // 审批策略（来自步骤设置）。
            approval_policy: step.settings.approval_policy(),
            // 审批复核人（来自步骤设置）。
            approvals_reviewer: step.settings.approvals_reviewer(),
            // exec 策略快照及其来源要求。
            exec_policy,
            exec_policy_source_requirements,
            // 动态工具。
            dynamic_tools,
            // 禁用的插件 ID。
            disabled_plugin_ids: turn.disabled_plugin_ids.clone(),
        })
    })
    .await
}

/// 在“工具调用仍然存活”的前提下执行某个操作。
///
/// 保护措施：
/// 1. 校验 `invocation` 属于当前 `thread` 的会话（弱引用指针相等），否则返回
///    `InvalidRequest`（工具调用属于不同运行时）；
/// 2. 复制 `finished` 取消令牌；尝试升级步骤上下文，失败则返回 `Preparation`
///    （步骤已不可用）；
/// 3. 使用 `tokio::select!`（`biased` 偏向先检查取消）：
///    - 若 `finished` 已取消，立即返回 `Preparation`（spawning 工具调用已结束）；
///    - 否则获取 `residency_gate` 的读锁（`read_owned`），校验线程仍在运行
///      （否则返回 `ThreadNotFound`），然后执行传入操作。
///
/// 这样可以确保：一旦发起调用结束或被取消，子代理的准备/启动操作就会失败，
/// 不会在“已失效的调用”上继续执行。
async fn with_live_invocation<T, Fut>(
    thread: &CodexThread,
    invocation: &ToolInvocationContext,
    operation: impl FnOnce(Arc<StepContext>) -> Fut,
) -> Result<T, ThreadSpawnError>
where
    Fut: Future<Output = Result<T, ThreadSpawnError>>,
{
    let session = &thread.session;
    // 校验调用所属会话与当前会话一致（弱引用指针相等）。
    if !invocation.session.ptr_eq(&Arc::downgrade(session)) {
        return Err(CodexErr::InvalidRequest(
            "tool invocation belongs to a different runtime".into(),
        )
        .into());
    }
    let context = &invocation.context;
    // 克隆取消令牌，避免持锁期间访问 context。
    let finished = context.finished().clone();
    // 升级步骤上下文；失败说明步骤已被释放。
    let step = context.step.upgrade().ok_or_else(|| {
        ThreadSpawnError::Preparation("spawning step is no longer available".into())
    })?;
    tokio::select! {
        // 偏向检查取消：若调用已结束，立即失败。
        biased;
        _ = finished.cancelled() => Err(ThreadSpawnError::Preparation("spawning tool call finished".into())),
        result = async {
            // 获取 residency 闸门的读锁，确保持有期间线程不会退出。
            let _caller_pin = Arc::clone(&thread.residency_gate).read_owned().await;
            // 线程必须仍在运行。
            if !thread.is_running() {
                return Err(CodexErr::ThreadNotFound(session.thread_id).into());
            }
            // 执行实际操作。
            operation(step).await
        } => result,
    }
}

#[cfg(test)]
#[path = "invocation_tests.rs"]
mod tests;