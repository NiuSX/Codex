//! Exposes local status changes as shared agent snapshots instead of Tokio receivers.
//! Subscriptions retain no runtime handle and preserve the watch channel's coalescing.
//! 把本地状态变化暴露为共享快照流，而不是直接暴露 Tokio 接收端。

use super::LocalAgentControl;
use crate::agent::api::AgentInfo;
use crate::agent::types::LiveAgent;
use codex_protocol::ThreadId;
use codex_protocol::error::Result as CodexResult;
use futures::StreamExt;
use futures::stream;
use futures::stream::BoxStream;
use std::sync::Arc;

/// 首帧快照后接续状态变化流的订阅类型。
pub(crate) type StatusSubscription = BoxStream<'static, CodexResult<AgentInfo>>;

/// 订阅代理的状态变化。
impl LocalAgentControl {
    /// 先发一帧初始快照，再持续推送合并后的状态变化。
    pub(crate) async fn subscribe_status(
        &self,
        agent_id: ThreadId,
    ) -> CodexResult<StatusSubscription> {
        let manager = self.runtime.upgrade()?;
        let thread = manager.get_thread(agent_id).await?;
        // Subscribe before reading settings; mark the initial status seen only afterward.
        let mut receiver = thread.subscribe_status();
        let config = Box::new(thread.config_snapshot().await);
        let initial = LiveAgent {
            thread_id: agent_id,
            metadata: self.get_agent_metadata(agent_id).unwrap_or_default(),
            status: receiver.borrow_and_update().clone(),
        };
        let weak_thread = Arc::downgrade(&thread);
        let changes = stream::unfold(
            (receiver, initial.clone(), config.clone()),
            move |(mut receiver, mut snapshot, mut config)| {
                let weak_thread = weak_thread.clone();
                async move {
                    receiver.changed().await.ok()?;
                    snapshot.status = receiver.borrow_and_update().clone();
                    if let Some(thread) = weak_thread.upgrade() {
                        *config = thread.config_snapshot().await;
                    }
                    // A final status can outlive the runtime. Keep its last observed settings
                    // so removal from the manager does not hide an already-published update.
                    Some((
                        Ok(AgentInfo::Loaded {
                            agent: snapshot.clone(),
                            config: config.clone(),
                        }),
                        (receiver, snapshot, config),
                    ))
                }
            },
        );
        Ok(stream::once(async move {
            Ok(AgentInfo::Loaded {
                agent: initial,
                config,
            })
        })
        .chain(changes)
        .boxed())
    }
}
