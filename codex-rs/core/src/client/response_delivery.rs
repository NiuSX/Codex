//! 结算已完成的响应，并根据配置的处理模式释放输出。

use crate::client_common::ChargePosting;               // 计费投递状态（Posted / PostedTurnExhausted 等）
use crate::client_common::ResponseEvent;               // 响应事件
use crate::client_common::SamplingEvent;               // 采样事件（事件 + 计费/钩子输出）
use crate::hook_runtime::sampling::SamplingAttempt;    // 一次采样尝试（含后置钩子与取消令牌）
use codex_api::ApiError;                               // API 错误
use codex_hooks::ModelRequestHookEvent;                // 模型请求钩子事件（完成/失败）
use codex_protocol::error::CodexErr;                   // Core 统一错误
use codex_protocol::error::CodexErrorDetails;          // 错误详情（用于识别预算超限）
use codex_protocol::error::Result;                     // 结果类型
use std::sync::Arc;                                    // 原子引用计数
use std::sync::atomic::AtomicBool;                     // 原子布尔（结算是否已开始）
use std::sync::atomic::Ordering;                       // 原子内存序
use tokio::sync::mpsc;                                 // 多生产者单消费者通道

/// 最多缓冲的响应事件数量（约 64K 上限）。
const MAX_BUFFERED_EVENTS: usize = 65_535;

/// 响应投递状态：负责决定事件是直接透传、被暂存（hold）还是触发结算（settlement）。
#[derive(Default)]
pub(super) struct ResponseDelivery {
    /// 一次采样尝试（可为空，表示无钩子/无结算需求）。
    attempt: Option<SamplingAttempt>,
    /// 被暂存的响应事件（待结算后按序释放）。
    held: Vec<ResponseEvent>,
    /// 结算是否已开始（供外部观察）。
    pub(super) settlement_started: Arc<AtomicBool>,
    /// 结算所需的会话与回合上下文（存在即表示需要结算）。
    settlement: Option<(
        Arc<crate::session::session::Session>,
        Arc<crate::session::turn_context::TurnContext>,
    )>,
}

impl ResponseDelivery {
    /// 构造投递对象：取出 `attempt`（通过 `take` 转移所有权），初始化暂存列表与结算状态。
    pub(super) fn new(
        attempt: &mut Option<SamplingAttempt>,
        settlement: Option<(
            Arc<crate::session::session::Session>,
            Arc<crate::session::turn_context::TurnContext>,
        )>,
    ) -> Self {
        Self {
            attempt: attempt.take(),
            held: Vec::new(),
            settlement_started: Default::default(),
            settlement,
        }
    }

    /// 判断：再接收该事件是否会导致缓冲区溢出。
    ///
    /// 条件：已暂存数量达到上限，**且**该事件是会被暂存（hold）的类型。
    pub(super) fn would_overflow(
        &self,
        event: &std::result::Result<ResponseEvent, ApiError>,
    ) -> bool {
        self.held.len() >= MAX_BUFFERED_EVENTS && event.as_ref().is_ok_and(|item| self.holds(item))
    }

    /// 判断某事件是否应被暂存（hold）。
    ///
    /// 规则：
    /// - `Completed` 与 `SafetyBuffering` 不暂存（它们触发结算/直接通过）；
    /// - 其余事件在“存在结算上下文且处理模式为 `AfterCompleteResponse`”时才暂存。
    fn holds(&self, item: &ResponseEvent) -> bool {
        !matches!(
            item,
            ResponseEvent::Completed { .. } | ResponseEvent::SafetyBuffering(_)
        ) && self.settlement.as_ref().is_some_and(|(_, turn)| {
            turn.config.response_process_mode
                == codex_config::config_toml::ResponseProcessMode::AfterCompleteResponse
        })
    }

    /// 发送或暂存一个事件；当回合已停止接收本次尝试输出时返回 false。
    ///
    /// 处理路径：
    /// 1. 若既无 `attempt` 也无 `settlement`（透传模式）：直接发送，返回是否成功；
    /// 2. 否则根据事件类型确定“报告”：
    ///    - `Completed` → `ModelRequestHookEvent::completed`；
    ///    - `Err` → `ModelRequestHookEvent::failed`；
    ///    - 需要暂存的 Ok 事件 → 压入 `held`，返回 true；
    ///    - 其他 Ok 事件 → 直接发送；
    /// 3. 若有 `attempt`：启动后置钩子，并在 `select!` 中等待（优先检查发送端关闭或 owner 取消）；
    /// 4. 取走 `attempt`，构造终止事件（携带钩子输出），调用 `release` 释放；
    /// 5. 释放出错时，把错误作为事件发送。
    pub(super) async fn send_or_hold(
        &mut self,
        event: Result<ResponseEvent>,
        tx: &mpsc::Sender<SamplingEvent>,
    ) -> bool {
        // 透传模式：无 attempt 且无 settlement。
        let passthrough = self.attempt.is_none() && self.settlement.is_none();
        if passthrough {
            return tx.send(event.into()).await.is_ok();
        }
        // 根据事件类型确定钩子报告事件。
        let report = match &event {
            Ok(ResponseEvent::Completed {
                response_id,
                token_usage,
                ..
            }) => ModelRequestHookEvent::completed(response_id, token_usage.as_ref()),
            Err(error) => ModelRequestHookEvent::failed(error),
            Ok(item) if self.holds(item) => {
                // 需要暂存：压入 held 并返回（不触发结算）。
                if let Ok(item) = event {
                    self.held.push(item);
                }
                return true;
            }
            Ok(_) => return tx.send(event.into()).await.is_ok(),
        };
        // 启动后置钩子（若有 attempt）。
        let hooks = self.attempt.as_mut().and_then(|attempt| {
            let owner = attempt.owner_cancellation.clone();
            attempt.start_post_hooks(report).map(|hooks| (owner, hooks))
        });
        // 等待钩子完成；期间若发送端关闭或 owner 取消则返回 false。
        let hook_output = if let Some((owner, hooks)) = hooks {
            tokio::select! {
                biased;
                () = tx.closed() => return false,
                () = owner.cancelled() => return false,
                output = hooks => output,
            }
        } else {
            Default::default()
        };
        // 取走 attempt（后续不再重复）。
        self.attempt = None;
        // 构造终止事件（携带钩子输出）。
        let terminal = SamplingEvent {
            event,
            hook_output: crate::client_common::SamplingCharge {
                hooks: hook_output,
                ..Default::default()
            },
        };
        // 释放（结算 + 释放暂存事件 + 发送终止事件）。
        let released = self.release(terminal, tx).await;
        match released {
            Ok(delivered) => delivered,
            Err(error) => tx.send(Err(error).into()).await.is_ok(),
        }
    }

    /// 释放（结算并发送）终止事件与暂存事件。
    ///
    /// 步骤：
    /// 1. 若存在结算上下文且终止事件为 `Completed`，标记 `settlement_started = true`；
    /// 2. 若存在结算上下文且终止事件为 `Completed`：
    ///    - 构造采样用量（provider 用量 + 钩子计费）；
    ///    - 调用 `record_rollout_budget_usage` 记账：
    ///      - 成功 → `Posted`；
    ///      - `SessionBudgetExceeded` → `PostedTurnExhausted`；
    ///      - 其他错误 → 返回该错误；
    ///    - 将计费状态写回终止事件；
    /// 3. 若终止事件为 Ok：按序发送所有暂存事件（发送失败则返回 Ok(false)）；
    /// 4. 发送终止事件，返回是否成功。
    async fn release(
        &mut self,
        mut terminal: SamplingEvent,
        tx: &mpsc::Sender<SamplingEvent>,
    ) -> Result<bool> {
        // 标记结算已开始（仅当有结算上下文且为 Completed）。
        if self.settlement.is_some()
            && matches!(terminal.event, Ok(ResponseEvent::Completed { .. }))
        {
            self.settlement_started.store(true, Ordering::Release);
        }
        // 存在结算上下文且为 Completed：记账。
        if let Some((session, turn)) = &self.settlement
            && let Ok(ResponseEvent::Completed { token_usage, .. }) = &terminal.event
        {
            let mut usage = crate::client_common::SamplingUsage {
                provider: token_usage.clone(),
                charge: std::mem::take(&mut terminal.hook_output),
            };
            // 记录 rollout 预算用量，并按结果设置计费投递状态。
            usage.charge.posting = match session
                .record_rollout_budget_usage(&turn.sub_id, &usage)
                .await
            {
                Ok(()) => ChargePosting::Posted,
                Err(error)
                    if matches!(error.details(), CodexErrorDetails::SessionBudgetExceeded) =>
                {
                    ChargePosting::PostedTurnExhausted
                }
                Err(error) => return Err(error),
            };
            terminal.hook_output = usage.charge;
        }
        // 若终止事件成功，先按序释放所有暂存事件。
        if terminal.event.is_ok() {
            for item in std::mem::take(&mut self.held) {
                if tx.send(Ok(item).into()).await.is_err() {
                    return Ok(false);
                }
            }
        }
        // 发送终止事件。
        Ok(tx.send(terminal).await.is_ok())
    }

    /// 流在 `response.completed` 之前关闭（EOF）时的收尾处理。
    ///
    /// 若有 `attempt`：启动一个“失败”后置钩子（错误为 Stream 提前关闭），
    /// 并等待其完成（期间若发送端关闭或 owner 取消则跳过等待）。
    pub(super) async fn finish_eof(&mut self, tx: &mpsc::Sender<SamplingEvent>) {
        let Some(mut attempt) = self.attempt.take() else {
            return;
        };
        let owner = attempt.owner_cancellation.clone();
        if let Some(hooks) = attempt.start_post_hooks(ModelRequestHookEvent::failed(
            &CodexErr::Stream("stream closed before response.completed".into()),
        )) {
            tokio::select! {
                biased;
                () = tx.closed() => {}
                () = owner.cancelled() => {}
                _ = hooks => {}
            }
        }
    }
}