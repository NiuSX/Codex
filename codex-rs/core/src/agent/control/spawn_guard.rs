//! Owns a provisional child until the spawn result can be returned without yielding.
//! Graph publication stays owned through cancellation and settles before cleanup closes its edge.
//! 派生期间对临时子代理的所有权管理，以及取消时的图边收尾。

use super::AgentTreeMembership;
use crate::thread_manager::ThreadManagerState;
use crate::thread_manager::thread_store_error_kind;
use codex_agent_graph_store::AgentGraphStoreError;
use codex_agent_graph_store::ThreadSpawnEdgeStatus;
use codex_protocol::ThreadId;
use codex_protocol::error::CodexErrKind;
use codex_protocol::error::Result as CodexResult;
use codex_thread_store::ThreadStoreError;
use std::sync::Arc;
use tokio::task::JoinHandle;
use tracing::warn;

/// 派生发起方：本地控制流或宿主。
pub(in crate::agent) enum SpawnOwner {
    Local,
    Host,
}

/// 尚未返回结果的临时子代理，持有树成员与图边写入句柄。
pub(in crate::agent) struct PendingSpawn {
    state: Arc<ThreadManagerState>,
    pending: Option<(ThreadId, AgentTreeMembership)>,
    edge_write: Option<JoinHandle<CodexResult<bool>>>,
    close_spawn_edge: bool,
    owner: SpawnOwner,
}

/// 临时子代理的创建、图边等待与成员交还。
impl PendingSpawn {
    /// 包装子线程与其树成员，形成待定的派生。
    pub(in crate::agent) fn new(
        state: Arc<ThreadManagerState>,
        child: ThreadId,
        membership: AgentTreeMembership,
        owner: SpawnOwner,
    ) -> Self {
        Self {
            state,
            pending: Some((child, membership)),
            edge_write: None,
            close_spawn_edge: false,
            owner,
        }
    }

    /// 登记图边写入任务，供后续等待或取消。
    pub(super) fn set_edge_write(&mut self, edge_write: JoinHandle<CodexResult<bool>>) {
        self.edge_write = Some(edge_write);
    }

    /// 等待图边写入结果，并据此决定清理时是否要关闭该边。
    pub(super) async fn wait_for_edge(&mut self) -> CodexResult<()> {
        let Some(edge_write) = self.edge_write.as_mut() else {
            return Ok(());
        };
        // Keep ownership while waiting, then clear the completed handle before returning errors.
        let result = edge_write.await;
        self.edge_write = None;
        // An error may follow a committed write; only an explicit skip rules it out.
        self.close_spawn_edge = !matches!(&result, Ok(Ok(false)));
        result??;
        Ok(())
    }

    /// 派生成功时交出树成员，跳过 Drop 中的清理。
    pub(in crate::agent) fn disarm(mut self) -> AgentTreeMembership {
        let Some((_child, membership)) = self.pending.take() else {
            unreachable!("pending spawn must own agent-tree membership");
        };
        membership
    }
}

/// 派生未完成即销毁时，异步清理子线程、持久化记录与图边。
impl Drop for PendingSpawn {
    fn drop(&mut self) {
        let Some((child, membership)) = self.pending.take() else {
            return;
        };
        let state = Arc::clone(&self.state);
        let teardown = membership.into_teardown_guard("child_spawn_cleanup", Some(child));
        let edge_write = self.edge_write.take();
        let close_spawn_edge = self.close_spawn_edge;
        let local_owner = matches!(self.owner, SpawnOwner::Local);
        drop(tokio::spawn(async move {
            if let Some(thread) = state.remove_thread(&child).await {
                if let Err(error) = thread.shutdown_and_wait().await {
                    teardown
                        .record_shutdown_failure("stop_child", CodexErrKind::from(&error).into());
                    warn!("failed to stop cancelled child spawn: {error}");
                }
                if let Some(live_thread) = thread.session.live_thread() {
                    match live_thread.discard().await {
                        Ok(()) | Err(ThreadStoreError::ThreadNotFound { .. }) => {}
                        Err(error) => {
                            teardown.record_shutdown_failure(
                                "discard_child_persistence",
                                thread_store_error_kind(&error),
                            );
                            warn!("failed to discard cancelled child spawn: {error}");
                        }
                    }
                }
            }
            // A pending Open write must finish before cleanup writes Closed.
            let close_spawn_edge = match edge_write {
                Some(edge_write) => !matches!(edge_write.await, Ok(Ok(false))),
                None => close_spawn_edge,
            };
            if local_owner
                && close_spawn_edge
                && let Some(store) = state.agent_graph_store()
                && let Err(error) = store
                    .set_thread_spawn_edge_status(child, ThreadSpawnEdgeStatus::Closed)
                    .await
            {
                let error_kind = match &error {
                    AgentGraphStoreError::InvalidRequest { .. } => {
                        "agent_graph_store_invalid_request"
                    }
                    AgentGraphStoreError::Internal { .. } => "agent_graph_store_internal",
                };
                teardown.record_shutdown_failure("close_spawn_edge", error_kind);
                warn!("failed to close cancelled child spawn edge: {error}");
            }
            teardown.complete();
        }));
    }
}
