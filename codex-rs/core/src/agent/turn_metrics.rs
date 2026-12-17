//! 追踪原生派生子代理的尝试（attempts），包括跨越挂起（suspend）与恢复（resume）的情形。
//! 每次常规尝试至多记录一次结束，即便“挂起后又发生关闭”也只记录一次。

use std::sync::atomic::AtomicBool;                     // 原子布尔（标记首次回合是否待处理）
use std::sync::atomic::Ordering;                       // 原子内存序

use codex_extension_api::ExtensionData;                // 扩展数据（按类型存取）
use codex_history::InitialHistory;                     // 初始历史（New / Resumed / Cleared / Forked）
use codex_otel::SubagentTurnStatus;                    // 子代理回合状态（用于遥测）
use codex_protocol::protocol::EventMsg;                // 事件消息
use codex_protocol::protocol::SessionSource;           // 会话来源
use codex_protocol::protocol::SubAgentSource;          // 子代理来源

use crate::session::turn_context::TurnContext;         // 回合上下文

/// 一个已派生线程的追踪状态。
enum SpawnedThread {
    /// 新派生的线程：`first_turn_pending` 标记首次回合尚未开始。
    New { first_turn_pending: AtomicBool },
    /// 恢复（resume）的线程。
    Resumed,
}

/// 一个活跃子代理回合的类别（`&'static str`，如 "initial" / "follow_up" / "resumed_thread"）。
struct ActiveSubagentTurn(&'static str);

/// 注册一个线程的追踪状态。
///
/// 仅对 `SubAgentSource::ThreadSpawn` 来源生效；其他来源直接返回。
/// 根据初始历史决定追踪状态：
/// - `Resumed`：视为恢复线程；
/// - `New` / `Cleared` / `Forked`：视为新派生线程，首次回合待处理
///   （注释说明：完整 fork 可能已包含父代理的多个回合）。
pub(crate) fn register_thread(
    thread_store: &ExtensionData,
    source: &SessionSource,
    history: &InitialHistory,
) {
    // 仅追踪线程派生的子代理。
    if !matches!(
        source,
        SessionSource::SubAgent(SubAgentSource::ThreadSpawn { .. })
    ) {
        return;
    }
    let thread = match history {
        // 恢复历史：视为恢复线程。
        InitialHistory::Resumed(_) => SpawnedThread::Resumed,
        // 完整 fork 可能已包含父代理的多个回合。
        InitialHistory::New | InitialHistory::Cleared | InitialHistory::Forked(_) => {
            SpawnedThread::New {
                first_turn_pending: AtomicBool::new(true),
            }
        }
    };
    // 写入扩展数据，供后续记录使用。
    thread_store.insert(thread);
}

/// 记录一个子代理回合的开始。
///
/// 若线程未注册追踪状态则直接返回。
/// 根据线程状态与“首次回合是否待处理”确定类别：
/// - 新线程且首次回合待处理（原子交换为 false）→ "initial"；
/// - 新线程但非首次 → "follow_up"；
/// - 恢复线程 → "resumed_thread"（注释说明：重载时该尝试可能是对既有回合 ID 的恢复）。
///
/// 随后在回合扩展数据中写入 `ActiveSubagentTurn`，并向会话遥测记录开始事件。
pub(crate) fn record_start(thread_store: &ExtensionData, turn: &TurnContext) {
    // 未注册追踪状态则跳过。
    let Some(thread) = thread_store.get::<SpawnedThread>() else {
        return;
    };
    // 确定回合类别：首次 / 后续 / 恢复。
    let kind = match thread.as_ref() {
        SpawnedThread::New { first_turn_pending }
            if first_turn_pending.swap(false, Ordering::Relaxed) =>
        {
            "initial"
        }
        SpawnedThread::New { .. } => "follow_up",
        // 重载时该尝试可能是对既有回合 ID 的恢复。
        SpawnedThread::Resumed => "resumed_thread",
    };
    // 记录活跃回合类别，用于结束时的去重记录。
    turn.extension_data.insert(ActiveSubagentTurn(kind));
    // 上报开始遥测。
    turn.session_telemetry.record_multi_agent_turn_lifecycle(
        &turn.sub_id,
        kind,
        SubagentTurnStatus::Started,
    );
}

/// 根据终止事件记录回合结束。
///
/// 仅处理两类终止事件：
/// - `TurnComplete`：有错误 → `Failed(错误信息)`，否则 `Completed`；
/// - `TurnAborted`：`Interrupted { reason, error }`（error 取自事件中的
///   `codex_error_info`，可能为空）。
/// 其他事件直接返回。最后调用 `record_end`。
pub(crate) fn record_terminal_event(turn: &TurnContext, event: &EventMsg) {
    let status = match event {
        // 回合完成：区分失败与成功。
        EventMsg::TurnComplete(event) => match &event.error {
            Some(error) => SubagentTurnStatus::Failed(error.codex_error_info.as_ref()),
            None => SubagentTurnStatus::Completed,
        },
        // 回合中止：携带原因与可选错误信息。
        EventMsg::TurnAborted(event) => SubagentTurnStatus::Interrupted {
            reason: &event.reason,
            error: event
                .error
                .as_ref()
                .and_then(|error| error.codex_error_info.as_ref()),
        },
        // 其他事件不触发结束记录。
        _ => return,
    };
    record_end(turn, status);
}

/// 记录回合挂起（suspend）状态（用于跨越挂起/恢复的场景）。
pub(crate) fn record_suspension(turn: &TurnContext) {
    record_end(turn, SubagentTurnStatus::Suspended);
}

/// 记录回合结束：仅当回合仍处于活跃状态（`ActiveSubagentTurn` 存在）时才记录。
///
/// 通过 `remove` 取出并移除该标记，从而保证“每次尝试至多记录一次结束”
/// （即使挂起后又发生关闭）。
fn record_end(turn: &TurnContext, status: SubagentTurnStatus<'_>) {
    if let Some(kind) = turn.extension_data.remove::<ActiveSubagentTurn>() {
        turn.session_telemetry
            .record_multi_agent_turn_lifecycle(&turn.sub_id, kind.0, status);
    }
}