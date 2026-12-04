//! 通过 Core 公共运行时接口向代理提供消息板能力。
//!
//! 扩展自身负责后端构建、存储与工具注册。此适配器负责选择配置并提供宿主能力。
//! 它在查找过程中绝不启动或恢复接收者。通知使用常规的 agent-message 调度。
//! 可选启用的本地 MCP 模式使用通用注入入口点进行投递。
//! 永久删除消息板复用线程存储已有的宿主清理回调。
//!
//! 通过 Core 公共运行时接口向代理提供消息板能力。

#![deny(clippy::print_stdout, clippy::print_stderr)]

use chrono::DateTime;
use chrono::Utc;
use codex_agent_message_board_client::RemoteAgentMessageBoard;
use codex_agent_message_board_extension::BoardBackend;
use codex_agent_message_board_extension::local_board_options;
use codex_core::CodexThread;
use codex_core::MULTI_AGENT_V2_NAMESPACE_DESCRIPTION;
use codex_core::ThreadManager;
use codex_core::config::Config;
use codex_extension_api::ExtensionRegistryBuilder;
use codex_extension_api::ThreadStartInput;
use codex_features::Feature;
use codex_message_board::LocalAgentMessageBoard;
use codex_message_board::LocalBoardConnection;
use codex_message_board::MessageBoardHost;
use codex_message_board::NotificationDelivery;
use codex_message_board::PostPreview;
use codex_protocol::AgentPath;
use codex_protocol::SessionId;
use codex_protocol::ThreadId;
use codex_protocol::error::CodexErr;
use codex_protocol::error::CodexErrorDetails;
use codex_protocol::error::Result;
use codex_protocol::protocol::InterAgentCommunication;
use codex_protocol::protocol::MultiAgentVersion;
use codex_protocol::protocol::Op;
use codex_state::SqliteConfig;
use codex_thread_store::ThreadStoreError;
use codex_thread_store::ThreadStoreResult;
use futures::future::BoxFuture;
use std::sync::Arc;
use std::sync::Weak;

/// 为已启用 MAv2 的运行时注册配置好的消息板。
/// 训练场景可以为每棵树共享一个内存消息板，包括临时会话。
pub fn install_agent_message_board(
    registry: &mut ExtensionRegistryBuilder<Config>,
    manager: Weak<ThreadManager>,
) {
    // 安装实时通知投递：从线程存储中取出远程消息板与本地宿主。
    codex_agent_message_board_client::install_notifications(registry, |input| {
        let board = input.thread_store.get::<RemoteAgentMessageBoard>()?;
        let host = input.thread_store.get::<LocalBoardHost>()?;
        Some((
            board,
            Arc::new(LocalBoardHost {
                remote_notifications: true,
                ..host.as_ref().clone()
            }),
        ))
    });
    codex_agent_message_board_extension::install(
        registry,
        MULTI_AGENT_V2_NAMESPACE_DESCRIPTION,
        |config: &Config| config.multi_agent_v2.tool_namespace.clone(),
        move |input: &ThreadStartInput<'_, Config>, tree, caller| {
            let config = input.config;
            let connection = input.thread_store.get::<LocalBoardConnection>();
            let in_memory = config.multi_agent_v2.message_board_in_memory;
            // 启用 MCP 特性且没有显式宿主连接时，走本地 MCP 模式。
            let mcp =
                config.features.enabled(Feature::AgentMessageBoardMcp) && connection.is_none();
            // 自动消息板需要 MAv2。内存消息板与显式宿主连接
            // 也适用于隔离的临时运行时。
            if connection.is_none()
                && ((!config.features.enabled(Feature::AgentMessageBoard) && !mcp)
                    || !config.features.enabled(Feature::MultiAgentV2)
                    || (config.ephemeral
                        && !mcp
                        && !in_memory
                        && config.multi_agent_v2.message_board_remote.is_none()))
            {
                return None;
            }
            // 按优先级选择后端：MCP > 显式连接 > 远程 > 内存 > 本地 SQLite。
            let backend = if mcp {
                BoardBackend::Mcp
            } else if let Some(connection) = &connection {
                BoardBackend::Connected(connection.clone())
            } else if let Some(remote) = config.multi_agent_v2.message_board_remote.clone() {
                BoardBackend::Remote {
                    config: remote,
                    http: config.http_client_factory(),
                }
            } else if in_memory {
                BoardBackend::InMemory
            } else {
                BoardBackend::Local(config.sqlite_config().clone())
            };
            Some((
                backend,
                LocalBoardHost {
                    manager: manager.clone(),
                    tree,
                    caller,
                    remote_notifications: false,
                    // MCP 模式走注入路由，其余走原生路由。
                    notification_route: if mcp {
                        NotificationRoute::Injection
                    } else {
                        NotificationRoute::Native
                    },
                    connection,
                },
            ))
        },
    );
}

/// 通过线程存储的删除回调移除已持久化的 agent 消息板数据。
/// 即使消息板特性当前被禁用，清理也会生效。
pub async fn delete_agent_message_boards(
    sqlite: &SqliteConfig,
    thread_ids: &[ThreadId],
) -> ThreadStoreResult<()> {
    let boards = thread_ids
        .iter()
        .copied()
        .map(Into::into)
        .collect::<Vec<_>>();
    LocalAgentMessageBoard::delete_boards(sqlite, &local_board_options(), &boards)
        .await
        .map_err(|err| ThreadStoreError::Internal {
            message: format!("failed to delete agent message boards: {err}"),
        })
}

/// 为现有 agent 树中的本地消息板提供宿主成员关系与时钟。
pub fn local_board_host(manager: Weak<ThreadManager>, root: ThreadId) -> Arc<dyn MessageBoardHost> {
    Arc::new(LocalBoardHost {
        manager,
        tree: root.into(),
        caller: root,
        remote_notifications: false,
        notification_route: NotificationRoute::Native,
        connection: None,
    })
}

/// 本地消息板宿主：持有线程管理器、所属树、调用者及通知路由配置。
#[derive(Clone)]
struct LocalBoardHost {
    manager: Weak<ThreadManager>,
    tree: SessionId,
    caller: ThreadId,
    remote_notifications: bool,
    notification_route: NotificationRoute,
    connection: Option<Arc<LocalBoardConnection>>,
}

/// 通知投递路由：原生 `Op` 提交或模型输入注入。
#[derive(Clone, Copy)]
enum NotificationRoute {
    Native,
    Injection,
}

impl LocalBoardHost {
    /// 获取调用者对应的 `CodexThread`，并校验其属于本消息板。
    async fn actor(&self, caller: ThreadId) -> Result<Arc<CodexThread>> {
        let manager = self
            .manager
            .upgrade()
            .ok_or_else(|| CodexErr::ThreadNotFound(caller))?;
        // 有显式连接时，按“同一消息板”条件查找线程。
        if let Some(connection) = &self.connection {
            return manager
                .get_thread_with_extension::<LocalBoardConnection>(caller, |other| {
                    connection.same_board(other)
                })
                .await;
        }
        let actor = manager.get_thread(caller).await?;
        // 会话 ID 不匹配，或线程本身带连接扩展，则拒绝。
        if actor.startup_metadata().session_id != self.tree
            || actor
                .thread_extension_data()
                .get::<LocalBoardConnection>()
                .is_some()
        {
            return Err(CodexErr::InvalidRequest(
                "agent belongs to another message board".into(),
            ));
        }
        Ok(actor)
    }

    /// 获取调用者在线程树中已注册的 agent 路径，并校验路径归属。
    async fn registered_path(&self, actor: &CodexThread) -> Result<AgentPath> {
        let caller = actor.startup_metadata().thread_id;
        // 显式连接直接返回连接记录的路径。
        if let Some(connection) = &self.connection {
            return connection.caller_path(caller);
        }
        // 否则从会话来源取 agent 路径；根线程默认使用 root 路径。
        let path = actor
            .session_source()
            .get_agent_path()
            .or_else(|| (caller == ThreadId::from(self.tree)).then(AgentPath::root))
            .ok_or_else(|| CodexErr::InvalidRequest("agent has no tree path".into()))?;
        // 解析该路径必须指向调用者自身，确保路径归属正确。
        let resolved = actor.resolve_agent_reference(path.as_str()).await?;
        if resolved != caller {
            return Err(CodexErr::InvalidRequest(
                "agent does not own its tree path".into(),
            ));
        }
        Ok(path)
    }
}

impl MessageBoardHost for LocalBoardHost {
    /// 返回调用者的 agent 路径。
    fn agent_path(&self, caller: ThreadId) -> BoxFuture<'_, Result<AgentPath>> {
        Box::pin(async move {
            let actor = self.actor(caller).await?;
            self.registered_path(&actor).await
        })
    }

    /// 把 agent 路径解析为线程 ID。
    fn resolve_agent(&self, path: AgentPath) -> BoxFuture<'_, Result<ThreadId>> {
        Box::pin(async move {
            // 显式连接模式下，路径形如 `/root/<thread-id>`。
            if self.connection.is_some() {
                let caller = path
                    .as_str()
                    .strip_prefix("/root/")
                    .and_then(|id| ThreadId::from_string(id).ok())
                    .ok_or_else(|| {
                        CodexErr::InvalidRequest("invalid connected board agent path".into())
                    })?;
                return self
                    .actor(caller)
                    .await
                    .map(|actor| actor.startup_metadata().thread_id);
            }
            let actor = self.actor(self.caller).await?;
            actor.resolve_agent_reference(path.as_str()).await
        })
    }

    /// 返回调用者线程的当前时间（需先校验路径归属）。
    fn current_time(&self, caller: ThreadId) -> BoxFuture<'_, Result<DateTime<Utc>>> {
        Box::pin(async move {
            let actor = self.actor(caller).await?;
            self.registered_path(&actor).await?;
            actor.current_time()
        })
    }

    /// 向接收者投递一条消息板预览通知。
    fn notify(
        &self,
        recipient_id: ThreadId,
        post: PostPreview,
    ) -> BoxFuture<'_, Result<NotificationDelivery>> {
        Box::pin(async move {
            // 接收者不存在时视为“跳过非活跃”，不视为错误。
            let recipient = match self.actor(recipient_id).await {
                Ok(thread) => thread,
                Err(error) if matches!(error.details(), CodexErrorDetails::ThreadNotFound(_)) => {
                    return Ok(NotificationDelivery::SkippedInactive);
                }
                Err(error) => return Err(error),
            };
            let recipient_path = self.registered_path(&recipient).await?;
            let communication = InterAgentCommunication::new(
                post.metadata.author.clone(),
                recipient_path,
                Vec::new(),
                post.notification_text(),
                /*trigger_turn*/ false,
            );
            // 远程元数据不可信。对超长通知直接跳过而不关闭接收器；
            // 帖子仍可通过消息板工具获取。
            if self.remote_notifications
                && communication.content.len()
                    + communication.author.as_str().len()
                    + communication.recipient.as_str().len()
                    > 1024
            {
                return Err(CodexErr::InvalidRequest(
                    "remote board notice exceeds the context budget".into(),
                ));
            }
            // 按路由投递：注入模式仅对启用原生工具的 MAv2 线程生效，否则回退到 Op 提交。
            match self.notification_route {
                NotificationRoute::Injection
                    if recipient.multi_agent_version() == Some(MultiAgentVersion::V2)
                        && !recipient.config().await.multi_agent_v2.disable_native_tools =>
                {
                    recipient
                        .inject_response_items(vec![communication.to_model_input_item()])
                        .await?;
                }
                NotificationRoute::Native | NotificationRoute::Injection => {
                    recipient
                        .submit(Op::InterAgentCommunication {
                            communication,
                            start_options: Default::default(),
                        })
                        .await?;
                }
            }
            Ok(NotificationDelivery::Accepted)
        })
    }
}