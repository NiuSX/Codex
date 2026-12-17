//! 在既有的运行时配置边界上，选择宿主拥有的共享 service-tier 状态。

use crate::agent::api::AgentConfigUpdate;              // agent 配置更新（此处关注 ServiceTier 变体）
use crate::agent::host::AgentRuntimeServices;          // 运行时协调服务（Controller / Host）
use crate::session::session::Session;                  // 会话
use codex_protocol::SessionId;                         // 会话 ID
use futures::FutureExt;                                // 提供 `.shared()` 等 Future 扩展方法
use futures::future::BoxFuture;                        // 装箱的异步 future
use futures::future::Shared;                           // 可被多处等待的共享 future（结果可克隆）

/// 本地接受（acceptance）的凭据类型：
/// 一个可被多处等待的共享 future，解析为 `Result<(), String>`——
/// `Ok(())` 表示本地已接受，`Err(msg)` 表示接受未确认并携带面向调用方的安全消息。
pub(crate) type ServiceTierAcceptance = Shared<BoxFuture<'static, Result<(), String>>>;

/// 宿主对“在一个 agent 会话内共享的 service tier”的视图。
///
/// 使用要点：
/// - 应在启动之前，在线程扩展数据中安装一个 `Arc<dyn AgentServiceTier>`；
/// - 带有提供者的宿主拥有子代理会**拒绝**显式的每回合 tier 覆盖；
/// - 没有提供者的宿主拥有运行时会保留其配置的 tier，且不传播共享 tier 更新；
/// - Controller 拥有的运行时使用其 controller；
/// - Core 在准备（preparation）与步骤捕获（step capture）期间会 await 读取；
///   宿主可以从缓存中作答；
/// - 跨运行时传播与恢复由宿主负责；
/// - 在更新到达某个运行时之前，其 `current` 可能返回**旧的** tier；
/// - 子代理会在既有的准备与步骤边界读取最新值；更新**不会**改变已在途（in flight）的请求；
/// - `None` 表示恢复默认 tier。
pub trait AgentServiceTier: Send + Sync {
    /// 读取当前 tier（`None` 表示默认 tier）。
    fn current(&self) -> BoxFuture<'_, Option<String>>;

    /// 按调用顺序移交已提交的 tier，并返回一个用于本地接受的凭据（receipt）。
    ///
    /// 约束与语义：
    /// - Core 会在其提交锁（commit locks）下调用此方法：移交必须**快速且非阻塞**；
    /// - 更新应独立于凭据被驱动：丢弃凭据只会取消等待，不会取消更新本身；
    /// - Core 在状态锁与注册表锁**之外**等待；
    /// - `Ok(())` 确认本地已接受；
    /// - `Err` 表示接受未确认，并携带面向调用方的安全消息；Core 会在显式的
    ///   线程设置回复（thread settings reply）中呈现该消息；
    /// - 在 Core 观察到失败的凭据后，后续带回复的设置请求可以**再次**移交同一 tier；
    ///   宿主必须保持提交顺序，并容忍重复移交（repeated handoffs）。
    fn update(&self, service_tier: Option<String>) -> BoxFuture<'static, Result<(), String>>;
}

/// 判断某个会话的宿主子代理是否使用共享 service tier。
///
/// 条件：
/// 1. 运行时为 `Host` 且配置了 `service_tier` 提供者；
/// 2. 会话是子代理（即 `session_id != thread_id` 对应的会话 ID）——
///    根会话的 `session_id` 等于由 `thread_id` 构造的会话 ID，子代理则不同。
pub(crate) fn host_child_uses_shared_service_tier(session: &Session) -> bool {
    matches!(&session.agent_runtime, AgentRuntimeServices::Host(services) if services.service_tier.is_some())
        && session.session_id() != SessionId::from(session.thread_id())
}

/// 获取当前生效的 service tier。
///
/// 按运行时类型分派：
/// - `Controller`：取自 controller 的 `agent_control.service_tier()`；
/// - `Host`：若配置了 `service_tier` 提供者，则 await 其 `current()`；
///   否则回退到传入的 `configured_service_tier`（配置的 tier）。
pub(crate) async fn service_tier(
    session: &Session,
    configured_service_tier: Option<String>,
) -> Option<String> {
    match &session.agent_runtime {
        // Controller 路径：使用 controller 的 tier。
        AgentRuntimeServices::Controller => session.services.agent_control.service_tier(),
        // Host 路径：有提供者则读取其当前值，否则使用配置值。
        AgentRuntimeServices::Host(services) => match &services.service_tier {
            Some(provider) => provider.current().await,
            None => configured_service_tier,
        },
    }
}

/// 传播一次配置更新，并在需要时返回本地接受的凭据。
///
/// 分派逻辑：
/// - `Controller`：交给 `agent_control.propagate_config_update(update)` 处理，
///   不返回凭据（返回 `None`）；
/// - `Host`：
///   - 只有**根**才能发布共享设置：通过比较 `session_id` 与 `thread_id` 判断，
///     因为分离的子代理可能没有结构化的父 ID；非根直接返回 `None`；
///   - 从更新中取出 `ServiceTier(tier)`；若未配置 `service_tier` 提供者则返回 `None`；
///   - 调用提供者的 `update(tier)` 并用 `.shared()` 转为可多处等待的凭据返回。
pub(crate) fn propagate_config_update(
    session: &Session,
    update: AgentConfigUpdate,
) -> Option<ServiceTierAcceptance> {
    match &session.agent_runtime {
        // Controller 路径：直接交给 agent_control 传播，无凭据返回。
        AgentRuntimeServices::Controller => {
            session
                .services
                .agent_control
                .propagate_config_update(update);
            None
        }
        // Host 路径。
        AgentRuntimeServices::Host(services) => {
            // 只有根能发布共享设置。比较 session 与 thread ID，
            // 因为分离的子代理可能没有结构化的父 ID。
            if session.session_id() != SessionId::from(session.thread_id()) {
                return None;
            }
            // 仅处理 ServiceTier 更新；无提供者则返回 None。
            let AgentConfigUpdate::ServiceTier(tier) = update;
            Some(services.service_tier.as_ref()?.update(tier).shared())
        }
    }
}