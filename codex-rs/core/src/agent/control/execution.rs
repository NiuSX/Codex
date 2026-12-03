//! Tracks local running capacity and releases reservations through the shared guard.
//! The local permit owns the running count; root and MAv1 turns remain unrestricted.
//!
//! 跟踪本地运行容量，并通过共享守卫释放预留。
//! 本地许可（permit）拥有运行计数的所有权；根代理与 MAv1 轮次不受限制。

use super::LocalAgentControl;
use crate::agent::types::AgentExecutionGuard;
use codex_protocol::error::AgentErrorContext;
use codex_protocol::error::CodexErr;
use codex_protocol::error::CodexErrorDetails;
use codex_protocol::error::Result as CodexResult;
use codex_protocol::protocol::MultiAgentVersion;
use codex_protocol::protocol::SessionSource;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

/// 代理执行限流器：维护当前活跃执行数与最大线程数上限。
#[derive(Default)]
pub(super) struct AgentExecutionLimiter {
    /// 当前活跃的执行数量。
    active: AtomicUsize,
    /// 最大线程数上限；仅初始化一次（OnceLock）。
    max_threads: OnceLock<usize>,
}

/// 本地执行许可：持有对限流器的引用，在 drop 时自动归还容量。
struct LocalExecutionPermit {
    limiter: Arc<AgentExecutionLimiter>,
}

impl Drop for LocalExecutionPermit {
    fn drop(&mut self) {
        // 许可释放时，将活跃计数减一（AcqRel 保证内存顺序）。
        self.limiter.active.fetch_sub(1, Ordering::AcqRel);
    }
}

impl LocalAgentControl {
    /// 确保当前有可用的执行容量；若已满则返回 AgentLimitReached 错误。
    /// 不受限的轮次（根代理、MAv1）直接返回 Ok。
    pub(crate) fn ensure_execution_capacity(
        &self,
        multi_agent_version: MultiAgentVersion,
        session_source: &SessionSource,
    ) -> CodexResult<()> {
        // 不受限的轮次无需检查容量，直接放行。
        if !is_execution_limited(multi_agent_version, session_source) {
            return Ok(());
        }
        let max_threads = self.runtime.agent_execution_limiter.max_threads();
        // 有剩余容量则放行，否则返回"达到代理上限"错误。
        if self.runtime.agent_execution_limiter.has_capacity() {
            Ok(())
        } else {
            Err(
                CodexErr::new(CodexErrorDetails::AgentLimitReached { max_threads })
                    .with_agent_context(AgentErrorContext::ExecutionCapacity),
            )
        }
    }

    /// 获取执行守卫：对受限轮次返回 Some(guard)（同时增加活跃计数），
    /// 对不受限轮次返回 None（不计数）。
    pub(crate) fn execution_guard(
        &self,
        multi_agent_version: MultiAgentVersion,
        session_source: &SessionSource,
    ) -> Option<AgentExecutionGuard> {
        is_execution_limited(multi_agent_version, session_source)
            .then(|| Arc::clone(&self.runtime.agent_execution_limiter).guard())
    }
}

impl AgentExecutionLimiter {
    /// 初始化最大线程数；仅首次调用生效（get_or_init）。
    pub(super) fn initialize(&self, max_threads: usize) {
        self.max_threads.get_or_init(|| max_threads);
    }

    /// 获取最大线程数；未初始化时返回 usize::MAX（即不受限）。
    fn max_threads(&self) -> usize {
        self.max_threads.get().copied().unwrap_or(usize::MAX)
    }

    /// 判断当前是否仍有可用容量（活跃数 < 上限）。
    fn has_capacity(&self) -> bool {
        self.active.load(Ordering::Acquire) < self.max_threads()
    }

    /// 获取守卫：先增加活跃计数，再返回持有该限流器的守卫对象。
    fn guard(self: Arc<Self>) -> AgentExecutionGuard {
        self.active.fetch_add(1, Ordering::AcqRel);
        AgentExecutionGuard::new(LocalExecutionPermit { limiter: self })
    }
}

/// 判断某轮次是否受限：仅 V2 版本下的子代理轮次受限，
/// 根代理与 MAv1 轮次不受限制。
fn is_execution_limited(
    multi_agent_version: MultiAgentVersion,
    session_source: &SessionSource,
) -> bool {
    multi_agent_version == MultiAgentVersion::V2
        && matches!(session_source, SessionSource::SubAgent(_))
}

#[cfg(test)]
#[path = "execution_tests.rs"]
mod tests;