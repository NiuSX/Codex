//! 将观测到的推理开销（inference spending）交由一个宿主拥有的记账权威（accounting authority）处理。

use codex_protocol::ThreadId;                          // 线程 ID
use codex_protocol::error::Result;                     // 结果类型（Core 统一错误）
use codex_protocol::protocol::TokenUsage;              // token 用量（可能包含 rollouts 预算单位）
use futures::future::BoxFuture;                        // 装箱的异步 future，便于 trait 对象化

/// 为单次模型响应（包括压缩 compaction）上报的开销。
#[derive(Clone, Debug, PartialEq)]
pub struct AgentUsageReport {
    /// 所属线程 ID。
    pub thread_id: ThreadId,
    /// 所属回合 ID。
    pub turn_id: String,
    /// **单次响应**的用量，而非累计总量。
    /// 远程适配器（remote adapters）必须显式携带 `codex_rollout_budget_units`，
    /// 因为 `TokenUsage` 在序列化时会跳过该字段。
    pub usage: Option<TokenUsage>,
    /// 同步后置钩子（post-hook）贡献的预算单位，独立于提供者的用量。
    pub additional_budget_units: f64,
}

/// 每种决策都表示宿主**已记录**所上报的开销。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageAccountingDecision {
    /// 继续（预算未耗尽）。
    Continue,
    /// 不要再在本本地 rollout 树中启动更多工具处理器；已在运行的工作继续。
    Exhausted,
    /// 在记录该响应的输出与用量后，用 `SessionBudgetExceeded` 使该上报响应失败。
    /// 后台压缩（background compaction）只会让其自身作业失败；后续回合与对等线程仍可继续。
    ExhaustedForTurn,
}

/// 替代本运行时的 `AgentControl::record_usage` 与原生 rollout 预算提醒。
///
/// 使用要点：
/// - 应在宿主拥有的启动之前，在线程扩展数据中安装一个 `Arc<dyn AgentUsageAccounting>`；
/// - 通过上下文贡献者（context contributors）提供提醒上下文；
/// - Core 会 await 每一次上报；
/// - 宿主负责预算策略、超时、仅上报重试（report-only retries）、上报 ID、
///   去重（deduplication）与恢复（recovery）；
/// - 一个回合可能发出**多次**上报；线程/回合 ID 只提供归属（attribution），
///   并非唯一计费标识；
/// - `Err` 可能使接受状态未知，并导致**不可重试**的失败，且**不会**触发推理重试或
///   Local 回退；
/// - 不完整的响应会保留其原始错误；后台压缩错误只使该作业失败；
/// - 本回调既**不预留**未来开销，也**不中断**树中的其他 agent。
pub trait AgentUsageAccounting: Send + Sync {
    /// 上报一次用量（开销），并返回宿主记账后的决策。
    ///
    /// 返回的 future 解析为 `Result<UsageAccountingDecision>`：
    /// - `Ok(decision)`：宿主已记录开销，决策指示继续/耗尽/本回合耗尽；
    /// - `Err(_)`：上报失败（可能接受状态未知）。
    fn report_usage(
        &self,
        report: AgentUsageReport,
    ) -> BoxFuture<'_, Result<UsageAccountingDecision>>;
}