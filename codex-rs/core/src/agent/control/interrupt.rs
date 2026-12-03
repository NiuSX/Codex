//! Applies V2 interruption rules to a registered agent without loading its runtime.
//!
//! Root and self targets are rejected. An unloaded or already-dead runtime is a successful
//! interruption; this operation never reloads it.
//!
//! 对已注册代理应用 V2 中断规则，而不加载其运行时。
//!
//! 目标是根代理或自身时会被拒绝。未加载或已终止的运行时视为中断成功；
//! 本操作绝不会重新加载运行时。

use super::LocalAgentControl;
use crate::agent::api::AgentInfo;
use codex_protocol::AgentPath;
use codex_protocol::ThreadId;
use codex_protocol::error::CodexErr;
use codex_protocol::error::CodexErrorDetails;
use codex_protocol::error::Result as CodexResult;
use codex_protocol::protocol::Op;

impl LocalAgentControl {
    /// Interrupts a spawned agent's current task, preserving the status observed before dispatch.
    /// 中断某个被派生（spawn）代理的当前任务，并保留派发前观察到的状态。
    pub(crate) async fn interrupt_spawned_agent(
        &self,
        caller: ThreadId,
        target: ThreadId,
    ) -> CodexResult<AgentInfo> {
        // 确保目标代理已知，取得其注册信息（不会加载运行时）。
        let receiver_agent = self.runtime.ensure_agent_known(target)?;
        // 拒绝以根代理为目标：根不是被派生的代理。
        if receiver_agent
            .agent_path
            .as_ref()
            .is_some_and(AgentPath::is_root)
        {
            return Err(CodexErr::UnsupportedOperation(
                "root is not a spawned agent".to_string(),
            ));
        }
        // 拒绝自我中断：代理不能中断自己，应返回结果交由父代理决定。
        if target == caller {
            return Err(CodexErr::UnsupportedOperation(
                "an agent cannot interrupt itself; return your result and let the parent interrupt you if needed"
                    .to_string(),
            ));
        }
        // 目标必须带有 agent_path，否则视为不支持的代理。
        receiver_agent.agent_path.as_ref().ok_or_else(|| {
            CodexErr::UnsupportedOperation("target agent is missing an agent_path".to_string())
        })?;
        // 先记录中断前要返回给调用方的代理快照。
        let snapshot = self.inspect_agent(target).await?;
        // 派发中断操作；对"线程未找到"或"内部代理已死亡"视为成功（无需重载）。
        match self.interrupt_agent(target, Op::InterruptAgent).await {
            Ok(_) => {}
            Err(err)
                if matches!(
                    err.details(),
                    CodexErrorDetails::ThreadNotFound(_) | CodexErrorDetails::InternalAgentDied
                ) => {}
            // 其他错误向上传播。
            Err(err) => return Err(err),
        }
        // 返回中断前捕获的快照，保证调用方看到派发前的状态。
        Ok(snapshot)
    }
}