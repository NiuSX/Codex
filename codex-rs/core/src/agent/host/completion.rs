//! 让嵌入方（embedding）观察已完成的 agent 工作，用于宿主托管的结果投递。

use futures::future::BoxFuture;                        // 装箱的异步 future，便于 trait 对象化

use crate::agent::api::AgentTurnOutcome;               // 回合结果（已完成 agent 工作的结果）

/// 观察可进行原生父级结果投递（native parent result delivery）的回合结果。
///
/// 使用要点：
/// - 对每个要观察的线程（包括冷恢复 cold resume 场景），在
///   `StartThreadOptions::thread_extension_init` 中安装一个
///   `Arc<dyn AgentTurnOutcomeReporter>`；
/// - 原生父级通知（native parent notifications）与本报告器相互独立；
/// - Core 在发出终止回合事件（terminal turn event）之后 **await** 该回调；
/// - 优雅关闭（graceful shutdown）在运行线程停止钩子（thread-stop hooks）之前，
///   会等待未完成的中转（outstanding handoffs）；
/// - 应尽快把工作移交（hand off）给宿主托管的投递逻辑；
///   在回调内部等待本线程关闭会导致**死锁**；
/// - 传输（transport）与重试（retries）由宿主负责；
/// - 嵌入方可以从其线程元数据中提供会话 ID（session ID）。
pub trait AgentTurnOutcomeReporter: Send + Sync {
    /// 上报一个已完成的回合结果。
    ///
    /// 返回的 future 在 Core 等待该回调时被驱动完成；
    /// 实现应尽快把结果移交给宿主托管的投递逻辑，避免阻塞。
    fn report(&self, outcome: AgentTurnOutcome) -> BoxFuture<'_, ()>;
}