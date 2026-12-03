use super::ThreadEvictionOutcome;
use crate::StartThreadOptions;
use crate::ThreadManager;
use crate::agent::LocalAgentControl;
use crate::codex_thread::CodexThread;
use crate::config::Config;
use crate::config::test_config;
use crate::session::SUBMISSION_CHANNEL_CAPACITY;
use crate::thread_manager::ThreadManagerState;
use codex_features::Feature;
use codex_login::CodexAuth;
use codex_protocol::AgentPath;
use codex_protocol::ThreadId;
use codex_protocol::error::CodexErrorDetails;
use codex_protocol::protocol::EventMsg;
use codex_protocol::protocol::InterAgentCommunication;
use codex_protocol::protocol::Op;
use codex_protocol::protocol::SessionSource;
use codex_protocol::protocol::SubAgentSource;
use codex_protocol::protocol::ThreadSettingsOverrides;
use codex_protocol::protocol::ThreadSource;
use codex_protocol::protocol::TurnAbortReason;
use codex_protocol::protocol::TurnAbortedEvent;
use codex_protocol::protocol::TurnCompleteEvent;
use pretty_assertions::assert_eq;
use std::sync::Arc;

/// 测试：常驻槽位预留会卸载最旧的空闲 V2 代理。
#[tokio::test]
async fn residency_slot_reservation_unloads_oldest_idle_v2_agent() {
    // 准备测试配置：启用 MultiAgentV2，并将会话内最大并发线程数设为 2。
    let mut config = test_config().await;
    let _ = config.features.enable(Feature::MultiAgentV2);
    config.multi_agent_v2.max_concurrent_threads_per_session = 2;
    let temp_home = tempfile::tempdir().expect("create temp home");
    config.codex_home = temp_home.path().to_path_buf().try_into().unwrap();
    config.cwd = temp_home.path().to_path_buf().try_into().unwrap();
    let manager = ThreadManager::with_models_provider_and_home_for_tests(
        CodexAuth::from_api_key("dummy"),
        config.model_provider.clone(),
        config.codex_home.to_path_buf(),
        Arc::new(codex_exec_server::EnvironmentManager::default_for_tests()),
    );
    // 启动根线程，并取得代理控制句柄与运行时状态。
    let root = manager
        .start_thread(StartThreadOptions::new(config.clone()))
        .await
        .expect("start root thread");
    let control = manager.agent_control();
    let state = control
        .runtime
        .upgrade()
        .expect("thread manager should be live");
    let membership = control.runtime.admit_start().expect("admit residency work");

    // 预留第一个常驻槽位，然后派生 worker-1 并提交占用该槽位。
    let first_slot = control
        .reserve_v2_residency_slot(
            &state,
            &config,
            &membership,
            /*protected_thread_id*/ None,
        )
        .await
        .expect("first resident slot");
    let first =
        spawn_v2_subagent(&control, &state, config.clone(), root.thread_id, "worker-1").await;
    first_slot.commit(first.thread_id);
    // 将 worker-1 标记为已完成（空闲），以便后续可被逐出。
    mark_thread_completed(first.thread.as_ref()).await;

    // Public message submission must honor the same eviction gate as MAv2 sends.
    // 公开消息提交必须遵守与 MAv2 发送相同的逐出闸门。
    // 获取该线程常驻闸门的写锁，以阻塞后续提交与注入。
    let eviction_gate = Arc::clone(&first.thread.residency_gate).write_owned().await;
    let communication = InterAgentCommunication::new(
        AgentPath::root(),
        AgentPath::try_from("/root/worker_1").unwrap(),
        Vec::new(),
        "queued notice".into(),
        /*trigger_turn*/ false,
    );
    // 在闸门持有时提交消息，预期会挂起。
    let delivery = first.thread.submit(Op::InterAgentCommunication {
        communication: communication.clone(),
        start_options: Default::default(),
    });
    // 构造超出通道容量的一批注入项，用于测试前缀排空与容量逐出。
    let injected = (0..=SUBMISSION_CHANNEL_CAPACITY)
        .map(|index| {
            let mut message = communication.clone();
            message.content = format!("injected notice {index}");
            message
        })
        .collect::<Vec<_>>();
    let injection = first.thread.inject_response_items(
        injected
            .iter()
            .map(InterAgentCommunication::to_model_input_item)
            .collect(),
    );
    // 两者都应因闸门未释放而处于 pending 状态。
    tokio::pin!(delivery);
    tokio::pin!(injection);
    assert!(futures::poll!(delivery.as_mut()).is_pending());
    assert!(futures::poll!(injection.as_mut()).is_pending());
    // 释放闸门后，提交应完成。
    drop(eviction_gate);
    delivery.await.expect("submit after eviction gate releases");
    // Drain each accepted prefix while the batch yields, then attempt capacity eviction.
    // 在批次让步期间逐个排空已接受的前缀，然后尝试容量逐出。
    loop {
        tokio::task::yield_now().await;
        tokio::task::consume_budget().await;
        if let std::task::Poll::Ready(result) = futures::poll!(injection.as_mut()) {
            result.expect("inject after eviction gate releases");
            break;
        }
        // 派发已接受的前缀。
        first
            .thread
            .update_thread_settings(ThreadSettingsOverrides::default())
            .await
            .expect("dispatch the accepted prefix");
        // 仍有待处理工作时，逐出应返回 Busy。
        assert_eq!(
            state
                .try_evict_v2_thread(Arc::clone(&first.thread), &membership)
                .await
                .unwrap(),
            ThreadEvictionOutcome::Busy,
        );
    }
    // 逐出前先派发已入队的通知。
    first
        .thread
        .update_thread_settings(ThreadSettingsOverrides::default())
        .await
        .expect("dispatch queued notice before eviction");

    // 预留第二个常驻槽位，预期会逐出第一个空闲代理。
    let second_slot = control
        .reserve_v2_residency_slot(
            &state,
            &config,
            &membership,
            /*protected_thread_id*/ None,
        )
        .await
        .expect("second resident slot should evict the first idle agent");
    // 校验 worker-1 已被逐出（线程不存在）。
    match manager.get_thread(first.thread_id).await {
        Err(err) => match err.details() {
            CodexErrorDetails::ThreadNotFound(thread_id) => assert_eq!(*thread_id, first.thread_id),
            _ => panic!("expected evicted thread to be missing, got {err:?}"),
        },
        Ok(_) => panic!("expected evicted thread to be missing"),
    }
    // 被逐出的邮件应保留在邮箱中，且顺序为：先普通通知、后注入项。
    let retained = first
        .thread
        .session
        .services
        .local_agent_runtime
        .mailboxes
        .take(first.thread_id, |_| true);
    let expected = std::iter::once(communication)
        .chain(injected)
        .map(Into::into)
        .collect::<Vec<_>>();
    assert_eq!(retained, expected);
    // 派生 worker-2 并占用第二个槽位。
    let second = spawn_v2_subagent(&control, &state, config, root.thread_id, "worker-2").await;
    second_slot.commit(second.thread_id);

    // 根线程与 worker-2 应当仍然存在。
    assert!(manager.get_thread(root.thread_id).await.is_ok());
    assert!(manager.get_thread(second.thread_id).await.is_ok());
}

/// 测试：被中断的 V2 代理在常驻逐出后会永久丢失（不再被重新加载）。
#[tokio::test]
async fn interrupted_v2_agent_is_lost_after_residency_eviction() {
    // 准备测试配置：启用 MultiAgentV2，并将会话内最大并发线程数设为 2。
    let mut config = test_config().await;
    let _ = config.features.enable(Feature::MultiAgentV2);
    config.multi_agent_v2.max_concurrent_threads_per_session = 2;
    let temp_home = tempfile::tempdir().expect("create temp home");
    config.codex_home = temp_home.path().to_path_buf().try_into().unwrap();
    config.cwd = temp_home.path().to_path_buf().try_into().unwrap();
    let manager = ThreadManager::with_models_provider_and_home_for_tests(
        CodexAuth::from_api_key("dummy"),
        config.model_provider.clone(),
        config.codex_home.to_path_buf(),
        Arc::new(codex_exec_server::EnvironmentManager::default_for_tests()),
    );
    // 启动根线程，取得控制句柄与运行时状态。
    let root = manager
        .start_thread(StartThreadOptions::new(config.clone()))
        .await
        .expect("start root thread");
    let control = manager.agent_control();
    let state = control
        .runtime
        .upgrade()
        .expect("thread manager should be live");
    let membership = control.runtime.admit_start().expect("admit residency work");

    // 预留第一个槽位，派生 worker-1 并标记为被中断（空闲可逐出）。
    let first_slot = control
        .reserve_v2_residency_slot(
            &state,
            &config,
            &membership,
            /*protected_thread_id*/ None,
        )
        .await
        .expect("first resident slot");
    let first =
        spawn_v2_subagent(&control, &state, config.clone(), root.thread_id, "worker-1").await;
    first_slot.commit(first.thread_id);
    mark_thread_interrupted(first.thread.as_ref()).await;

    // 预留第二个槽位，预期逐出第一个被中断的空闲代理。
    let second_slot = control
        .reserve_v2_residency_slot(
            &state,
            &config,
            &membership,
            /*protected_thread_id*/ None,
        )
        .await
        .expect("second resident slot should evict the first interrupted idle agent");
    // 校验 worker-1 已被逐出（线程不存在）。
    match manager.get_thread(first.thread_id).await {
        Err(err) => match err.details() {
            CodexErrorDetails::ThreadNotFound(thread_id) => assert_eq!(*thread_id, first.thread_id),
            _ => panic!("expected evicted thread to be missing, got {err:?}"),
        },
        Ok(_) => panic!("expected evicted thread to be missing"),
    }
    // 派生 worker-2 占用第二个槽位并标记为已完成。
    let second =
        spawn_v2_subagent(&control, &state, config.clone(), root.thread_id, "worker-2").await;
    second_slot.commit(second.thread_id);
    mark_thread_completed(second.thread.as_ref()).await;

    // 尝试重新加载被逐出的被中断代理，应返回 ThreadNotFound（即保持丢失状态）。
    let err = control
        .ensure_v2_agent_loaded(config, first.thread_id, /*parent*/ None)
        .await
        .expect_err("evicted interrupted agent should stay lost");
    match err.details() {
        CodexErrorDetails::ThreadNotFound(thread_id) => assert_eq!(*thread_id, first.thread_id),
        _ => panic!("expected ThreadNotFound, got {err:?}"),
    }

    // 根线程与 worker-2 仍存在，worker-1 仍然缺失。
    assert!(manager.get_thread(root.thread_id).await.is_ok());
    assert!(manager.get_thread(second.thread_id).await.is_ok());
    match manager.get_thread(first.thread_id).await {
        Err(err) => match err.details() {
            CodexErrorDetails::ThreadNotFound(thread_id) => assert_eq!(*thread_id, first.thread_id),
            _ => panic!("expected evicted thread to be missing, got {err:?}"),
        },
        Ok(_) => panic!("expected evicted thread to be missing"),
    }
}

/// 辅助函数：派生一个 V2 子代理线程（作为指定父线程的子代理）。
async fn spawn_v2_subagent(
    control: &LocalAgentControl,
    state: &Arc<ThreadManagerState>,
    config: Config,
    parent_thread_id: ThreadId,
    label: &str,
) -> crate::thread_manager::NewThread {
    state
        .spawn_child_thread(
            crate::thread_manager::StartThreadOptions {
                // 将来源标记为子代理（Other 变体，带标签）。
                session_source: Some(SessionSource::SubAgent(SubAgentSource::Other(
                    label.to_string(),
                ))),
                thread_source: Some(ThreadSource::Subagent),
                ..crate::thread_manager::StartThreadOptions::new(config)
            },
            control.clone(),
            Some(parent_thread_id),
            /*inherited_exec_policy*/ None,
            /*spawn_service_tier*/ None,
        )
        .await
        .expect("spawn v2 subagent")
}

/// 辅助函数：将线程标记为"已完成"（发送 TurnComplete 事件并清除活跃轮次）。
async fn mark_thread_completed(thread: &CodexThread) {
    let turn = thread.session.new_default_turn().await;
    thread
        .session
        .send_event(
            turn.as_ref(),
            EventMsg::TurnComplete(TurnCompleteEvent {
                root_turn_id: None,
                turn_id: turn.sub_id.clone(),
                started_at: None,
                last_agent_message: Some("done".to_string()),
                error: None,
                completed_at: None,
                duration_ms: None,
                time_to_first_token_ms: None,
            }),
        )
        .await;
    clear_active_turn(thread).await;
}

/// 辅助函数：将线程标记为"已中断"（发送 TurnAborted 事件并清除活跃轮次）。
async fn mark_thread_interrupted(thread: &CodexThread) {
    let turn = thread.session.new_default_turn().await;
    thread
        .session
        .send_event(
            turn.as_ref(),
            EventMsg::TurnAborted(TurnAbortedEvent {
                root_turn_id: None,
                turn_id: Some(turn.sub_id.clone()),
                started_at: None,
                reason: TurnAbortReason::Interrupted,
                error: None,
                completed_at: None,
                duration_ms: None,
            }),
        )
        .await;
    clear_active_turn(thread).await;
}

/// 辅助函数：清除活跃轮次。
async fn clear_active_turn(thread: &CodexThread) {
    // The fixture has no task runner to clear the turn after the terminal event.
    // 测试夹具中没有任务运行器，无法在终止事件后自动清除轮次，故手动清除。
    *thread.session.active_turn.lock().await = None;
}