use super::*;
use crate::agent::api::AgentInfo;
use codex_protocol::error::CodexErrorDetails;
use codex_thread_store::PersistContext;

impl LocalAgentControl {
    /// Submit a shutdown request for a live agent without marking it explicitly closed in
    /// persisted spawn-edge state.
    ///
    /// 向活跃代理提交关闭请求，但不在持久化的 spawn 边状态中将其标记为显式关闭。
    pub(crate) async fn shutdown_live_agent(&self, agent_id: ThreadId) -> CodexResult<String> {
        // 升级弱引用获取运行时状态管理器。
        let state = self.runtime.upgrade()?;
        // 若线程存在，则先落盘 rollout 再发送关闭操作；否则直接发送关闭操作。
        let result = if let Ok(thread) = state.get_thread(agent_id).await {
            // 确保 rollout 已物化并刷新到磁盘，避免丢失会话记录。
            thread
                .session
                .ensure_rollout_materialized(PersistContext::Standard)
                .await;
            thread.session.flush_rollout().await?;
            // 若代理已处于 Shutdown 状态，则无需再次发送关闭操作；否则派发 Shutdown 操作。
            let result = if matches!(thread.agent_status().await, AgentStatus::Shutdown) {
                Ok(String::new())
            } else {
                state
                    .send_op(
                        agent_id,
                        Op::Shutdown {},
                        /*parent_turn_id*/ None,
                        /*root_turn_id*/ None,
                        /*message_delivery*/ None,
                    )
                    .await
            };
            // 等待线程完全终止后再返回。
            thread.wait_until_terminated().await;
            result
        } else {
            // 线程未加载：直接向运行时派发关闭操作。
            state
                .send_op(
                    agent_id,
                    Op::Shutdown {},
                    /*parent_turn_id*/ None,
                    /*root_turn_id*/ None,
                    /*message_delivery*/ None,
                )
                .await
        };
        // 清理：移除线程、忘记 V2 常驻记录、释放 spawn 线程登记、移除邮箱。
        let _ = state.remove_thread(&agent_id).await;
        self.forget_v2_residency(agent_id);
        self.runtime.registry.release_spawned_thread(agent_id);
        self.runtime.mailboxes.remove(agent_id);
        result
    }

    /// Mark `agent_id` as explicitly closed in persisted spawn-edge state, then shut down the
    /// agent and any live descendants reached from the in-memory tree.
    ///
    /// 在持久化的 spawn 边状态中将 `agent_id` 标记为显式关闭，
    /// 然后关闭该代理以及从内存中 spawn 树可达的所有活跃后代。
    pub(crate) async fn close_agent(&self, agent_id: ThreadId) -> CodexResult<AgentInfo> {
        // 升级弱引用获取运行时状态管理器。
        let state = self.runtime.upgrade()?;
        let metadata = self.get_agent_metadata(agent_id);
        // 该代理此前是否已知（有元数据）。
        let known_agent = metadata.is_some();
        // 先构造当前代理的快照，同时尝试持久化"已关闭"的 spawn 边状态。
        let snapshot = match state.get_thread(agent_id).await {
            Ok(thread) => {
                let agent = LiveAgent {
                    thread_id: agent_id,
                    metadata: metadata.unwrap_or_default(),
                    status: thread.agent_status().await,
                };
                let config = Box::new(thread.config_snapshot().await);
                // 非临时代理才持久化状态；失败仅告警，不影响后续关闭流程。
                if !config.ephemeral
                    && let Some(agent_graph_store) = state.agent_graph_store()
                    && let Err(err) = agent_graph_store
                        .set_thread_spawn_edge_status(
                            agent_id,
                            codex_agent_graph_store::ThreadSpawnEdgeStatus::Closed,
                        )
                        .await
                {
                    warn!("failed to persist thread-spawn edge status for {agent_id}: {err}");
                }
                AgentInfo::Loaded { agent, config }
            }
            // 已知代理但线程未找到：仍需持久化"已关闭"状态，此失败视为致命错误。
            Err(err)
                if known_agent && matches!(err.details(), CodexErrorDetails::ThreadNotFound(_)) =>
            {
                if let Some(agent_graph_store) = state.agent_graph_store()
                    && let Err(err) = agent_graph_store
                        .set_thread_spawn_edge_status(
                            agent_id,
                            codex_agent_graph_store::ThreadSpawnEdgeStatus::Closed,
                        )
                        .await
                {
                    return Err(CodexErr::Fatal(format!(
                        "failed to persist stale thread-spawn edge status for {agent_id}: {err}"
                    )));
                }
                AgentInfo::Unloaded(metadata.unwrap_or_default())
            }
            // 其他错误直接传播。
            Err(err) => return Err(err),
        };
        // 关闭整个代理子树；对已知代理的"线程未找到/已死亡"视为成功。
        match Box::pin(self.shutdown_agent_tree(agent_id)).await {
            Err(err)
                if known_agent
                    && matches!(
                        err.details(),
                        CodexErrorDetails::ThreadNotFound(_) | CodexErrorDetails::InternalAgentDied
                    ) =>
            {
                Ok(snapshot)
            }
            // 其他结果映射为返回快照。
            result => result.map(|_| snapshot),
        }
    }

    /// Shut down `agent_id` and any live descendants reachable from the in-memory spawn tree.
    ///
    /// 关闭 `agent_id` 以及从内存 spawn 树可达的所有活跃后代。
    pub(crate) async fn shutdown_agent_tree(&self, agent_id: ThreadId) -> CodexResult<String> {
        // 先收集所有活跃后代 ID，避免关闭过程中树结构变化影响遍历。
        let descendant_ids = self.runtime.live_thread_spawn_descendants(agent_id).await?;
        // 关闭代理本身。
        let result = self.shutdown_live_agent(agent_id).await;
        // 依次关闭后代；"线程未找到/已死亡"视为成功并跳过。
        for descendant_id in descendant_ids {
            match self.shutdown_live_agent(descendant_id).await {
                Ok(_) => {}
                Err(err)
                    if matches!(
                        err.details(),
                        CodexErrorDetails::ThreadNotFound(_) | CodexErrorDetails::InternalAgentDied
                    ) => {}
                Err(err) => return Err(err),
            }
        }
        result
    }
}