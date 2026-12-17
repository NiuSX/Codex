//! 宿主提供的根（root）授权证据，用于 Guardian 对分离（detached）agent 的审查。

use crate::GuardianRootSnapshot;                       // 根运行时（root runtime）的快照（含授权证据）
use codex_protocol::error::Result;                     // 结果类型（Core 统一错误）
use futures::future::BoxFuture;                        // 装箱的异步 future，便于 trait 对象化

/// 为当前宿主拥有的子运行时（host-owned child runtime）读取根授权证据。
///
/// 使用要点：
/// - 应在启动或恢复（resume）之前，通过线程扩展（thread extensions）安装此提供者；
/// - 每次读取都必须从**同一个可信快照**中捕获：
///   - 根运行时 ID（root runtime ID）、
///   - 历史（history）、
///   - 授权修订版本（authorization revisions）、
///   - 完整性（completeness）、
///   - 请求候选（request candidates）；
/// - 若根无法读取，则返回错误；
/// - 重复读取可能会观察到新的修订版本，或观察到被替换的根运行时（replacement root runtime）。
///
/// 新鲜度（freshness）是**尽力而为（best effort）**的：
/// - 根撤销（root revocation）只有在 Guardian 观察到更新后的证据时，才可能影响子代理的审查；
/// - 若审查准备（review preparation）与校验（validation）都读取到同一个较旧的修订版本，
///   Guardian 仍可能批准该操作；
/// - 之后的更新**不会撤回**已经返回的批准（approval）。
pub trait AgentGuardianContext: Send + Sync {
    /// 读取根授权快照。
    ///
    /// 返回的 future 解析为 `Result<GuardianRootSnapshot>`：
    /// - `Ok(snapshot)`：成功读取到同一可信快照中的完整根授权证据；
    /// - `Err(_)`：根无法读取，返回错误。
    fn root_snapshot(&self) -> BoxFuture<'_, Result<GuardianRootSnapshot>>;
}