use crate::function_tool::FunctionCallError;           // 函数工具调用错误
use crate::session::session::Session;                  // 会话
use crate::session::turn_context::TurnContext;         // 回合上下文
use codex_protocol::ThreadId;                          // 线程 ID
use codex_protocol::error::CodexErrorDetails;          // Core 错误详情（用于细分错误类型）
use std::sync::Arc;                                    // 原子引用计数

/// 将单个面向工具（tool-facing）的 agent 目标解析为一个线程 ID。
///
/// 参数：
/// - `session`：当前会话（提供 `agent_control` 等协调服务）；
/// - `turn`：当前回合上下文（提供 `parent_thread_id` 与 `session_source`）；
/// - `target`：工具调用方给出的 agent 目标字符串（例如路径、ID 等）。
///
/// 流程：
/// 1. 委托给 `agent_control.resolve(...)`，传入当前线程 ID、父线程 ID、
///    会话来源与目标字符串进行解析；
/// 2. 解析失败时按错误详情分类转换：
///    - `UnsupportedOperation(message)`：转换为 `RespondToModel(message)`，
///      即把“不支持的操作”作为面向模型的回复返回；
///    - 其他错误：转换为 `RespondToModel(err.to_string())`，把错误文本作为面向模型的回复。
pub(crate) async fn resolve_agent_target(
    session: &Arc<Session>,
    turn: &Arc<TurnContext>,
    target: &str,
) -> Result<ThreadId, FunctionCallError> {
    // 委托 agent_control 解析目标为线程 ID。
    session
        .services
        .agent_control
        .resolve(
            session.thread_id,          // 当前线程 ID
            turn.parent_thread_id,      // 父线程 ID（可能为 None）
            &turn.session_source,       // 会话来源（用于解析上下文）
            target,                     // 待解析的目标字符串
        )
        .await
        // 错误转换：按错误详情分类，统一包装为面向模型的回复错误。
        .map_err(|err| match err.details() {
            // 不支持的操作：把原始消息直接回复给模型。
            CodexErrorDetails::UnsupportedOperation(message) => {
                FunctionCallError::RespondToModel(message.clone())
            }
            // 其他错误：把错误字符串回复给模型。
            _ => FunctionCallError::RespondToModel(err.to_string()),
        })
}