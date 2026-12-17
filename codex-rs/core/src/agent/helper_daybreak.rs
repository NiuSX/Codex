//! 账户绑定的 Daybreak 意图，用于原生子代理（native helpers）与存活目标（live goals）。

pub(crate) mod goal;                                   // 目标（goal）相关的 Daybreak 逻辑
pub(crate) mod turn;                                   // 回合（turn）相关的 Daybreak 逻辑

use crate::session::session::Session;                  // 会话
use crate::session::turn_context::TurnContext;         // 回合上下文
use codex_login::AuthOwner;                            // 认证所有者（账户标识）
use codex_protocol::openai_models::SavedDaybreakChoice; // 已保存的 Daybreak 选择
use codex_thread_store::PendingDaybreakPreference;     // 待处理的 Daybreak 偏好（持久化）
use codex_thread_store::ThreadStoreError;              // 线程存储错误

/// 登记（Enrollment）是局部的：要么来自新根（fresh root），要么来自在派生时被接纳的原生子代理。
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Enrollment {
    /// 根（root）会话。
    Root,
    /// 原生子代理（native helper）。
    NativeHelper,
}

/// 请求让一个推测性的根（speculative root）退出传播实验（propagation experiment）。
pub(crate) struct PreventRootEnrollment;

/// 已保存的选择，以及观察到该选择时所使用的账户。
#[derive(Clone, Debug)]
pub(crate) struct SavedIntent {
    /// 选择结果：`Ok` 为已解析的 Daybreak 选择，`Err` 为读取错误信息。
    pub(crate) choice: Result<SavedDaybreakChoice, String>,
    /// 观察到该选择时的账户所有者。
    pub(crate) owner: AuthOwner,
}

/// 获取符合条件的所有者（AuthOwner）。
///
/// 条件：
/// 1. 认证管理器中存在**缓存**的认证信息；
/// 2. 该认证是 ChatGPT 认证（`is_chatgpt_auth`）；
/// 3. 能为其解析出 `AuthOwner`。
///
/// 任一条件不满足则返回 `None`。
pub(crate) fn eligible_owner(session: &Session) -> Option<AuthOwner> {
    let manager = &session.services.auth_manager;
    // 读取缓存认证，并过滤出 ChatGPT 认证。
    let credential = manager
        .auth_cached()
        .filter(codex_login::CodexAuth::is_chatgpt_auth)?;
    // 为该凭据解析 AuthOwner。
    manager.auth_owner_for(&credential)
}

/// 计算“派生（spawning）”时的 Daybreak 意图。
///
/// 参数：
/// - `parent`：父会话（用于读取已保存的选择）；
/// - `turn`：当前回合上下文（用于读取已缓存的意图与 provider 信息）；
/// - `enrollment`：登记类型（Root / NativeHelper）；
/// - `spawn_owner`：派生时使用的账户所有者（可选）。
///
/// 逻辑：
/// 1. 若没有 `spawn_owner`，直接返回 `None`；
/// 2. 若模型 provider 不是 OpenAI 第一方，或 provider 未走第一方认证路径，返回 `None`；
/// 3. 若登记类型为 `NativeHelper`：直接继承当前回合扩展数据中已记录的 `SavedIntent`
///    （嵌套派生继承发送回合的选择，即便 spawn 选项独立转发了具体覆盖）；
/// 4. 否则（Root）：读取已保存的选择：
///    - `Ok(Some(enabled))` → 构造选择；
///    - `Ok(None)` → 没有保存的选择，返回 `None`；
///    - `Err(error)` → 保留错误；
///    然后用 `spawn_owner` 组装 `SavedIntent` 返回。
pub(crate) async fn spawning_intent(
    parent: &Session,
    turn: &TurnContext,
    enrollment: &Enrollment,
    spawn_owner: Option<&AuthOwner>,
) -> Option<SavedIntent> {
    // 无所有者则无意图。
    let owner = spawn_owner?;
    // 仅 OpenAI 第一方 provider 才适用。
    if turn.config.model_provider_id != codex_model_provider_info::OPENAI_PROVIDER_ID
        || !codex_model_provider::provider_uses_first_party_auth_path(turn.provider.info())
    {
        return None;
    }
    // 原生子代理：继承发送回合已记录的意图。
    if *enrollment == Enrollment::NativeHelper {
        // 嵌套派生继承发送回合记录的选择，即便 spawn 选项中独立转发了具体覆盖。
        return turn
            .extension_data
            .get::<SavedIntent>()
            .map(|intent| intent.as_ref().clone());
    }
    // 根：从会话读取已保存选择。
    let choice = match saved_choice(parent).await {
        // 有保存的选择：包装为 Ok。
        Ok(Some(enabled)) => Ok(SavedDaybreakChoice::from(Some(enabled))),
        // 无保存的选择：不产生意图。
        Ok(None) => return None,
        // 读取出错：保留错误。
        Err(error) => Err(error),
    };
    Some(SavedIntent {
        choice,
        owner: owner.clone(),
    })
}

/// 读取某会话已保存的 Daybreak 选择。
///
/// 返回：
/// - `Ok(Some(bool))`：已解析出的选择（true/false）；
/// - `Ok(None)`：无存活线程句柄，或没有可解析的偏好；
/// - `Err(String)`：读取过程中出错（错误信息包含线程 ID）。
///
/// 解析逻辑：
/// 1. 从线程存储读取“待处理偏好”（`PendingDaybreakPreference`）；读取出错则包装错误返回；
/// 2. 若会话没有存活线程句柄，返回 `Ok(None)`；
/// 3. 通过存活句柄读取线程元数据（不包含归档、不包含历史）：
///    - 成功：取 `daybreak_enabled`（可能为 `None`）；
///    - `ThreadNotFound` 或“读取时缺失”类错误：视为 `None`（存活句柄已选择该线程，
///      以类型化的“未找到”响应处理）；
///    - 其他错误：包装为读取错误返回；
/// 4. 用 `pending.resolve(stored)` 合并“待处理偏好”与“已存储值”，得到最终结果。
pub(crate) async fn saved_choice(session: &Session) -> Result<Option<bool>, String> {
    let thread_id = session.thread_id();
    // 统一的读取错误构造闭包（包含线程 ID 便于诊断）。
    let read_error =
        |error| format!("Could not read the Daybreak preference for thread {thread_id}: {error}");
    // 读取待处理的 Daybreak 偏好。
    let pending =
        PendingDaybreakPreference::read(session.services.thread_store.as_ref(), thread_id)
            .await
            .map_err(read_error)?;
    // 无存活线程句柄时无法读取存储值，直接返回 None。
    let Some(live) = session.live_thread() else {
        return Ok(None);
    };
    // 通过存活句柄读取线程元数据，取已存储的 daybreak_enabled。
    let stored = match live
        .read_thread(
            /*include_archived*/ false, /*include_history*/ false,
        )
        .await
    {
        Ok(thread) => thread.daybreak_enabled,
        // 存活句柄已经为该线程选择了类型化的“未找到”响应。
        Err(error)
            if matches!(error, ThreadStoreError::ThreadNotFound { .. })
                || error.is_missing_for_read(thread_id) =>
        {
            None
        }
        // 其他读取错误：包装返回。
        Err(error) => return Err(read_error(error)),
    };
    // 合并待处理偏好与已存储值，得到最终选择。
    Ok(pending.resolve(stored))
}