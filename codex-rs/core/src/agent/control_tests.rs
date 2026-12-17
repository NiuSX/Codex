use super::*;                                          // 引入父模块全部内容（LocalAgentControl 等）
use crate::CodexThread;                                // Core 线程
use crate::StateDbHandle;                              // 状态数据库句柄
use crate::ThreadManager;                              // 线程管理器
use crate::agent::agent_status_from_event;             // 从事件推导 agent 状态
use crate::agent::api::AgentControl;                   // agent 控制 trait
use crate::agent::api::AgentInfo;                      // agent 信息（Loaded/Unloaded）
use crate::agent::api::AgentInput;                     // agent 输入（用户输入 / 消息）
use crate::agent::api::AgentTarget;                    // agent 目标（ID / 引用）
use crate::agent::api::SendRequest;                    // 发送请求
use crate::agent::api::SpawnRequest;                   // 派生请求
use crate::agent::next_thread_spawn_depth;             // 计算下一个派生深度
use crate::agent::types::AgentMessage;                 // agent 消息
use crate::agent::types::LiveAgent;                    // 存活 agent
use crate::agent::types::MessageDeliveryMode;          // 消息投递模式
use crate::agent::types::ResolvedMultiAgentV2UsageHints; // 已解析的 V2 用量提示
use crate::agent::types::SpawnAgentForkMode;           // 派生 fork 模式
use crate::agent::types::SpawnAgentOptions;            // 派生选项
use crate::agent_communication::AgentCommunicationContext; // 代理通信上下文
use crate::agent_communication::AgentCommunicationKind; // 代理通信种类
use crate::config::AgentRoleConfig;                    // agent 角色配置
use crate::config::Config;                             // 配置
use crate::config::ConfigBuilder;                      // 配置构建器
use crate::context::BaseInstructionsFragment;          // 基础指令片段
use crate::context::ContextualUserFragment;            // 上下文用户片段 trait
use crate::context::ManagedDeveloperInstructions;      // 托管的开发者指令片段
use crate::context::ModelInstructions;                 // 模型指令片段
use crate::context::MultiAgentRoleInstructions;        // 多 agent 角色指令片段
use crate::context::SubagentNotification;              // 子代理通知片段
use crate::context::world_state::IncrementalToolsUpdate; // 增量工具更新
use crate::init_state_db;                              // 初始化状态数据库
use crate::session::SessionSettingsUpdate;             // 会话设置更新
use crate::session::step_context::StepContext;         // 步骤上下文
use crate::session::step_settings::StepSettingsUpdate; // 步骤设置更新
use crate::session::tests::update_selected_settings_for_test; // 测试用：更新选中设置
use crate::thread_manager::StartThreadOptions;         // 启动线程选项
use crate::tools::context::ToolCallSource;             // 工具调用来源
use crate::tools::context::ToolInvocation;             // 工具调用
use crate::tools::context::ToolPayload;                // 工具负载
use crate::tools::handlers::multi_agents_common::thread_spawn_source; // 构造线程派生来源
use crate::tools::handlers::multi_agents_v2::SendMessageHandler; // V2 发送消息处理器
use crate::tools::registry::ToolExecutor;              // 工具执行器 trait
use assert_matches::assert_matches;                    // 模式匹配断言宏
use codex_extension_api::ExtensionDataInit;            // 扩展数据初始化
use codex_extension_api::Instructions;                 // 指令
use codex_extension_api::LoadInstructionsFuture;       // 加载指令的 future
use codex_extension_api::LoadedUserInstructions;       // 已加载的用户指令
use codex_extension_api::ThreadInstructionsProvider;   // 线程指令提供者 trait
use codex_extension_api::empty_extension_registry;     // 空扩展注册表
use codex_features::Feature;                           // 特性开关
use codex_history::CompactedItem;                      // 压缩项
use codex_history::InitialHistory;                     // 初始历史
use codex_history::ResumedHistory;                     // 恢复的历史
use codex_history::RolloutItem;                        // rollout 项
use codex_login::AuthManager;                          // 认证管理器
use codex_login::CodexAuth;                            // 认证信息
use codex_models_manager::manager::ModelCatalogSettings; // 模型目录设置
use codex_models_manager::model_info::model_info_from_slug; // 按 slug 取模型信息
use codex_prompts::ResolvedIncrementalToolMessages;    // 已解析的增量工具消息
use codex_protocol::AgentPath;                         // agent 路径
use codex_protocol::RequestCountry;                    // 请求国家
use codex_protocol::ResponseItemId;                    // 响应项 ID
use codex_protocol::capabilities::CapabilityRootLocation; // 能力根位置
use codex_protocol::capabilities::SelectedCapabilityRoot; // 选中的能力根
use codex_protocol::config_types::ApprovalsReviewer;   // 审批复核人
use codex_protocol::config_types::CollaborationMode;   // 协作模式
use codex_protocol::config_types::ModeKind;            // 模式种类
use codex_protocol::config_types::Settings;            // 设置
use codex_protocol::error::AgentErrorContext;          // agent 错误上下文
use codex_protocol::error::CodexErrKind;               // 错误种类
use codex_protocol::error::CodexErrorDetails;          // 错误详情
use codex_protocol::items::TurnItem;                   // 回合项
use codex_protocol::items::UserMessageItem;            // 用户消息项
use codex_protocol::mcp::ClientMcpExtensions;          // 客户端 MCP 扩展
use codex_protocol::mcp::OPENAI_FORM_EXTENSION_ID;     // OpenAI 表单扩展 ID
use codex_protocol::models::ContentItem;               // 内容项
use codex_protocol::models::ContentItemKind;           // 内容项种类
use codex_protocol::models::FunctionCallOutputPayload; // 函数调用输出负载
use codex_protocol::models::InternalChatMessageMetadataPassthrough; // 内部消息元数据透传
use codex_protocol::models::MessagePhase;              // 消息阶段
use codex_protocol::models::PermissionProfile;         // 权限配置档案
use codex_protocol::models::ResponseItem;              // 响应项
use codex_protocol::openai_models::ModelsResponse;     // 模型响应
use codex_protocol::openai_models::ReasoningEffort;    // 推理努力
use codex_protocol::protocol::AskForApproval;          // 审批策略
use codex_protocol::protocol::EnvironmentConfigState;  // 环境配置状态
use codex_protocol::protocol::ErrorEvent;              // 错误事件
use codex_protocol::protocol::EventMsg;                // 事件消息
use codex_protocol::protocol::InterAgentCommunication; // 代理间通信
use codex_protocol::protocol::ItemCompletedEvent;      // 项完成事件
use codex_protocol::protocol::SessionSource;           // 会话来源
use codex_protocol::protocol::SubAgentSource;          // 子代理来源
use codex_protocol::protocol::ThreadHistoryMode;       // 线程历史模式
use codex_protocol::protocol::ThreadSettingsAppliedEvent; // 线程设置已应用事件
use codex_protocol::protocol::ThreadSettingsOverrides; // 线程设置覆盖
use codex_protocol::protocol::ThreadSettingsSnapshot;  // 线程设置快照
use codex_protocol::protocol::TokenUsage;              // token 用量
use codex_protocol::protocol::TokenUsageRecord;        // token 用量记录
use codex_protocol::protocol::TurnAbortReason;         // 回合中止原因
use codex_protocol::protocol::TurnAbortedEvent;        // 回合中止事件
use codex_protocol::protocol::TurnCompleteEvent;       // 回合完成事件
use codex_protocol::protocol::TurnEnvironmentRequests; // 回合环境请求
use codex_protocol::protocol::TurnEnvironmentSelection; // 回合环境选择
use codex_protocol::protocol::TurnEnvironmentSelections; // 回合环境选择集合
use codex_protocol::protocol::TurnStartedEvent;        // 回合开始事件
use codex_protocol::protocol::WorldStateItem;          // 世界状态项
use codex_protocol_test_support::ContentItemTestExt;   // 内容项测试扩展
use codex_thread_context_ids_test_support::thread_context_ids; // 线程上下文 ID 测试支持
use codex_thread_store::ArchiveThreadParams;           // 归档线程参数
use codex_thread_store::InMemoryThreadStore;           // 内存线程存储
use codex_thread_store::LocalThreadStore;              // 本地线程存储
use codex_thread_store::LocalThreadStoreConfig;        // 本地线程存储配置
use codex_thread_store::PersistContext;                // 持久化上下文
use codex_thread_store::ThreadStore;                   // 线程存储 trait
use codex_utils_path_uri::PathUri;                     // 路径 URI
use core_test_support::responses::strip_response_item_ids; // 去除响应项 ID（便于比较）
use pretty_assertions::assert_eq;                       // 更友好的断言差异输出
use std::future::Future;                               // Future trait
use std::future::poll_fn;                              // 轮询辅助函数
use std::sync::RwLock;                                 // 读写锁
use std::task::Context;                                // 任务上下文
use std::task::Poll;                                   // 轮询结果
use std::task::Waker;                                  // 唤醒器
use tempfile::TempDir;                                 // 临时目录
use tokio::time::Duration;                             // 时长
use tokio::time::sleep;                                // 睡眠
use tokio::time::timeout;                              // 超时
use tokio_util::sync::CancellationToken;               // 取消令牌
use toml::Value as TomlValue;                          // TOML 值

#[path = "control/spawn_publication_tests.rs"]         // 子测试模块路径
mod spawn_publication;                                 // 派生发布相关测试

impl LocalAgentControl {
    /// 通过生产代码的派生入口创建子代理测试夹具（fixture）。
    ///
    /// 从 `source` 中提取父线程 ID（作为 `caller`），组装 `SpawnRequest` 并调用 `spawn`，
    /// 返回创建的 `LiveAgent`（丢弃配置快照）。
    pub(crate) async fn spawn_agent_with_metadata(
        &self,
        config: Config,
        initial_input: Vec<ResolvedUserInput>,
        source: SessionSource,
        options: SpawnAgentOptions,
    ) -> CodexResult<LiveAgent> {
        // 子代理夹具必须有父线程。
        let caller = source
            .parent_thread_id()
            .expect("child fixture has a parent");
        self.spawn(SpawnRequest {
            caller,
            config,
            input: AgentInput::UserInput(initial_input),
            source,
            options,
        })
        .await
        .map(|(agent, _)| agent)
    }
}

/// 构造带 CLI 覆盖的测试配置（强制模型为 `gpt-5.5`）。
async fn test_config_with_cli_overrides(
    mut cli_overrides: Vec<(String, TomlValue)>,
) -> (TempDir, Config) {
    let home = TempDir::new().expect("create temp dir");
    // 追加模型覆盖，统一测试模型。
    cli_overrides.push((
        "model".to_string(),
        TomlValue::String("gpt-5.5".to_string()),
    ));
    let config = ConfigBuilder::without_managed_config_for_tests()
        .codex_home(home.path().to_path_buf())
        .cli_overrides(cli_overrides)
        .build()
        .await
        .expect("load default test config");
    (home, config)
}

/// 构造默认测试配置（无 CLI 覆盖）。
async fn test_config() -> (TempDir, Config) {
    test_config_with_cli_overrides(Vec::new()).await
}

/// 构造单条文本用户输入。
fn text_input(text: &str) -> Vec<ResolvedUserInput> {
    vec![ResolvedUserInput::Text {
        text: text.to_string(),
        text_elements: Vec::new(),
    }]
}

/// 比较两个捕获的操作是否为同一线程上的相同 `InterAgentCommunication`。
fn captured_op_matches(actual: &(ThreadId, Op), expected: &(ThreadId, Op)) -> bool {
    if actual.0 != expected.0 {
        return false;
    }
    match (&actual.1, &expected.1) {
        (
            Op::InterAgentCommunication {
                communication: actual,
                ..
            },
            Op::InterAgentCommunication {
                communication: expected,
                ..
            },
        ) => actual == expected,
        _ => false,
    }
}

/// 将响应项包装为 rollout 响应项。
fn rollout_response_item(item: ResponseItem) -> RolloutItem {
    RolloutItem::ResponseItem(item.into())
}

/// 构造一条用户消息响应项。
fn user_message(text: &str) -> ResponseItem {
    ResponseItem::Message {
        status: None,
        encrypted_content: None,
        id: None,
        role: "user".to_string(),
        content: vec![ContentItem::InputText {
            text: text.to_string(),
        }],
        phase: None,
        internal_chat_message_metadata_passthrough: None,
    }
}

/// 构造一条助手消息响应项（可指定阶段）。
fn assistant_message(text: &str, phase: Option<MessagePhase>) -> ResponseItem {
    ResponseItem::Message {
        status: None,
        encrypted_content: None,
        id: None,
        role: "assistant".to_string(),
        content: vec![ContentItem::OutputText {
            annotations: None,
            logprobs: None,
            text: text.to_string(),
        }],
        phase,
        internal_chat_message_metadata_passthrough: None,
    }
}

/// 测试：为带有显式父线程的线程注册会话根时应跳过。
///
/// 即当 `register_session_root` 收到带 `Some(parent)` 的线程时，不应把它注册为根
/// （`/` 路径对应的 agent ID 应为 `None`）。
#[test]
fn register_session_root_skips_threads_with_explicit_parent() {
    let control = LocalAgentControl::default();

    control
        .runtime
        .register_session_root(ThreadId::new(), Some(ThreadId::new()));

    assert_eq!(
        control
            .runtime
            .registry
            .agent_id_for_path(&AgentPath::root()),
        None
    );
}

/// 构造一个 `spawn_agent` 函数调用响应项（用于 fork 历史测试中的调用 ID 标记）。
fn spawn_agent_call(call_id: &str) -> ResponseItem {
    ResponseItem::FunctionCall {
        status: None,
        encrypted_content: None,
        id: None,
        name: "spawn_agent".to_string(),
        namespace: None,
        arguments: "{}".to_string(),
        call_id: call_id.to_string(),
        encrypted_function_args: None,
        internal_chat_message_metadata_passthrough: None,
    }
}

/// 测试夹具：封装临时目录、配置、状态库、线程管理器与控制器。
struct AgentControlHarness {
    _home: TempDir,              // 临时 home 目录（保持存活）
    config: Config,              // 测试配置
    state_db: Option<StateDbHandle>, // 状态数据库句柄
    manager: ThreadManager,      // 线程管理器
    control: LocalAgentControl,  // 本地 agent 控制器
}

impl AgentControlHarness {
    /// 用默认配置创建夹具。
    async fn new() -> Self {
        let (home, config) = test_config().await;
        Self::new_with_config(home, config).await
    }

    /// 用指定 home 与配置创建夹具（初始化状态库与管理器）。
    async fn new_with_config(home: TempDir, config: Config) -> Self {
        let state_db = init_state_db(&config).await;
        let manager = ThreadManager::with_models_provider_home_and_state_for_tests(
            CodexAuth::from_api_key("dummy"),
            config.model_provider.clone(),
            config.codex_home.to_path_buf(),
            std::sync::Arc::new(codex_exec_server::EnvironmentManager::default_for_tests()),
            state_db.clone(),
        );
        let control = manager.agent_control();
        Self {
            _home: home,
            config,
            state_db,
            manager,
            control,
        }
    }

    /// 启动一个普通线程，返回 (线程 ID, 线程句柄)。
    async fn start_thread(&self) -> (ThreadId, Arc<CodexThread>) {
        let new_thread = self
            .manager
            .start_thread(StartThreadOptions::new(self.config.clone()))
            .await
            .expect("start thread");
        (new_thread.thread_id, new_thread.thread)
    }

    /// 启动一个分页历史（Paginated）线程，返回 (线程 ID, 线程句柄)。
    async fn start_paginated_thread(&self) -> (ThreadId, Arc<CodexThread>) {
        let new_thread = self
            .manager
            .start_thread(StartThreadOptions {
                history_mode: Some(ThreadHistoryMode::Paginated),
                environments: Some(Vec::new()),
                ..StartThreadOptions::new(self.config.clone())
            })
            .await
            .expect("start paginated thread");
        (new_thread.thread_id, new_thread.thread)
    }

    /// 以匿名子代理（无路径/昵称/角色）派生一个子代理，返回其线程 ID。
    async fn spawn_anonymous_child(
        &self,
        parent_thread_id: ThreadId,
        options: SpawnAgentOptions,
    ) -> ThreadId {
        self.control
            .spawn_agent_with_metadata(
                self.config.clone(),
                text_input("child task"),
                SessionSource::SubAgent(SubAgentSource::ThreadSpawn {
                    parent_thread_id,
                    depth: 1,
                    agent_path: None,
                    agent_nickname: None,
                    agent_role: None,
                }),
                options,
            )
            .await
            .expect("child spawn should succeed")
            .thread_id
    }
}

/// 读取并返回线程持久化的 originator（先物化并刷新 rollout）。
async fn persisted_originator(thread: &CodexThread) -> String {
    thread.ensure_rollout_materialized().await;
    thread
        .flush_rollout()
        .await
        .expect("thread rollout should flush");
    let stored_thread = thread
        .read_thread(
            /*include_archived*/ true, /*include_history*/ false,
        )
        .await
        .expect("thread should be readable");
    stored_thread
        .originator
        .expect("originator should be persisted")
}

/// 判断历史项中是否存在子代理通知（`SubagentNotification` 匹配的文本）。
fn has_subagent_notification<'a>(
    history_items: impl IntoIterator<Item = &'a ResponseItem>,
) -> bool {
    history_items.into_iter().any(|item| {
        let ResponseItem::Message { role, content, .. } = item else {
            return false;
        };
        if role != "user" {
            return false;
        }
        content.iter().any(|content_item| match content_item {
            ContentItem::InputText { text } | ContentItem::OutputText { text, .. } => {
                SubagentNotification::matches_text(text)
            }
            ContentItem::InputImage { .. } | ContentItem::InputAudio { .. } => false,
        })
    })
}

/// 当任意消息项的文本片段包含 `needle` 时返回 true。
fn history_contains_text<'a>(
    history_items: impl IntoIterator<Item = &'a ResponseItem>,
    needle: &str,
) -> bool {
    history_items.into_iter().any(|item| {
        let ResponseItem::Message { content, .. } = item else {
            return false;
        };
        content.iter().any(|content_item| match content_item {
            ContentItem::InputText { text } | ContentItem::OutputText { text, .. } => {
                text.contains(needle)
            }
            ContentItem::InputImage { .. } | ContentItem::InputAudio { .. } => false,
        })
    })
}

/// 等待线程记录一条包含 `needle` 的用户消息（超时 5 秒）。
async fn wait_for_recorded_user_message(thread: &CodexThread, needle: &str) {
    timeout(Duration::from_secs(5), async {
        loop {
            let event = thread
                .next_event()
                .await
                .expect("event stream should stay open");
            if let EventMsg::ItemCompleted(ItemCompletedEvent {
                item: TurnItem::UserMessage(item),
                ..
            }) = event.msg
                && item.content.iter().any(
                    |input| matches!(input, UserInput::Text { text, .. } if text.contains(needle)),
                )
            {
                return;
            }
        }
    })
    .await
    .expect("timed out waiting for user message recording");
}

/// 判断助手历史中是否包含指定的代理间通信（序列化后比较）。
fn history_contains_assistant_inter_agent_communication<'a>(
    history_items: impl IntoIterator<Item = &'a ResponseItem>,
    expected: &InterAgentCommunication,
) -> bool {
    history_items.into_iter().any(|item| {
        let ResponseItem::Message { role, content, .. } = item else {
            return false;
        };
        if role != "assistant" {
            return false;
        }
        content.iter().any(|content_item| match content_item {
            ContentItem::OutputText { text, .. } => {
                serde_json::from_str::<InterAgentCommunication>(text)
                    .ok()
                    .as_ref()
                    == Some(expected)
            }
            ContentItem::InputText { .. }
            | ContentItem::InputImage { .. }
            | ContentItem::InputAudio { .. } => false,
        })
    })
}

/// 等待父线程历史中出现子代理通知（超时 10 秒）。
///
/// 注释说明：CI（尤其较慢的 Windows runner）调度分离的完成观察器可能需要数秒。
async fn wait_for_subagent_notification(parent_thread: &Arc<CodexThread>) -> bool {
    let wait = async {
        loop {
            let history = parent_thread.session.clone_history().await;
            if has_subagent_notification(history.raw_items()) {
                return true;
            }
            sleep(Duration::from_millis(25)).await;
        }
    };
    // CI 上调度分离的完成观察器可能耗时数秒，尤其较慢的 Windows runner。
    timeout(Duration::from_secs(10), wait).await.is_ok()
}

/// 为“整棵树恢复”测试持久化一个线程（中止任务 → 注入上下文 → 物化并刷新 rollout）。
async fn persist_thread_for_tree_resume(thread: &Arc<CodexThread>, message: &str) {
    // 这些测试只需要一个可恢复的持久化夹具。先中止子代理的提示，使该标记直接记录，
    // 而不必排在一个无关的活动回合之后。
    thread
        .session
        .abort_all_tasks(TurnAbortReason::Interrupted)
        .await;
    thread
        .inject_response_items(vec![user_message(message)])
        .await
        .expect("inject thread resume context");
    thread
        .session
        .ensure_rollout_materialized(PersistContext::Standard)
        .await;
    thread
        .session
        .flush_rollout()
        .await
        .expect("test thread rollout should flush");
}

/// 等待并断言给定父线程的存活线程派生子代理列表等于期望值（超时 5 秒）。
async fn wait_for_live_thread_spawn_children(
    control: &LocalAgentControl,
    parent_thread_id: ThreadId,
    expected_children: &[ThreadId],
) {
    let mut expected_children = expected_children.to_vec();
    expected_children.sort_by_key(std::string::ToString::to_string);

    timeout(Duration::from_secs(5), async {
        loop {
            let mut child_ids = control
                .runtime
                .open_thread_spawn_children(parent_thread_id)
                .await
                .expect("live child list should load")
                .into_iter()
                .map(|(thread_id, _)| thread_id)
                .collect::<Vec<_>>();
            child_ids.sort_by_key(std::string::ToString::to_string);
            if child_ids == expected_children {
                break;
            }
            sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("expected persisted child tree");
}

/// 断言线程未被加载（`get_thread` 返回 `ThreadNotFound` 且 ID 匹配）。
async fn assert_thread_not_loaded(manager: &ThreadManager, thread_id: ThreadId) {
    match manager.get_thread(thread_id).await {
        Err(err) => match err.details() {
            CodexErrorDetails::ThreadNotFound(id) => assert_eq!(*id, thread_id),
            _ => panic!("expected ThreadNotFound, got {err:?}"),
        },
        Ok(_) => panic!("expected thread not to be loaded"),
    }
}

// ---- 以下为测试用例 ----

/// 测试：管理器被丢弃后，`send_input` 应返回错误。
#[tokio::test]
async fn send_input_errors_when_manager_dropped() {
    let control = LocalAgentControl::default();
    let err = control
        .send_input(ThreadId::new(), text_input("hello"), Default::default())
        .await
        .expect_err("send_input should fail without a manager");
    assert_eq!(
        err.to_string(),
        "unsupported operation: thread manager dropped"
    );
}

/// 测试：无管理器时 `get_status` 返回 `NotFound`。
#[tokio::test]
async fn get_status_returns_not_found_without_manager() {
    let control = LocalAgentControl::default();
    let got = control.get_status(ThreadId::new()).await;
    assert_eq!(got, AgentStatus::NotFound);
}

/// 测试：`TurnStarted` 事件应推导出 `Running` 状态。
#[tokio::test]
async fn on_event_updates_status_from_task_started() {
    let status = agent_status_from_event(&EventMsg::TurnStarted(TurnStartedEvent {
        turn_attribution: None,
        turn_id: "turn-1".to_string(),
        root_turn_id: None,
        trace_id: None,
        started_at: None,
        model_context_window: None,
        collaboration_mode_kind: ModeKind::Default,
    }));
    assert_eq!(status, Some(AgentStatus::Running));
}

/// 测试：`TurnComplete` 事件在无错误时推导为 `Completed(Some("done"))`，
/// 有错误时推导为 `Errored("denied")`。
#[tokio::test]
async fn on_event_updates_status_from_task_complete() {
    for (error, expected) in [
        (None, AgentStatus::Completed(Some("done".to_string()))),
        (
            Some(ErrorEvent {
                misalignment: None,
                message: "denied".to_string(),
                codex_error_info: None,
            }),
            AgentStatus::Errored("denied".to_string()),
        ),
    ] {
        let status = agent_status_from_event(&EventMsg::TurnComplete(TurnCompleteEvent {
            root_turn_id: None,
            turn_id: "turn-1".to_string(),
            started_at: None,
            last_agent_message: Some("done".to_string()),
            error,
            completed_at: None,
            duration_ms: None,
            time_to_first_token_ms: None,
        }));
        assert_eq!(status, Some(expected));
    }
}

/// 测试：`Error` 事件应推导出 `Errored("boom")`。
#[tokio::test]
async fn on_event_updates_status_from_error() {
    let status = agent_status_from_event(&EventMsg::Error(ErrorEvent {
        misalignment: None,
        message: "boom".to_string(),
        codex_error_info: None,
    }));

    let expected = AgentStatus::Errored("boom".to_string());
    assert_eq!(status, Some(expected));
}

/// 测试：`TurnAborted` 事件应推导出 `Interrupted`。
#[tokio::test]
async fn on_event_updates_status_from_turn_aborted() {
    let status = agent_status_from_event(&EventMsg::TurnAborted(TurnAbortedEvent {
        root_turn_id: None,
        turn_id: Some("turn-1".to_string()),
        started_at: None,
        reason: TurnAbortReason::Interrupted,
        error: None,
        completed_at: None,
        duration_ms: None,
    }));

    let expected = AgentStatus::Interrupted;
    assert_eq!(status, Some(expected));
}

/// 测试：`ShutdownComplete` 事件应推导出 `Shutdown`。
#[tokio::test]
async fn on_event_updates_status_from_shutdown_complete() {
    let status = agent_status_from_event(&EventMsg::ShutdownComplete);
    assert_eq!(status, Some(AgentStatus::Shutdown));
}

/// 测试：派生失败上下文可区分“执行容量”与“驻留容量”两种情形。
///
/// 断言两者都带 `AgentLimitReached` 错误种类与相同错误消息，但 `agent_context`
/// 分别为 `ExecutionCapacity` 与 `ResidencyCapacity`。
#[tokio::test]
async fn spawn_failure_context_distinguishes_execution_and_residency_capacity() {
    let mut harness = AgentControlHarness::new().await;
    // 会话最大并发线程数 2。
    harness
        .config
        .multi_agent_v2
        .max_concurrent_threads_per_session = 2;
    // 执行限制器初始化为 1。
    harness
        .control
        .runtime
        .agent_execution_limiter
        .initialize(/*max_threads*/ 1);
    let source = SessionSource::SubAgent(SubAgentSource::Other("worker".to_string()));
    // 占用执行容量。
    let running = harness
        .control
        .execution_guard(MultiAgentVersion::V2, &source);
    // 再次申请应因执行容量耗尽而失败。
    let execution_error = harness
        .control
        .ensure_execution_capacity(MultiAgentVersion::V2, &source)
        .expect_err("running turn fills execution capacity");
    drop(running);
    // 释放后应恢复可申请。
    harness
        .control
        .ensure_execution_capacity(MultiAgentVersion::V2, &source)
        .expect("execution capacity released");

    // 占用驻留容量。
    let state = harness.control.runtime.upgrade().unwrap();
    let membership = harness.control.runtime.admit_start().unwrap();
    let _resident = harness
        .control
        .reserve_v2_residency_slot(
            &state,
            &harness.config,
            &membership,
            /*protected_thread_id*/ None,
        )
        .await
        .expect("first pending resident fits");
    // 再次申请应因驻留容量耗尽而失败。
    let residency_error = match harness
        .control
        .reserve_v2_residency_slot(
            &state,
            &harness.config,
            &membership,
            /*protected_thread_id*/ None,
        )
        .await
    {
        Ok(_) => panic!("pending resident fills residency capacity"),
        Err(err) => err,
    };
    // 断言两者的上下文、错误种类与消息。
    assert_eq!(
        [execution_error, residency_error].map(|err| (
            err.agent_context(),
            CodexErrKind::from(&err),
            err.to_string(),
        )),
        [
            (
                Some(AgentErrorContext::ExecutionCapacity),
                CodexErrKind::AgentLimitReached,
                "agent thread limit reached".to_string()
            ),
            (
                Some(AgentErrorContext::ResidencyCapacity),
                CodexErrKind::AgentLimitReached,
                "agent thread limit reached".to_string()
            ),
        ],
    );
}

/// 测试：派生失败上下文在“管理器不可用”与“fork 历史错误”下仍被保留。
#[tokio::test]
async fn spawn_failure_context_survives_manager_and_fork_errors() {
    let harness = AgentControlHarness::new().await;
    // 无管理器时派生应失败，上下文为 ManagerUnavailable。
    let manager_error = LocalAgentControl::default()
        .spawn_agent(
            harness.config.clone(),
            text_input("hello"),
            /*session_source*/ None,
        )
        .await
        .expect_err("missing manager");
    // fork 模式但缺少父派生调用 ID，应失败，上下文为 ForkHistory。
    let fork_error = harness
        .control
        .spawn_agent_internal(
            harness.config.clone(),
            spawn::SpawnInitialInput::UserInput(text_input("hello")),
            Some(SessionSource::SubAgent(SubAgentSource::Other(
                "worker".to_string(),
            ))),
            SpawnAgentOptions {
                fork_mode: Some(SpawnAgentForkMode::FullHistory),
                ..Default::default()
            },
        )
        .await
        .expect_err("fork requires a parent spawn call id");
    assert_eq!(
        [manager_error, fork_error].map(|err| (err.agent_context(), CodexErrKind::from(&err))),
        [
            (
                Some(AgentErrorContext::ManagerUnavailable),
                CodexErrKind::UnsupportedOperation
            ),
            (Some(AgentErrorContext::ForkHistory), CodexErrKind::Fatal),
        ],
    );
}

/// 测试：子代理启动期间遇到运行时关闭，应保留关闭错误并正确关闭已发布的边。
#[tokio::test]
async fn spawn_failure_context_preserves_shutdown_during_child_startup() {
    let harness = AgentControlHarness::new().await;
    let state = harness.control.runtime.upgrade().expect("live manager");
    let parent_id = ThreadId::new();
    // 发起一次派生（子代理来源指向 parent_id）。
    let spawn = harness.control.spawn_agent(
        harness.config.clone(),
        text_input("hello"),
        Some(SessionSource::SubAgent(SubAgentSource::ThreadSpawn {
            parent_thread_id: parent_id,
            depth: 1,
            agent_path: None,
            agent_nickname: None,
            agent_role: None,
        })),
    );
    tokio::pin!(spawn);
    let shutdown = {
        // 在外层准入之后阻塞父查找。同步轮询，使守卫绝不跨越 await，
        // 包括 futures::poll! 内部隐藏的 await。
        let _threads = state.threads.write().await;
        assert!(
            spawn
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        // 在派生挂起时请求关闭。
        harness.control.runtime.request_shutdown()
    };
    let error = spawn
        .await
        .expect_err("child admission must reject shutdown");
    // 断言错误为 RuntimeShutdown / InvalidRequest。
    assert_eq!(
        (
            error.agent_context(),
            CodexErrKind::from(&error),
            error.to_string(),
        ),
        (
            Some(AgentErrorContext::RuntimeShutdown),
            CodexErrKind::InvalidRequest,
            "agent runtime is shutting down".to_string(),
        ),
    );
    // 等待关闭完成（派生释放其成员关系）。
    shutdown
        .wait()
        .await
        .expect("spawn releases its membership");
    // 断言失败启动关闭了已发布的边（Closed 状态的子代理边数量为 1），且线程未加载。
    let closed_children = harness
        .state_db
        .as_ref()
        .expect("manager should retain state db")
        .list_thread_spawn_children_with_status(
            parent_id,
            codex_state::DirectionalThreadSpawnEdgeStatus::Closed,
        )
        .await
        .expect("closed child edges should load");
    assert_eq!(
        closed_children.len(),
        1,
        "failed startup closes its published edge"
    );
    assert_thread_not_loaded(&harness.manager, closed_children[0]).await;
}

/// 测试：在输入准入后被取消的派生应丢弃子代理（不注册、关闭边、释放成员关系）。
#[tokio::test]
async fn cancelled_spawn_after_input_admission_discards_child() {
    let harness = AgentControlHarness::new().await;
    let state = harness.control.runtime.upgrade().expect("live manager");
    let parent_id = ThreadId::new();
    let mut spawn = harness.control.spawn(SpawnRequest {
        caller: parent_id,
        config: harness.config.clone(),
        input: AgentInput::UserInput(text_input("child task")),
        source: SessionSource::SubAgent(SubAgentSource::ThreadSpawn {
            parent_thread_id: parent_id,
            depth: 1,
            agent_path: None,
            agent_nickname: None,
            agent_role: None,
        }),
        options: SpawnAgentOptions::default(),
    });
    // 轮询直到子代理线程被创建（但派生 future 仍 pending）。
    let child = poll_fn(|cx| {
        assert!(spawn.as_mut().poll(cx).is_pending());
        let threads = state.threads.state.try_read().expect("uncontended manager");
        // 在这个单线程运行时上，session 循环在本 poll 返回前无法消费首个输入。
        // 让派生继续等待其准入回复。
        match threads
            .threads
            .values()
            .find(|thread| !thread.io.tx_sub.is_empty())
        {
            Some(child) => Poll::Ready(Arc::clone(child)),
            None => Poll::Pending,
        }
    })
    .await;
    let child_id = child.session.thread_id();
    // 这个 no-op 走同一 FIFO 提交循环；其凭据证明先前的输入已被准入，
    // 而无需再次轮询派生 future。
    child
        .update_thread_settings(ThreadSettingsOverrides::default())
        .await
        .expect("input admission completed before the settings barrier");
    {
        // 现在只有最终状态查询需要管理器锁。在输入准入之后、后端返回凭据之前取消。
        let _threads = state.threads.write().await;
        assert!(
            spawn
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        drop(spawn);
    }
    // 取消的派生不应留下已接受的子代理注册。
    assert!(
        harness.control.get_agent_metadata(child_id).is_none(),
        "cancelled spawn must not leave an accepted child registered"
    );
    child.wait_until_terminated().await;
    assert_thread_not_loaded(&harness.manager, child_id).await;
    // 关闭请求释放树成员关系。
    harness
        .control
        .runtime
        .request_shutdown()
        .wait()
        .await
        .expect("provisional cleanup releases tree membership");
    // 断言关闭的边为 child_id。
    assert_eq!(
        harness
            .state_db
            .as_ref()
            .expect("manager should retain state db")
            .list_thread_spawn_children_with_status(
                parent_id,
                codex_state::DirectionalThreadSpawnEdgeStatus::Closed,
            )
            .await
            .expect("closed child edge should load"),
        vec![child_id],
        "cancelled startup must close its published edge"
    );
}