//! Keeps shared rollout-budget accounting and reminder state behind the controller.
//! Callers acknowledge a reminder only after it has been added to conversation history.
//! 将共享的 rollout 预算记账和提醒状态封装在控制器之后。
//! 调用方只有在提醒已被加入对话历史之后，才确认该提醒。

use super::LocalAgentControl;
use crate::rollout_budget::RolloutBudgetReminder;
use codex_protocol::ThreadId;
use codex_protocol::error::Result as CodexResult;
use codex_protocol::protocol::TokenUsage;

impl LocalAgentControl {
    /// 记录 rollout 预算的使用量（token 用量与 hook 单位）。
    pub(crate) fn record_rollout_budget_usage(
        &self,
        usage: Option<&TokenUsage>,
        hook_units: f64,
    ) -> CodexResult<()> {
        // The caller keeps a consumed response even when its bill stops new work.
        // 即使该账单会阻止新的工作，调用方仍保留已消费的响应。
        self.runtime.rollout_budget.record_usage(usage, hook_units)
    }

    /// 获取指定线程与窗口下待发送的预算提醒（若存在）。
    pub(crate) fn pending_budget_reminder(
        &self,
        thread_id: ThreadId,
        window_id: &str,
    ) -> Option<RolloutBudgetReminder> {
        self.runtime
            .rollout_budget
            .pending_reminder(thread_id, window_id)
    }

    /// 将指定线程与窗口下的预算提醒标记为已送达。
    pub(crate) fn mark_budget_reminder_delivered(
        &self,
        thread_id: ThreadId,
        window_id: &str,
        reminder: RolloutBudgetReminder,
    ) {
        self.runtime
            .rollout_budget
            .mark_reminder_delivered(thread_id, window_id, reminder);
    }
}