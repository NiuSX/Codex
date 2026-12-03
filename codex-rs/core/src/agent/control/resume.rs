//! Reopens an agent only when its runtime is absent, then returns its effective state.
//! Restores recorded ancestor ownership before loading a suspended descendant.
//!
//! 仅在运行时缺失时才重新打开代理，然后返回其有效状态。
//! 在加载被挂起的后代之前，先恢复已记录的祖先归属关系。

use super::LocalAgentControl;
use crate::CodexThread;
use crate::agent::types::LiveAgent;
use crate::codex_thread::ThreadConfigSnapshot;
use crate::config::Config;
use crate::thread_manager::LoadedSuspendedAgent;
use codex_protocol::ThreadId;
use codex_protocol::error::CodexErr;
use codex_protocol::error::CodexErrorDetails;
use codex_protocol::error::Result as CodexResult;
use codex_protocol::protocol::MultiAgentVersion;
use codex_protocol::protocol::SessionSource;
use codex_protocol::protocol::SubAgentSource;
use codex_thread_store::ReadThreadParams;
use std::collections::HashSet;
use std::sync::Arc;

impl LocalAgentControl {
    /// Load ancestors first so each child inherits its actual parent's runtime and permissions.
    /// 先加载祖先，使每个子代理继承其真实父代理的运行时与权限。
    pub(crate) async fn load_suspended_child(
        &self,
        root: &Arc<CodexThread>,
        child_id: ThreadId,
    ) -> CodexResult<LoadedSuspendedAgent> {
        let root_id = root.startup_metadata().thread_id;
        // 目标不能是根自身，且根必须为 V2 版本，否则视为无效请求。
        if child_id == root_id || root.multi_agent_version() != Some(MultiAgentVersion::V2) {
            return Err(CodexErr::InvalidRequest(
                "expected a named V2 descendant".to_owned(),
            ));
        }
        let state = self.runtime.upgrade()?;
        // 自底向上回溯存储的祖先链，收集从 child 到 root 之间的所有线程 ID。
        let mut chain = Vec::new();
        // 用 visited 集合检测祖先链中的环。
        let mut visited = HashSet::new();
        let mut id = child_id;
        while id != root_id {
            // 若出现重复 ID，说明祖先链存在环，报错。
            if !visited.insert(id) {
                return Err(CodexErr::InvalidRequest(
                    "cycle in stored agent ancestry".into(),
                ));
            }
            // 读取该线程的存储记录（不包含归档与历史）。
            let stored = state
                .read_stored_thread(ReadThreadParams {
                    thread_id: id,
                    include_archived: false,
                    include_history: false,
                })
                .await?;
            // 记录必须为带名字的子代理来源（ThreadSpawn 且带 agent_path），否则报错。
            let SessionSource::SubAgent(SubAgentSource::ThreadSpawn {
                parent_thread_id,
                agent_path: Some(path),
                ..
            }) = &stored.source
            else {
                return Err(CodexErr::InvalidRequest(format!(
                    "thread {id} is not a named child of {root_id}"
                )));
            };
            // 校验存储的父线程与 agent_path 与来源信息一致，防止祖先关系被篡改。
            if stored
                .parent_thread_id
                .is_some_and(|parent| parent != *parent_thread_id)
                || stored
                    .agent_path
                    .as_deref()
                    .is_some_and(|name| name != path.as_str())
            {
                return Err(CodexErr::InvalidRequest(format!(
                    "inconsistent stored ancestry for {id}"
                )));
            }
            chain.push(id);
            id = *parent_thread_id;
        }
        // 反转为从 root 到 child 的顺序，以便自上而下加载。
        chain.reverse();
        let mut thread = Arc::clone(root);
        // 仅保留最末（即目标 child）的常驻固定守卫。
        let mut residency = None;
        for id in chain {
            let config = thread.session.get_config().await;
            // Usually root resume registered the name from the graph. This also handles
            // stores without a graph, using the same identity restoration path.
            // 通常根恢复时已从图中注册了名称。此处也处理没有图的存储，
            // 使用相同的身份恢复路径。
            self.restore_agent_identities(&config, &state, vec![id])
                .await;
            let config = config.as_ref().clone();
            // 确保该 V2 代理已加载（必要时从存储恢复）。
            let pin = self
                .ensure_v2_agent_loaded(config, id, Some(thread))
                .await?;
            thread = state.get_thread(id).await?;
            // Allow an idle ancestor to give up its slot while its child reloads at capacity.
            // 允许空闲的祖先在其子代理于容量上限处重新加载时让出其槽位。
            // 仅对目标 child 保留常驻固定守卫。
            if id == child_id {
                residency = pin;
            }
        }
        Ok(LoadedSuspendedAgent {
            thread,
            _residency: residency,
        })
    }

    /// 恢复代理：运行时缺失时从 rollout 重新打开，然后返回其有效状态。
    pub(crate) async fn resume_agent(
        &self,
        config: Config,
        thread_id: ThreadId,
        source: SessionSource,
    ) -> CodexResult<(LiveAgent, ThreadConfigSnapshot)> {
        let manager = self.runtime.upgrade()?;
        // 尝试获取现有线程；若不存在则从 rollout 恢复后再获取。
        let thread = match manager.get_thread(thread_id).await {
            Ok(thread) => thread,
            // 线程未找到：从 rollout 恢复运行时，然后重新获取。
            Err(err) if matches!(err.details(), CodexErrorDetails::ThreadNotFound(_)) => {
                Box::pin(self.resume_agent_from_rollout(config, thread_id, source)).await?;
                manager.get_thread(thread_id).await?
            }
            // 其他错误直接传播。
            Err(err) => return Err(err),
        };
        // 构造代理信息与配置快照并返回。
        let agent = LiveAgent {
            thread_id,
            metadata: self.get_agent_metadata(thread_id).unwrap_or_default(),
            status: thread.agent_status().await,
        };
        let config = thread.config_snapshot().await;
        Ok((agent, config))
    }
}