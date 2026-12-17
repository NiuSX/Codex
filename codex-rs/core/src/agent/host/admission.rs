//! 将宿主（Host）拥有的回合容量与 Core 任务生命周期连接起来。

use crate::agent::types::AgentExecutionGuard;          // 执行守卫：Core 任务结束时用于释放（或安排释放）容量
use codex_protocol::ThreadId;                          // 线程标识
use codex_protocol::error::Result;                     // 结果类型（Core 统一错误）
use futures::future::BoxFuture;                        // 装箱的异步 future，便于 trait 对象化

/// 标识 Core 为其请求宿主容量的那次执行。
///
/// `thread_id` 与 `turn_id` 共同定位一次具体的回合执行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentTurnAdmissionRequest {
    /// 所属线程 ID。
    pub thread_id: ThreadId,
    /// 回合 ID（字符串形式）。
    pub turn_id: String,
}

/// 在每个已配置的运行时任务执行之前获取宿主拥有的容量，根任务（roots）亦包括在内。
///
/// 使用要点：
/// - 应在**线程启动完成之前**选定宿主所有权（host ownership）并安装此提供者；
/// - 容量耗尽时应返回 `AgentLimitReached`，而**不是**等待空位；
/// - 取消（cancellation）会丢弃获取容量的 future；
/// - 返回错误会使本次尝试的回合失败，且**不会回退到 Local 准入**；
/// - 返回的守卫（guard）会在 Core 结束任务时释放容量，或安排释放容量；
/// - 已提交的回合可能在输入被接受之后才被拒绝——Core 会记录该输入，
///   并通过常规的回合生命周期上报该错误；
/// - 宿主负责远程重试、被放弃的获取（abandoned acquisitions）以及 worker 丢失后的恢复；
/// - 默认的托管角色（hosted roles）会声明
///   `multi_agent_v2.max_concurrent_threads_per_session`；
/// - 宿主应将其设置为自己的准入上限，或覆盖角色文案（role text）。
pub trait AgentTurnAdmission: Send + Sync {
    /// 为一次回合执行申请宿主容量。
    ///
    /// 参数 `request` 标识要申请容量的线程与回合。
    /// 返回的 future 解析为 `Result<AgentExecutionGuard>`：
    /// - `Ok(guard)`：容量已获取，`guard` 负责在任务结束时释放容量；
    /// - `Err(_)`：容量获取失败（例如 `AgentLimitReached`），本次回合将失败。
    fn admit_turn(
        &self,
        request: AgentTurnAdmissionRequest,
    ) -> BoxFuture<'_, Result<AgentExecutionGuard>>;
}