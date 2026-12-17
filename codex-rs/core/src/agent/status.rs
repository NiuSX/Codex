// 根据单个已发出的事件推导 agent 状态，以及判断状态是否为终态。

use codex_protocol::protocol::AgentStatus;             // agent 状态枚举
use codex_protocol::protocol::EventMsg;                // 事件消息

/// 从单个已发出的事件推导下一个 agent 状态。
/// 当事件不影响状态跟踪时返回 `None`。
///
/// 映射规则：
/// - `TurnStarted` → `Running`；
/// - `TurnComplete` → 有错误则 `Errored(错误消息)`，否则 `Completed(最后一条 agent 消息)`；
/// - `TurnAborted` → 因 `Interrupted` 或 `BudgetLimited` 中止则为 `Interrupted`，
///   其他原因则为 `Errored(原因调试字符串)`；
/// - `Error` → `Errored(错误消息)`；
/// - `ShutdownComplete` → `Shutdown`；
/// - 其他事件 → `None`（不影响状态）。
pub(crate) fn agent_status_from_event(msg: &EventMsg) -> Option<AgentStatus> {
    match msg {
        // 回合开始：状态变为运行中。
        EventMsg::TurnStarted(_) => Some(AgentStatus::Running),
        // 回合完成：按是否携带错误分别处理。
        EventMsg::TurnComplete(ev) => Some(match &ev.error {
            Some(error) => AgentStatus::Errored(error.message.clone()),
            None => AgentStatus::Completed(ev.last_agent_message.clone()),
        }),
        // 回合中止：按中止原因分类。
        EventMsg::TurnAborted(ev) => match ev.reason {
            // 中断或预算受限：视为 Interrupted。
            codex_protocol::protocol::TurnAbortReason::Interrupted
            | codex_protocol::protocol::TurnAbortReason::BudgetLimited => {
                Some(AgentStatus::Interrupted)
            }
            // 其他原因：视为错误，并携带原因的调试字符串。
            _ => Some(AgentStatus::Errored(format!("{:?}", ev.reason))),
        },
        // 错误事件：状态变为 Errored。
        EventMsg::Error(ev) => Some(AgentStatus::Errored(ev.message.clone())),
        // 关闭完成：状态变为 Shutdown。
        EventMsg::ShutdownComplete => Some(AgentStatus::Shutdown),
        // 其他事件：不影响状态跟踪。
        _ => None,
    }
}

/// 判断给定状态是否为“终态”。
///
/// 非终态包括：`PendingInit`（待初始化）、`Running`（运行中）、
/// `Interrupted`（被中断，仍可继续）。
/// 其余状态（如 `Completed`、`Errored`、`Shutdown`、`NotFound` 等）视为终态。
pub(crate) fn is_final(status: &AgentStatus) -> bool {
    !matches!(
        status,
        AgentStatus::PendingInit | AgentStatus::Running | AgentStatus::Interrupted
    )
}