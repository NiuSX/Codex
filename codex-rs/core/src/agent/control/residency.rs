//! Accounts for resident MAv2 children and unloads exact idle runtimes while preserving their state.
//!
//! 统计常驻的 MAv2 子代理，并在卸载精确的空闲运行时的同时保留其状态。

use super::LocalAgentControl;
use super::LocalAgentRuntime;
use super::runtime::AgentTreeMembership;
use crate::agent::AgentStatus;
use crate::agent::host::AgentRuntimeServices;
use crate::agent::registry::EvictedEnvironments;
use crate::codex_thread::CodexThread;
use crate::config::Config;
use crate::thread_manager::ThreadManagerState;
use codex_protocol::ThreadId;
use codex_protocol::error::AgentErrorContext;
use codex_protocol::error::CodexErr;
use codex_protocol::error::CodexErrKind;
use codex_protocol::error::CodexErrorDetails;
use codex_protocol::error::Result as CodexResult;
use codex_protocol::protocol::MultiAgentVersion;
use codex_protocol::protocol::SessionSource;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use tracing::warn;

/// The result of trying to unload one exact MAv2 child runtime.
/// 尝试卸载某一个精确的 MAv2 子代理运行时的结果。
#[derive(Debug, PartialEq, Eq)]
pub enum ThreadEvictionOutcome {
    /// Work or another teardown owns the runtime; retry later.
    /// 该运行时正被工作或另一次拆除所占用；稍后重试。
    Busy,
    /// This operation stopped and removed the runtime.
    /// 本操作已停止并移除了该运行时。
    Evicted,
    /// The runtime was removed or replaced; leave its replacement alone.
    /// 该运行时已被移除或替换；不要动它的替代者。
    NotCurrent,
}

impl ThreadManagerState {
    /// 尝试逐出指定的 V2 线程（精确匹配该运行时）。
    pub(crate) async fn try_evict_v2_thread(
        self: &Arc<Self>,
        thread: Arc<CodexThread>,
        membership: &AgentTreeMembership,
    ) -> CodexResult<ThreadEvictionOutcome> {
        // 尝试获取常驻闸门的写锁；若获取不到说明有工作或拆除正在进行，返回 Busy。
        let Ok(residency_guard) = Arc::clone(&thread.residency_gate).try_write_owned() else {
            return Ok(ThreadEvictionOutcome::Busy);
        };
        let thread_id = thread.session.thread_id;
        // 校验注册表中该 ID 对应的仍是同一线程；否则说明已被替换，返回 NotCurrent。
        if !self
            .get_thread(thread_id)
            .await
            .is_ok_and(|registered| Arc::ptr_eq(&registered, &thread))
        {
            return Ok(ThreadEvictionOutcome::NotCurrent);
        }
        // 非常驻候选或当前不可卸载时，视为忙。
        if !is_resident_candidate(&thread) || !is_unloadable(&thread).await {
            return Ok(ThreadEvictionOutcome::Busy);
        }
        let manager = Arc::clone(self);
        // 创建拆除守卫，用于记录拆除失败/完成。
        let teardown = membership
            .clone()
            .into_teardown_guard("resident_eviction", Some(thread_id));
        // Once shutdown is submitted, cancellation cannot release delivery or capacity early.
        // 一旦提交关闭，取消操作就无法提前释放投递或容量。
        tokio::spawn(async move {
            // 在任务中持有常驻写锁，直到拆除完成。
            let _residency_guard = residency_guard;
            // 确保 rollout 已物化，避免丢失会话记录。
            thread.ensure_rollout_materialized().await;
            if let Err(err) = thread.shutdown_and_wait().await {
                teardown.record_shutdown_failure("stop_resident", CodexErrKind::from(&err).into());
                teardown.complete();
                return Err(err);
            }
            // Dispatch has stopped. Put previously received mail ahead of results
            // published directly to the mailbox while eviction owned the residency guard.
            // 派发已停止。将先前已接收的邮件放在"逐出持有常驻闸门期间直接发布到邮箱的结果"之前。
            let mail = thread
                .session
                .input_queue
                .drain_mailbox()
                .await
                .into_iter()
                .map(|mail| mail.communication)
                .collect();
            let runtime = &thread.session.services.local_agent_runtime;
            // 以无 ID（插入队首）方式将邮件转存到邮箱，保留待投递状态。
            let _ = runtime.mailboxes.enqueue(thread_id, /*id*/ None, mail);
            // Reuse the same effective configuration snapshot as a fork. This includes live
            // permissions and network restrictions that a profile name cannot reconstruct.
            // 复用与 fork 相同的有效配置快照。这包括无法通过 profile 名称重建的
            // 实时权限与网络限制。
            let (config, snapshot, ..) = thread.session.fork_config().await;
            // Preserve configured bindings across eviction without retaining turn-only attachments.
            // Raw bindings keep the original pending owner configuration alive.
            // 在逐出期间保留已配置的绑定，但不保留仅属于当前轮次的附件。
            // 原始绑定会让原始待定所有者配置保持存活。
            let environments = EvictedEnvironments {
                history_mode: snapshot.history_mode,
                config: Arc::new(config),
                has_independent_service_tier: matches!(
                    &thread.session.agent_runtime,
                    AgentRuntimeServices::Host(services) if services.service_tier.is_none()
                ),
                selections: thread.environment_selections().await,
                bindings: thread
                    .session
                    .services
                    .turn_environments
                    .configured_snapshot_now(),
            };
            // 重新获取线程表写锁，并再次确认注册的仍是同一线程。
            let mut threads = manager.threads.write().await;
            if threads
                .get(&thread_id)
                .is_some_and(|registered| !Arc::ptr_eq(registered, &thread))
            {
                teardown.complete();
                return Ok(ThreadEvictionOutcome::NotCurrent);
            }
            // 保存被逐出的环境快照，然后移除线程与常驻记录。
            runtime
                .registry
                .save_evicted_environments(thread_id, environments);
            let removed = threads.remove(&thread_id).is_some();
            runtime.residency.remove(thread_id);
            teardown.complete();
            Ok(if removed {
                ThreadEvictionOutcome::Evicted
            } else {
                ThreadEvictionOutcome::NotCurrent
            })
        })
        .await?
    }
}

/// V2 常驻管理：记录常驻线程的 LRU 顺序与待提交槽位数。
#[derive(Default)]
pub(super) struct V2Residency {
    state: Mutex<V2ResidencyState>,
}

/// V2 常驻状态：`residents` 按 LRU 顺序保存常驻线程 ID，`pending_slots` 为已预留未提交的槽位数。
#[derive(Default)]
struct V2ResidencyState {
    residents: VecDeque<ThreadId>,
    pending_slots: usize,
}

/// 已预留的常驻槽位；`active` 为 true 时在 drop 中释放预留。
pub(super) struct V2ResidencySlot {
    residency: Arc<V2Residency>,
    active: bool,
}

impl V2ResidencySlot {
    /// 提交槽位到指定线程 ID，并标记为已激活（drop 时不再释放）。
    pub(super) fn commit(mut self, thread_id: ThreadId) {
        self.residency.commit_slot(thread_id);
        self.active = false;
    }
}

impl Drop for V2ResidencySlot {
    fn drop(&mut self) {
        // 未提交就丢弃时，释放之前预留的待定槽位。
        if self.active {
            self.residency.release_pending_slot();
        }
    }
}

impl LocalAgentControl {
    /// 预留一个 V2 常驻槽位；容量满时会先尝试卸载一个空闲常驻代理。
    pub(super) async fn reserve_v2_residency_slot(
        &self,
        state: &Arc<ThreadManagerState>,
        config: &Config,
        membership: &AgentTreeMembership,
        protected_thread_id: Option<ThreadId>,
    ) -> CodexResult<V2ResidencySlot> {
        // 计算容量上限；未配置时视为不受限（usize::MAX）。
        let capacity = config
            .effective_agent_max_threads(MultiAgentVersion::V2)
            .unwrap_or(usize::MAX);
        Arc::clone(&self.runtime.residency)
            .reserve_slot(state, capacity, membership, protected_thread_id)
            .await
    }

    /// 从常驻记录中移除指定线程（例如其已被关闭）。
    pub(super) fn forget_v2_residency(&self, thread_id: ThreadId) {
        self.runtime.residency.remove(thread_id);
    }
}

impl LocalAgentRuntime {
    /// Pins and touches the registered runtime without waiting for unrelated eviction.
    /// 固定并"触碰"已注册的运行时，但不等待无关的逐出操作。
    pub(super) fn touch_v2_recipient(&self, thread: &CodexThread) {
        // 仅常驻候选才需要更新 LRU 顺序。
        if is_resident_candidate(thread) {
            self.residency.touch(thread.session.thread_id);
        }
    }

    /// 固定 V2 常驻：获取读锁守卫并校验线程仍为注册实例，同时刷新 LRU。
    pub(crate) async fn pin_v2_residency(
        &self,
        thread: &CodexThread,
    ) -> CodexResult<Option<tokio::sync::OwnedRwLockReadGuard<()>>> {
        // 非常驻候选直接返回 None（不固定）。
        if !is_resident_candidate(thread) {
            return Ok(None);
        }
        // 获取常驻闸门读锁（与逐出的写锁互斥）。
        let guard = Arc::clone(&thread.residency_gate).read_owned().await;
        let thread_id = thread.session.thread_id;
        // 升级弱引用并校验注册线程与传入线程是否为同一实例。
        let registered = self.upgrade()?.get_thread(thread_id).await?;
        if !std::ptr::eq(thread, registered.as_ref()) {
            return Err(CodexErr::ThreadNotFound(thread_id));
        }
        // 刷新 LRU 顺序后返回读锁守卫。
        self.touch_v2_recipient(thread);
        Ok(Some(guard))
    }
}

impl V2Residency {
    /// 预留槽位：容量不足时循环尝试卸载一个常驻代理，直到成功或无法卸载为止。
    async fn reserve_slot(
        self: Arc<Self>,
        manager: &Arc<ThreadManagerState>,
        capacity: usize,
        membership: &AgentTreeMembership,
        protected_thread_id: Option<ThreadId>,
    ) -> CodexResult<V2ResidencySlot> {
        loop {
            // 若有空闲容量，直接预留一个待定槽位并返回。
            if self.try_reserve_pending_slot(capacity) {
                return Ok(V2ResidencySlot {
                    residency: self,
                    active: true,
                });
            }
            // 容量已满，尝试卸载一个常驻代理以腾出空间。
            if !self
                .try_unload_one_resident(manager, membership, protected_thread_id)
                .await
            {
                // 无法卸载任何代理，返回"达到代理上限"错误。
                return Err(CodexErr::new(CodexErrorDetails::AgentLimitReached {
                    max_threads: capacity,
                })
                .with_agent_context(AgentErrorContext::ResidencyCapacity));
            }
        }
    }

    /// 尝试预留一个待定槽位；若已满则返回 false。
    fn try_reserve_pending_slot(&self, capacity: usize) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // 常驻数 + 待定数 >= 容量时不可预留。
        if state.residents.len().saturating_add(state.pending_slots) >= capacity {
            return false;
        }
        state.pending_slots += 1;
        true
    }

    /// 尝试卸载一个常驻代理；成功卸载或清理过期条目时返回 true。
    async fn try_unload_one_resident(
        self: &Arc<Self>,
        manager: &Arc<ThreadManagerState>,
        membership: &AgentTreeMembership,
        protected_thread_id: Option<ThreadId>,
    ) -> bool {
        // Keep shutting-down workers counted until removal. Each runtime's write guard
        // excludes delivery and competing evictions without blocking unrelated workers.
        // 正在关闭的 worker 在移除之前仍被计数。每个运行时的写锁会排斥投递与并发的逐出，
        // 但不会阻塞无关的 worker。
        // 克隆一份常驻列表作为候选（按 LRU 顺序）。
        let candidates = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .residents
            .clone();
        for candidate_thread_id in candidates {
            // 跳过受保护的线程 ID。
            if Some(candidate_thread_id) == protected_thread_id {
                continue;
            }
            let candidate_thread = {
                let threads = manager.threads.read().await;
                match threads.get(&candidate_thread_id) {
                    Some(thread) if is_resident_candidate(thread) => Arc::clone(thread),
                    Some(_) | None => {
                        // A reload cannot publish between the lookup and stale-entry removal.
                        // 在查找与移除过期条目之间，重载无法完成发布，故直接清理并视为成功。
                        self.remove(candidate_thread_id);
                        return true;
                    }
                }
            };
            // Capacity eviction keeps its existing policy of retaining unstarted workers.
            // 容量逐出沿用既有策略：保留尚未启动（PendingInit）的 worker。
            if matches!(
                candidate_thread.agent_status().await,
                AgentStatus::PendingInit
            ) {
                continue;
            }
            // 尝试逐出该候选线程。
            match manager
                .try_evict_v2_thread(candidate_thread, membership)
                .await
            {
                Ok(ThreadEvictionOutcome::Evicted | ThreadEvictionOutcome::NotCurrent) => {
                    return true;
                }
                // 忙碌则尝试下一个候选。
                Ok(ThreadEvictionOutcome::Busy) => {}
                Err(err) => warn!("v2 resident eviction failed: {err}"),
            }
        }
        false
    }

    /// 将线程"触碰"到 LRU 队尾。
    fn touch(&self, thread_id: ThreadId) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        touch_resident(&mut state.residents, thread_id);
    }

    /// 从常驻记录中移除指定线程。
    fn remove(&self, thread_id: ThreadId) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .residents
            .retain(|resident_thread_id| *resident_thread_id != thread_id);
    }

    /// 提交槽位：减少待定计数，并将线程触碰为最近使用。
    fn commit_slot(&self, thread_id: ThreadId) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.pending_slots = state.pending_slots.saturating_sub(1);
        touch_resident(&mut state.residents, thread_id);
    }

    /// 释放一个待定槽位。
    fn release_pending_slot(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.pending_slots = state.pending_slots.saturating_sub(1);
    }
}

/// 将线程 ID 触碰为最近使用（先移除已有条目，再压入队尾）。
fn touch_resident(residents: &mut VecDeque<ThreadId>, thread_id: ThreadId) {
    residents.retain(|resident_thread_id| *resident_thread_id != thread_id);
    residents.push_back(thread_id);
}

/// 判断线程是否为常驻候选：V2 版本且会话来源为子代理。
fn is_resident_candidate(thread: &CodexThread) -> bool {
    thread.multi_agent_version() == Some(MultiAgentVersion::V2)
        && is_v2_resident_session_source(&thread.session_source)
}

/// 判断会话来源是否为 V2 常驻来源（子代理）。
pub(super) fn is_v2_resident_session_source(session_source: &SessionSource) -> bool {
    matches!(session_source, SessionSource::SubAgent(_))
}

/// 判断线程当前是否可卸载：处于终止类状态、无活跃轮次、无未完成的持久化睡眠、
/// 且输入队列中没有会触发新轮次的邮件。
async fn is_unloadable(thread: &CodexThread) -> bool {
    matches!(
        thread.agent_status().await,
        AgentStatus::PendingInit
            | AgentStatus::Completed(_)
            | AgentStatus::Errored(_)
            | AgentStatus::Interrupted
    ) && !thread.has_active_turn().await
        && !thread.session.has_outstanding_durable_sleep()
        && !thread
            .session
            .input_queue
            .has_trigger_turn_mailbox_items()
            .await
}

#[cfg(test)]
#[path = "residency_tests.rs"]
mod tests;