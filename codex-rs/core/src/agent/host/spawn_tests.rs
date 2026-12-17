#![cfg(test)]                                          // 整个模块仅在测试配置下编译

//! 测试同一管理器（same-manager）下的子代理绑定与工具调用生命周期。

use crate::CodexThread;                                // Core 线程
use crate::ConfigRefreshOutcome;                       // 配置刷新结果
use crate::HostThreadSpawnReservation;                 // 宿主线程 spawn 预留
use crate::HostToolInvocationLookup;                   // 实时 V2 工具查找的 opt-in 标记
use crate::ThreadManager;                              // 线程管理器
use crate::agent::host::InvocationReservation;         // 工具调用 ID 预留
use crate::config::ConfigBuilder;                      // 配置构建器
use crate::thread_manager::StartThreadOptions;         // 启动线程选项
use crate::thread_spawn::ThreadCreateRequest;          // 线程创建请求
use crate::thread_spawn::ThreadSpawnError;             // 线程 spawn 错误
use crate::tools::context::ToolCallSource;             // 工具调用来源
use crate::tools::context::ToolInvocation;             // 工具调用
use crate::tools::context::ToolPayload;                // 工具负载
use codex_config::ScopedSkillsConfig;                  // 作用域技能配置
use codex_config::test_support::CloudConfigBundleFixture; // 云配置包测试夹具（含企业要求）
use codex_exec_server::ExecServerError;                // exec server 错误
use codex_exec_server::RemoteEnvironmentOptions;       // 远程环境选项
use codex_execpolicy::Decision;                        // exec 策略决策（Allow/Forbidden 等）
use codex_features::Feature;                           // 特性开关
use codex_login::CodexAuth;                            // 认证信息
use codex_protocol::ThreadId;                          // 线程 ID
use codex_protocol::approvals::ExecPolicyAmendment;    // exec 策略修正（追加允许的前缀）
use codex_protocol::protocol::EnvironmentConfigState;  // 环境配置状态（Pending 等）
use codex_tools::ToolName;                             // 工具名称
use pretty_assertions::assert_eq;                      // 更友好的断言差异输出
use std::net::TcpListener;                             // TCP 监听器（用于测试远程环境 URL）
use std::sync::Arc;                                    // 原子引用计数
use std::time::Duration;                               // 时长（测试超时）
use tokio_util::sync::CancellationToken;               // 取消令牌

/// 构造一次用于测试 spawn 的工具调用（`host_spawn`）。
///
/// 步骤：
/// 1. 向父线程的扩展数据插入 `HostToolInvocationLookup`（启用实时 V2 工具查找）；
/// 2. 捕获一个默认回合的步骤上下文；
/// 3. 组装 `ToolInvocation`（含会话、回合、步骤上下文、取消令牌、调用 ID、
///    工具名、来源 Direct、函数负载 `{}` 等）。
async fn spawn_call(parent: &CodexThread) -> anyhow::Result<ToolInvocation> {
    // 启用宿主工具调用查找（opt-in）。
    parent
        .thread_extension_data()
        .insert(HostToolInvocationLookup);
    let session = &parent.session;
    // 捕获步骤上下文（使用默认回合与新的取消令牌）。
    let step = session
        .capture_step_context(session.new_default_turn().await, &CancellationToken::new())
        .await?;
    Ok(ToolInvocation {
        session: Arc::clone(session),
        turn: Arc::clone(&step.turn),
        step_context: step,
        cancellation_token: CancellationToken::new(),
        tracker: Default::default(),
        call_id: "spawn-call".into(),
        tool_name: ToolName::plain("host_spawn"),
        source: ToolCallSource::Direct,
        payload: ToolPayload::Function {
            arguments: "{}".into(),
        },
        native_call: None,
        environments: Default::default(),
    })
}

/// 测试：子代理准备（prepare_child）在 MCP 配置刷新后，仍保留已加载的 exec 策略要求。
///
/// 场景：启动时存在企业管理的 exec 策略要求；刷新 MCP 配置后，当前回合的配置
/// 层栈中 `requirements().exec_policy` 变为 `None`，但 `prepare_child` 仍应从
/// 已加载的（启动时）要求中保留 exec 策略要求，且策略检查仍返回 Forbidden。
#[tokio::test]
async fn prepare_child_retains_loaded_exec_policy_requirements_after_mcp_refresh()
-> anyhow::Result<()> {
    // 创建临时 home 目录与配置构建闭包。
    let home = tempfile::tempdir()?;
    let builder =
        || ConfigBuilder::without_managed_config_for_tests().codex_home(home.path().to_path_buf());
    // 构造带企业 exec 策略要求的云配置包。
    let mut config = builder()
        .cloud_config_bundle(CloudConfigBundleFixture::loader_with_enterprise_requirement(
            "[[rules.prefix_rules]]\npattern = [{ token = 'managed-command' }]\ndecision = 'forbidden'",
        ))
        .build()
        .await?;
    // 启用 MultiAgentV2 特性。
    config.features.enable(Feature::MultiAgentV2)?;
    // 构造线程管理器（使用 dummy API key 与测试用环境管理器）。
    let manager = ThreadManager::with_models_provider_and_home_for_tests(
        CodexAuth::from_api_key("dummy"),
        config.model_provider.clone(),
        home.path().to_path_buf(),
        Arc::new(codex_exec_server::EnvironmentManager::default_for_tests()),
    );
    // 启动父线程。
    let parent = manager
        .start_thread(StartThreadOptions::new(config))
        .await?
        .thread;
    // 读取启动时的配置，并取已加载的 exec 策略要求（非 None）。
    let startup = parent.config().await;
    let loaded = startup
        .config_layer_stack
        .requirements()
        .exec_policy
        .as_deref()
        .expect("startup has a managed exec policy");
    // 刷新 MCP 配置（构建一个不含云配置包的新配置），应成功发布。
    assert_eq!(
        parent
            .refresh_mcp_config(Arc::clone(&startup), builder().build().await?)
            .await,
        ConfigRefreshOutcome::Published
    );
    // 构造一次工具调用，并断言当前回合配置层栈中的 exec 策略要求已变为 None。
    let call = spawn_call(&parent).await?;
    assert_eq!(
        call.turn
            .config
            .config_layer_stack
            .requirements()
            .exec_policy,
        None
    );
    // 预留、激活调用 ID，并查找调用句柄。
    let reservation = InvocationReservation::default();
    reservation.reserve(&parent.session, &call.turn, &call.call_id)?;
    let _guard = reservation.activate(&call);
    let invocation = parent.tool_invocation(&call.turn.sub_id, &call.call_id)?;
    // 准备子代理上下文。
    let prepared = parent.prepare_child(&invocation).await?;
    // 断言子代理仍保留启动时已加载的 exec 策略要求。
    assert_eq!(
        prepared.exec_policy_source_requirements.as_deref(),
        Some(loaded)
    );
    // 且策略检查仍对 `managed-command` 返回 Forbidden。
    assert_eq!(
        prepared
            .exec_policy
            .check(&["managed-command".into()], &|_| Decision::Allow)
            .decision,
        Decision::Forbidden
    );
    // 关闭父线程。
    parent.shutdown_and_wait().await?;
    Ok(())
}

/// 测试：同一管理器下的创建（create_child）保留步骤执行器（step executor）并共享 exec 策略。
///
/// 覆盖点：
/// 1. 未激活（activate）时查找调用失败；
/// 2. `prepare_child` 共享 exec 策略快照（新增 amendment 后可见）；
/// 3. 子代理保留原始的 executor 注册（required skills 与 pending 环境）；
/// 4. 父代理把环境失败传播给子代理（子代理收到同一错误）；
/// 5. 父子共享同一个 `exec_policy` 实例（Arc 指针相等）；
/// 6. 丢弃 guard 后查找失败；drop reservation 后可重新预留；
/// 7. 旧的 invocation 在调用结束后 `prepare_child` 返回 "spawning tool call finished"。
#[tokio::test]
async fn same_manager_creation_retains_step_executor_and_shares_exec_policy() -> anyhow::Result<()>
{
    // 创建临时 home 与基础配置。
    let home = tempfile::tempdir()?;
    let mut config = ConfigBuilder::without_managed_config_for_tests()
        .codex_home(home.path().to_path_buf())
        .build()
        .await?;
    // 构造线程管理器。
    let manager = ThreadManager::with_models_provider_and_home_for_tests(
        CodexAuth::from_api_key("dummy"),
        config.model_provider.clone(),
        home.path().to_path_buf(),
        Arc::new(codex_exec_server::EnvironmentManager::default_for_tests()),
    );
    // 启用 MultiAgentV2、DeferredExecutor 特性，并允许暴露 service tier。
    config.features.enable(Feature::MultiAgentV2)?;
    config.features.enable(Feature::DeferredExecutor)?;
    config.multi_agent_v2.expose_spawn_agent_service_tier = true;
    let environments = manager.environment_manager();
    // 绑定一个本地 TCP 监听器作为远程环境 URL（握手保持 pending）。
    // 这样注册会在整个 spawn 过程中保持附着。
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let url = format!("ws://{}", listener.local_addr()?);
    environments.upsert_environment_with_options(
        "workspace".into(),
        RemoteEnvironmentOptions {
            exec_server_url: url.clone(),
            connect_timeout: Some(Duration::from_secs(300)),
            http_headers: Default::default(),
        },
        ScopedSkillsConfig {
            required: vec!["original-skill".into()],
        },
    )?;
    // 构造默认环境请求，并把 workspace 的状态改为 Pending。
    let mut requests = manager.default_environment_requests(&config.cwd, &config.workspace_roots);
    requests
        .iter_mut()
        .find(|request| request.environment_id == "workspace")
        .expect("registered workspace")
        .config = EnvironmentConfigState::Pending;
    // 启动父线程（携带上述环境请求）。
    let parent = manager
        .start_thread(StartThreadOptions {
            environments: Some(requests),
            ..StartThreadOptions::new(config)
        })
        .await?
        .thread;
    let session = &parent.session;
    // 构造一次 spawn 调用。
    let call = spawn_call(&parent).await?;
    // 预留调用 ID，但在 activate 之前查找应失败。
    let reservation = InvocationReservation::default();
    reservation.reserve(session, &call.turn, &call.call_id)?;
    assert!(
        parent
            .tool_invocation(&call.turn.sub_id, &call.call_id)
            .is_err()
    );
    // 激活调用并获取句柄。
    let guard = reservation.activate(&call);
    let invocation = parent.tool_invocation(&call.turn.sub_id, &call.call_id)?;
    // 准备子代理（第一次），取得 exec 策略快照。
    let before = parent.prepare_child(&invocation).await?.exec_policy;
    // 持久化一条 exec 策略修正（允许 `snapshot-tool check` 前缀）。
    let amendment = ExecPolicyAmendment::new(vec!["snapshot-tool".into(), "check".into()]);
    session.persist_execpolicy_amendment(&amendment).await?;
    // 再次准备子代理，应看到新增的允许前缀（共享同一策略实例）。
    let after = parent.prepare_child(&invocation).await?.exec_policy;
    assert!(!before.get_allowed_prefixes().contains(&amendment.command));
    assert!(after.get_allowed_prefixes().contains(&amendment.command));
    // 以无超时方式重新注册 workspace 环境（此前为 pending 握手）。
    environments.upsert_environment("workspace".into(), url, /*connect_timeout*/ None)?;
    // 创建子代理线程。
    let child_id = ThreadId::new();
    parent
        .create_child(
            &invocation,
            ThreadCreateRequest {
                task_name: "worker".into(),
                fork_mode: None,
                agent_type: None,
                model: None,
                service_tier: Some("flex".into()),
                reasoning_effort: None,
            },
            HostThreadSpawnReservation {
                thread_id: child_id,
                control: Arc::clone(&session.services.agent_control),
                turn_admission: None,
                usage_accounting: None,
            },
        )
        .await?;
    // 取出子代理线程。
    let child = manager.get_thread(child_id).await?;
    // 断言子代理保留了指定的 service tier。
    assert_eq!(
        child.config_snapshot().await.service_tier.as_deref(),
        Some("flex")
    );
    // 断言子代理继承了 HostToolInvocationLookup 标记。
    assert!(
        child
            .thread_extension_data()
            .get::<HostToolInvocationLookup>()
            .is_some()
    );
    // 断言子代理保留了原始 executor 注册（required skills 为 original-skill）。
    let snapshot = child.session.services.turn_environments.snapshot_now();
    assert_eq!(
        snapshot
            .required_skills()
            .find(|required| required.environment_id == "workspace")
            .expect("child retained the original executor registration")
            .skill_names,
        ["original-skill"]
    );
    // 断言子代理仍在等待 workspace 就绪。
    let pending = snapshot
        .starting()
        .find(|starting| starting.selection.environment_id == "workspace")
        .expect("child awaits the workspace");
    // 让父代理报告环境失败，并断言子代理收到同一错误（协议错误且消息一致）。
    let failure = "owner failed to configure workspace";
    parent
        .environment_failed(&pending.selection, failure.into())
        .await?;
    let error = tokio::time::timeout(Duration::from_secs(5), pending.wait_until_ready())
        .await?
        .expect_err("child should receive the owner's failure");
    assert!(matches!(error.as_ref(), ExecServerError::Protocol(message) if message == failure));
    // 断言父子共享同一个 exec 策略实例（Arc 指针相等）。
    assert!(Arc::ptr_eq(
        &session.services.exec_policy,
        &child.session.services.exec_policy,
    ));
    // 丢弃 guard 后，调用查找应失败（访问已撤销）。
    drop(guard);
    assert!(
        parent
            .tool_invocation(&call.turn.sub_id, &call.call_id)
            .is_err()
    );
    // 丢弃预留后可重新预留同一 ID，并再次激活。
    drop(reservation);
    let next = InvocationReservation::default();
    next.reserve(session, &call.turn, &call.call_id)?;
    let _next_guard = next.activate(&call);
    parent.tool_invocation(&call.turn.sub_id, &call.call_id)?;
    // 旧的 invocation 已失效：准备子代理应返回 "spawning tool call finished"。
    assert!(matches!(
        parent.prepare_child(&invocation).await,
        Err(ThreadSpawnError::Preparation(message)) if message == "spawning tool call finished"
    ));
    // 关闭子代理与父代理。
    child.shutdown_and_wait().await?;
    parent.shutdown_and_wait().await?;
    Ok(())
}