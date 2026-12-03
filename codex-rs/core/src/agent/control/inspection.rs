//! Reads registered agent identity, status and settings without restoring a runtime.
//! Known unloaded agents stay distinct from missing identities and backend failures.
//!
//! 读取已注册代理的身份、状态和设置，但不会恢复运行时。
//! "已知但未加载"的代理与"身份缺失"以及后端故障保持区分。

use super::LocalAgentControl;
use crate::agent::api::AgentInfo;
use crate::agent::types::LiveAgent;
use codex_protocol::ThreadId;
use codex_protocol::error::CodexErrorDetails;
use codex_protocol::error::Result as CodexResult;

impl LocalAgentControl {
    /// 查看指定线程对应代理的信息，不会触发运行时恢复。
    /// 返回结果有三种情形：已加载（Loaded）、已知但未加载（Unloaded），或错误。
    pub(super) async fn inspect_agent(&self, thread_id: ThreadId) -> CodexResult<AgentInfo> {
        // 升级弱引用拿到运行时管理器；若运行时已不存在则返回错误。
        let manager = self.runtime.upgrade()?;
        // 尝试获取该线程；不成功时需区分"线程不存在"与其他错误。
        let thread = match manager.get_thread(thread_id).await {
            Ok(thread) => thread,
            // 线程未找到：说明该代理已知但未加载，返回 Unloaded 而非错误。
            Err(err) if matches!(err.details(), CodexErrorDetails::ThreadNotFound(_)) => {
                return Ok(AgentInfo::Unloaded(
                    self.runtime.ensure_agent_known(thread_id)?,
                ));
            }
            // 其他错误（如后端故障）直接向上传播。
            Err(err) => return Err(err),
        };
        // 线程存在：构造"已加载"代理信息，包含元数据、状态与配置快照。
        Ok(AgentInfo::Loaded {
            agent: LiveAgent {
                thread_id,
                metadata: self.get_agent_metadata(thread_id).unwrap_or_default(),
                status: thread.agent_status().await,
            },
            config: Box::new(thread.config_snapshot().await),
        })
    }
}