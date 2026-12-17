//! 在发起调用的线程的管理器（manager）上创建一个宿主预留（host-reserved）的子代理。

use super::invocation::HostToolInvocationLookup;       // 实时 V2 工具查找的 opt-in 标记
use super::invocation::ToolInvocationContext;          // 单次工具调用句柄
use super::types::HostThreadSpawnReservation;          // 宿主线程 spawn 预留（容量/槽位）
use super::types::PreparedChildInheritance;            // 子代理继承相关（传给子代理的继承信息）
use crate::agent::control::AgentControlInit;           // agent 控制初始化（Provided 形式）
use crate::agent::control::PendingSpawn;               // 待完成的 spawn（用于 disarm 与成员准入）
use crate::agent::control::SpawnOwner;                 // spawn 所有者（Host / Controller）
use crate::agent::control::effective_spawn_config;     // 计算生效的 spawn 配置
use crate::agent::control::fresh_child_history_and_tools; // 新子代理的历史与工具
use crate::agent::control::inherited_exec_policy_for_parent; // 继承自父代理的 exec 策略
use crate::agent::history::prepare_forked_history;     // 准备 fork 的历史
use crate::agent::types::AgentMetadata;                // agent 元数据（ID、路径、昵称、角色）
use crate::agent::types::LiveAgent;                    // 存活的 agent 描述
use crate::codex_thread::CodexThread;                  // Core 线程
use crate::session::session::AppServerClientMetadata;  // App Server 客户端元数据
use crate::thread_manager::StartThreadOptions;         // 启动线程的选项
use crate::thread_spawn::ChildSpawnSettings;           // 子代理 spawn 设置
use crate::thread_spawn::ThreadSpawnError;             // 线程 spawn 错误
use crate::thread_spawn::ThreadSpawnResult;            // 线程 spawn 结果
use codex_history::InitialHistory;                     // 初始历史
use codex_protocol::AgentPath;                         // agent 路径
use codex_protocol::SessionId;                         // 会话 ID
use codex_protocol::error::AgentErrorContext;          // agent 错误上下文（用于附加错误标注）
use codex_protocol::error::CodexErr;                   // Core 统一错误
use codex_protocol::error::Result;                     // 结果类型
use codex_protocol::protocol::MultiAgentVersion;       // 多 agent 协议版本
use codex_protocol::protocol::ThreadSource;            // 线程来源（此处为 Subagent）
use std::sync::Arc;                                    // 原子引用计数

/// 准备 spawn 所需的输入：线程启动选项、继承信息与客户端元数据。
///
/// 流程：
/// 1. 获取本地 agent 运行时的启动准入（`admit_start`）并升级运行时状态；
/// 2. 解构 `ChildSpawnSettings`（config / source / options）；
/// 3. 读取父会话的继承指令；校验选项中的 environments 快照存在；
/// 4. 根据是否为 fork 模式，准备初始历史与动态工具：
///    - fork 模式：`prepare_forked_history` 生成历史与模式，动态工具为空；
///    - 非 fork：`fresh_child_history_and_tools` 生成模式与工具，历史为 `New`；
/// 5. 校验调用方线程仍在运行时中且为同一线程（指针相等），否则 `ThreadNotFound`；
/// 6. 计算继承的 exec 策略；
/// 7. 组装 `StartThreadOptions`（含 session_source、线程来源 Subagent、历史、工具、
///    禁用插件、MCP 扩展、prompt cache key 等）；
/// 8. 向线程扩展初始化数据中插入能力根与 `HostToolInvocationLookup`，
///    并设置继承环境；
/// 9. 读取客户端元数据，组装 `PreparedChildInheritance`。
async fn prepare_spawn_inputs(
    parent: &CodexThread,
    request: ChildSpawnSettings,
) -> Result<(
    StartThreadOptions,                // 线程启动选项
    PreparedChildInheritance,          // 继承信息
    AppServerClientMetadata,           // 客户端元数据
)> {
    // 获取本地 agent 运行时。
    let runtime = &parent.session.services.local_agent_runtime;
    // 申请启动准入（保证运行时允许启动新线程），并升级运行时状态。
    let _membership = runtime.admit_start()?;
    let state = runtime.upgrade()?;
    // 解构子代理 spawn 设置。
    let ChildSpawnSettings {
        config,
        source,
        options,
    } = request;
    // 调用方（父）线程 ID。
    let caller = parent.session.thread_id;
    // 读取父会话的继承指令。
    let instructions = parent.session.inherited_instructions().await;
    // 需要已捕获的环境快照；缺失则报错。
    let snapshot = options.environments.as_ref().ok_or_else(|| {
        CodexErr::InvalidRequest("prepared spawn requires captured environments".into())
    })?;
    // 根据是否 fork 模式准备初始历史、历史模式与动态工具。
    let (initial_history, history_mode, dynamic_tools) = if options.fork_mode.is_some() {
        // fork 模式：准备 fork 历史与模式，动态工具为空。
        let (history, mode) =
            prepare_forked_history(&state, &source, &options, &config, MultiAgentVersion::V2)
                .await
                .map_err(|error| error.with_agent_context(AgentErrorContext::ForkHistory))?;
        (history, mode, Vec::new())
    } else {
        // 非 fork 模式：生成新子代理的历史模式与工具，历史为 New。
        let (mode, tools) =
            fresh_child_history_and_tools(parent, &config, MultiAgentVersion::V2).await;
        (InitialHistory::New, mode, tools)
    };
    // 校验调用方线程仍在运行时中且为同一线程（指针相等）。
    if !std::ptr::eq(state.get_thread(caller).await?.as_ref(), parent) {
        return Err(CodexErr::ThreadNotFound(caller));
    }
    // 计算继承自父代理的 exec 策略。
    let exec_policy = inherited_exec_policy_for_parent(parent, &config).await;
    // 组装线程启动选项。
    let mut thread_options = StartThreadOptions {
        request_country: options.request_country,
        session_source: Some(source),
        // 线程来源标记为 Subagent。
        thread_source: Some(ThreadSource::Subagent),
        initial_history,
        history_mode,
        dynamic_tools,
        disabled_plugin_ids: options.disabled_plugin_ids,
        // 继承父会话的客户端 MCP 扩展。
        client_mcp_extensions: parent.session.services.client_mcp_extensions.clone(),
        // 继承 prompt cache key 策略。
        prompt_cache_key: parent
            .session
            .services
            .model_client
            .prompt_cache_key_policy(),
        ..StartThreadOptions::new(config)
    };
    // 将能力根插入线程扩展初始化数据。
    thread_options
        .thread_extension_init
        .insert(snapshot.selected_capability_roots());
    // 插入宿主工具调用查找标记，使子代理继承实时 V2 工具查找能力。
    thread_options
        .thread_extension_init
        .insert(HostToolInvocationLookup);
    // 设置继承的环境。
    thread_options.inherited_environments = options.environments;
    // 读取客户端元数据。
    let client_metadata = parent.session.app_server_client_metadata().await;
    // 组装继承信息。
    let inheritance = PreparedChildInheritance {
        // 是否把 service tier 传给子代理。
        spawn_service_tier: options.service_tier,
        instructions,
        exec_policy,
        // 继承 originator。
        originator: parent.session.originator().await,
        // 仅 fork 模式时记录 attachment 来源（父线程 ID）。
        attachment_source: options.fork_mode.is_some().then_some(caller),
    };
    Ok((thread_options, inheritance, client_metadata))
}

/// 在父线程上实际创建并启动一个宿主预留的子代理。
///
/// 流程：
/// 1. 准备 spawn 输入（线程选项、继承信息、客户端元数据）；
/// 2. 校验预留（reservation）与本次准备一致：
///    - 预留的 control 身份必须等于父会话 ID；
///    - 预留的 thread_id 不能等于调用方线程 ID；
///    - 由预留 thread_id 构造的 SessionId 不能等于父会话 ID；
///    否则返回 `Preparation` 错误；
/// 3. 再次获取启动准入并升级运行时；检查预留的 thread_id 是否已在运行，
///    若已在运行则返回 `InvalidRequest`；
/// 4. 设置 `reserved_thread_id`，并注入预留携带的准入/用量记账扩展；
/// 5. 调用 `spawn_host_child_thread` 实际创建子代理（错误附加 ChildStartup 上下文）；
/// 6. 构造 `PendingSpawn`（Host 所有者）；发出线程就绪生命周期事件、
///    子代理会话开始事件；若为 fork 则确保 rollout 物化；
/// 7. 计算生效配置与 agent 状态；在持有调用锁的前提下 disarm 待完成 spawn；
/// 8. 通知线程已创建，并返回 `ThreadSpawnResult`（含 LiveAgent 元数据、配置、任务名）。
pub(super) async fn create_spawn(
    parent: &CodexThread,
    invocation: &ToolInvocationContext,
    request: ChildSpawnSettings,
    task_name: AgentPath,
    reservation: HostThreadSpawnReservation,
) -> std::result::Result<ThreadSpawnResult, ThreadSpawnError> {
    // 准备 spawn 输入。
    let (mut options, inheritance, client_metadata) =
        Box::pin(prepare_spawn_inputs(parent, request)).await?;
    let caller = parent.session.thread_id;
    let session_id = parent.session.session_id();
    // 校验预留与本次准备是否一致。
    if reservation.control.identity() != session_id
        || reservation.thread_id == caller
        || SessionId::from(reservation.thread_id) == session_id
    {
        return Err(ThreadSpawnError::Preparation(
            "reservation does not match prepared child".into(),
        ));
    }
    // 再次获取启动准入并升级运行时。
    let runtime = &parent.session.services.local_agent_runtime;
    let membership = runtime.admit_start()?;
    let state = runtime.upgrade()?;
    // 若预留的线程 ID 已在运行，则报错。
    if state
        .threads
        .read()
        .await
        .contains_key(&reservation.thread_id)
    {
        return Err(CodexErr::InvalidRequest(format!(
            "thread {} is already running",
            reservation.thread_id,
        ))
        .into());
    }
    // 设置预留的线程 ID。
    options.reserved_thread_id = Some(reservation.thread_id);
    // 注入预留携带的回合准入扩展（若存在）。
    if let Some(admission) = reservation.turn_admission {
        options.thread_extension_init.insert(admission);
    }
    // 注入预留携带的用量记账扩展（若存在）。
    if let Some(accounting) = reservation.usage_accounting {
        options.thread_extension_init.insert(accounting);
    }
    // 实际创建宿主子代理线程（错误附加 ChildStartup 上下文）。
    let child = state
        .spawn_host_child_thread(
            options,
            AgentControlInit::Provided {
                control: reservation.control,
                runtime: runtime.clone(),
            },
            caller,
            inheritance,
        )
        .await
        .map_err(|error| error.with_agent_context(AgentErrorContext::ChildStartup))?;
    // 构造待完成的 spawn（Host 所有者），用于后续 disarm。
    let pending = PendingSpawn::new(
        Arc::clone(&state),
        child.thread_id,
        membership,
        SpawnOwner::Host,
    );
    // 发出线程就绪生命周期事件。
    child.thread.emit_thread_ready_lifecycle().await;
    // 发出子代理会话开始事件（非恢复创建）。
    child
        .thread
        .emit_subagent_session_started(client_metadata, /*resumed_created_at*/ None)
        .await;
    // 若为 fork 来源，确保 rollout 已物化。
    if child.session_configured.forked_from_id.is_some() {
        child.thread.ensure_rollout_materialized().await;
    }
    // 计算生效的 spawn 配置。
    let config = effective_spawn_config(&child.thread).await?;
    // 读取 agent 状态。
    let status = child.thread.io.agent_status.borrow().clone();
    // 在持有调用锁的前提下 disarm 待完成 spawn（确保调用仍活跃）。
    let _active = invocation.lock_active()?;
    let _membership = pending.disarm();
    // 通知线程已创建。
    state.notify_thread_created(child.thread_id);
    // 返回 spawn 结果。
    Ok(ThreadSpawnResult {
        agent: LiveAgent {
            thread_id: child.thread_id,
            metadata: AgentMetadata {
                agent_id: Some(child.thread_id),
                agent_path: Some(task_name.clone()),
                agent_nickname: child.thread.session_source.get_nickname(),
                agent_role: child.thread.session_source.get_agent_role(),
            },
            status,
        },
        config,
        task_name,
    })
}

#[cfg(test)]
#[path = "spawn_tests.rs"]                          // 测试模块位于同目录的 spawn_tests.rs
mod tests;