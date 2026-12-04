//! 消息板的类型化远程实现。HTTP 策略由调用方提供；
//! 读写操作绝不会回退到私有的本地消息板。
//! 实时通知帧在 SSE 解析前会先做大小限制。

use crate::protocol::AccessToken;
use crate::protocol::BoardNotification;
use crate::protocol::Call;
use crate::protocol::Failure;
use crate::protocol::MAX_BODY;
use crate::protocol::MAX_RESPONSE;
use crate::protocol::Operation;
use crate::protocol::PermissionDeniedDetails;
use crate::protocol::Registration;
use crate::protocol::Watch;
use anyhow::Context;
use chrono::DateTime;
use chrono::Utc;
use codex_http_client::HttpClient;
use codex_http_client::HttpResponse;
use codex_message_board::AgentMessageBoard;
use codex_message_board::AppendRequest;
use codex_message_board::ChannelPage;
use codex_message_board::ChannelQuery;
use codex_message_board::ChannelSummary;
use codex_message_board::CreateChannelRequest;
use codex_message_board::Page;
use codex_message_board::PermissionDenied;
use codex_message_board::PostContent;
use codex_message_board::PostMetadata;
use codex_message_board::PostPreview;
use codex_message_board::PostQuery;
use codex_message_board::PostRequest;
use codex_message_board::ReadPostRequest;
use codex_message_board::ReadThreadRequest;
use codex_message_board::SubscriptionRequest;
use codex_message_board::SubscriptionState;
use codex_message_board::ThreadPage;
use codex_message_board::ThreadQuery;
use codex_message_board::ThreadSummary;
use codex_message_board::UpsertChannelRequest;
use codex_protocol::AgentPath;
use codex_protocol::SessionId;
use codex_protocol::ThreadId;
use codex_protocol::error::CodexErr;
use codex_protocol::error::Result;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::error::Error;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;
use url::Url;

/// 某个会话消息板的客户端。使用共享 HTTP 客户端已配置的代理与 CA 策略。
#[derive(Clone)]
pub struct RemoteAgentMessageBoard {
    /// 共享的 HTTP 客户端。
    http: HttpClient,
    /// 已完成路径拼接的消息板基础 URL。
    board_url: Url,
    /// 该消息板所属的会话 ID。
    board: SessionId,
    /// 访问令牌。
    token: AccessToken,
    /// 用于为新建频道/发帖生成时间戳的时钟，按调用线程取值。
    clock: Arc<dyn Fn(ThreadId) -> BoxFuture<'static, Result<DateTime<Utc>>> + Send + Sync>,
}

impl RemoteAgentMessageBoard {
    /// 校验 HTTP(S) 端点，并把消息板路径追加到其可选的路径前缀之后。
    pub fn new(
        http: HttpClient,
        endpoint: &str,
        board: SessionId,
        token: AccessToken,
    ) -> anyhow::Result<Self> {
        let mut board_url = Url::parse(endpoint).context("invalid message-board endpoint")?;
        // 必须是带 host 的 http/https URL。
        anyhow::ensure!(
            matches!(board_url.scheme(), "http" | "https") && board_url.host_str().is_some(),
            "message-board endpoint must be an HTTP(S) URL"
        );
        // 不允许携带 query 或 fragment。
        anyhow::ensure!(
            board_url.query().is_none() && board_url.fragment().is_none(),
            "message-board endpoint must not contain a query or fragment"
        );
        board_url.set_path(&format!(
            "{}/v1/boards/{board}",
            board_url.path().trim_end_matches('/')
        ));
        Ok(Self {
            http,
            board_url,
            board,
            token,
            // 默认时钟直接返回当前 UTC 时间。
            clock: Arc::new(|_| Box::pin(async { Ok(Utc::now()) })),
        })
    }

    /// 使用调用线程的时钟为新频道和帖子生成时间戳。
    pub fn with_clock(
        mut self,
        clock: impl Fn(ThreadId) -> BoxFuture<'static, Result<DateTime<Utc>>> + Send + Sync + 'static,
    ) -> Self {
        self.clock = Arc::new(clock);
        self
    }

    /// 创建消息板，返回会话 ID。
    pub async fn create_board(&self) -> Result<SessionId> {
        let response = self
            .http
            .request(http::Method::PUT, self.url(""))
            .bearer_auth(&self.token.0)
            .timeout(Duration::from_secs(/*secs*/ 30))
            .send()
            .await
            .map_err(transport_error)?;
        decode(response).await
    }

    /// 删除消息板。
    pub async fn delete_board(&self) -> Result<()> {
        let response = self
            .http
            .delete(self.url(""))
            .bearer_auth(&self.token.0)
            .timeout(Duration::from_secs(/*secs*/ 30))
            .send()
            .await
            .map_err(transport_error)?;
        // 成功时无需解析响应体。
        if response.status().is_success() {
            Ok(())
        } else {
            decode(response).await
        }
    }

    /// 注册该会话的 agents。返回的会话令牌在重试时保持稳定。
    pub async fn register_members(
        &self,
        members: HashMap<ThreadId, AgentPath>,
    ) -> Result<AccessToken> {
        let response = self
            .http
            .post(self.url("/members"))
            .bearer_auth(&self.token.0)
            .json(&Registration { members })
            .timeout(Duration::from_secs(/*secs*/ 30))
            .send()
            .await
            .map_err(transport_error)?;
        decode(response).await
    }

    /// 打开一个实时接收器，并等待服务完成注册。
    /// 包括就绪确认或错误响应体在内的整个建立过程有 30 秒截止时间。
    /// 回合结束时丢弃它。重新打开不会重放之前的预览。
    pub async fn notifications(
        &self,
        caller: ThreadId,
        turn_id: String,
    ) -> Result<BoardNotifications> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(/*secs*/ 30);
        let response = tokio::time::timeout_at(
            deadline,
            self.http
                .post(self.url("/notifications"))
                .bearer_auth(&self.token.0)
                .json(&Watch {
                    caller,
                    turn_id: turn_id.clone(),
                })
                .send(),
        )
        .await
        .map_err(transport_error)?
        .map_err(transport_error)?;
        // 非成功状态：记录告警并尝试解析错误体，最后返回错误。
        if !response.status().is_success() {
            tracing::warn!(
                %caller, %turn_id,
                http_status = response.status().as_u16(),
                "Remote board notification request rejected"
            );
            tokio::time::timeout_at(deadline, decode::<()>(response))
                .await
                .map_err(transport_error)??;
            return Err(transport_error("unexpected notification response"));
        }
        // 在解析器缓冲之前统计线上字节数，遇到空行时重置。
        // 延迟处理 CR，使跨 chunk 的 CRLF 只算作一个行结束符。
        let mut frame_bytes = 0;
        let mut line_empty = true;
        let mut previous_cr = false;
        // 在 SSE 解码器可能无限期保留非法 UTF-8 之前先做校验。
        // 只有不完整的码点（最多三个字节）会跨 chunk 保留。
        let mut utf8 = [0; 4];
        let mut utf8_len = 0;
        let mut chunks = Some(response.bytes_stream());
        let mut events = futures::stream::poll_fn(move |cx| {
            let Some(source) = chunks.as_mut() else {
                return Poll::Ready(None);
            };
            let Some(chunk) = std::task::ready!(source.poll_next_unpin(cx)) else {
                chunks = None;
                return Poll::Ready(None);
            };
            let result = chunk.map_err(transport_error).and_then(|chunk| {
                for &byte in chunk.iter() {
                    // 逐字节校验 UTF-8，遇到非法序列立即报错。
                    if !byte.is_ascii() || utf8_len > 0 {
                        utf8[utf8_len] = byte;
                        utf8_len += 1;
                        match std::str::from_utf8(&utf8[..utf8_len]) {
                            Ok(_) => utf8_len = 0,
                            Err(error) if error.error_len().is_some() => {
                                return Err(transport_error(error));
                            }
                            Err(_) => {}
                        }
                    }
                    // 处理上一个 CR 之后不是 LF 的情况。
                    if previous_cr && byte != b'\n' {
                        if line_empty {
                            frame_bytes = 0;
                        }
                        line_empty = true;
                    }
                    frame_bytes += 1;
                    // 单帧超过服务端限制则报错。
                    if frame_bytes > MAX_BODY {
                        return Err(transport_error("board SSE frame exceeds the service limit"));
                    }
                    match byte {
                        b'\n' => {
                            // 空行表示一帧结束，重置计数。
                            if line_empty {
                                frame_bytes = 0;
                            }
                            line_empty = true;
                        }
                        b'\r' => {}
                        _ => line_empty = false,
                    }
                    previous_cr = byte == b'\r';
                }
                Ok(chunk)
            });
            if result.is_err() {
                chunks = None;
            }
            Poll::Ready(Some(result))
        })
        .eventsource();
        // 等待服务端的就绪事件，受截止时间约束。
        let ready = tokio::time::timeout_at(deadline, events.next())
            .await
            .map_err(transport_error)?
            .ok_or_else(|| transport_error("notification stream closed before readiness"))?
            .map_err(transport_error)?;
        if ready.event != "ready" {
            return Err(transport_error(
                "notification stream did not acknowledge readiness",
            ));
        }
        let stream = events.map(|event| event.map_err(transport_error)).boxed();
        Ok(BoardNotifications {
            caller,
            turn_id,
            stream,
        })
    }

    /// 在消息板基础 URL 后追加路径后缀。
    fn url(&self, suffix: &str) -> Url {
        let mut url = self.board_url.clone();
        url.set_path(&format!("{}{suffix}", url.path()));
        url
    }

    /// 发送一次 `Operation` 调用并解析响应。
    async fn call<T: DeserializeOwned>(&self, caller: ThreadId, operation: Operation) -> Result<T> {
        // 根据操作类型决定是否需要时间戳。
        let timestamp = match &operation {
            Operation::CreateChannel(_) => Some((self.clock)(caller).await?),
            // 服务端可能在不提供新时间戳的情况下重放已提交的帖子。
            // 新帖子仍需要时间戳；绝不使用墙钟时间替代。
            Operation::Post(_) => (self.clock)(caller).await.ok(),
            Operation::ListChannels(_)
            | Operation::ListThreads(_)
            | Operation::SearchPosts(_)
            | Operation::ReadThread(_)
            | Operation::ReadPost(_)
            | Operation::SetSubscription(_) => None,
        };
        let call = Call {
            caller,
            timestamp,
            operation,
        };
        let body = serde_json::to_vec(&call)?;
        // 请求体超过服务端限制时直接拒绝。
        if body.len() > MAX_BODY {
            return Err(CodexErr::InvalidRequest(
                "board request exceeds the service limit".into(),
            ));
        }
        let response = self
            .http
            .post(self.url("/call"))
            .bearer_auth(&self.token.0)
            .header("content-type", "application/json")
            .body(body)
            .timeout(Duration::from_secs(/*secs*/ 30))
            .send()
            .await
            .map_err(transport_error)?;
        decode(response).await
    }
}

/// 为 `AgentMessageBoard` 的操作方法生成转发到 `call` 的样板代码。
macro_rules! operation {
    ($method:ident, $variant:ident, $input:ty, $output:ty) => {
        fn $method(&self, caller: ThreadId, request: $input) -> BoxFuture<'_, Result<$output>> {
            Box::pin(self.call(caller, Operation::$variant(request)))
        }
    };
}

impl AgentMessageBoard for RemoteAgentMessageBoard {
    /// 返回该消息板所属的会话 ID。
    fn identity(&self) -> SessionId {
        self.board
    }
    operation!(
        create_channel,
        CreateChannel,
        CreateChannelRequest,
        ChannelSummary
    );
    operation!(list_channels, ListChannels, ChannelQuery, ChannelPage);
    fn upsert_channel(
        &self,
        _caller: ThreadId,
        _request: UpsertChannelRequest,
    ) -> BoxFuture<'_, Result<()>> {
        // 服务端没有描述更新操作；创建操作的语义也不同。
        Box::pin(async {
            Err(CodexErr::InvalidRequest(
                "remote message boards do not support channel upsert".into(),
            ))
        })
    }
    operation!(post, Post, PostRequest, PostMetadata);
    fn append(
        &self,
        _caller: ThreadId,
        _request: AppendRequest,
    ) -> BoxFuture<'_, Result<PostMetadata>> {
        // 远程协议没有静默写操作，发帖并不等价。
        Box::pin(async {
            Err(CodexErr::InvalidRequest(
                "remote message boards do not support silent append".into(),
            ))
        })
    }
    operation!(list_threads, ListThreads, ThreadQuery, Page<ThreadSummary>);
    operation!(search_posts, SearchPosts, PostQuery, Page<PostPreview>);
    operation!(read_thread, ReadThread, ReadThreadRequest, ThreadPage);
    operation!(read_post, ReadPost, ReadPostRequest, PostContent);
    operation!(
        set_subscription,
        SetSubscription,
        SubscriptionRequest,
        SubscriptionState
    );
}

/// 单个活跃回合的实时接收器。被接受的通知进入主机的普通消息投递前，
/// 帧会先与该接收器的身份进行校验。
pub struct BoardNotifications {
    /// 发起该接收器的调用线程。
    caller: ThreadId,
    /// 所属回合 ID。
    turn_id: String,
    /// 底层 SSE 事件流。
    stream: BoxStream<'static, Result<eventsource_stream::Event>>,
}

impl BoardNotifications {
    /// 跳过单条无效通知。传输与分帧失败仍然作为错误返回。
    pub async fn next(&mut self) -> Result<Option<BoardNotification>> {
        while let Some(event) = self.stream.next().await.transpose()? {
            // 对每条事件做分类校验，决定是返回还是跳过。
            let error_kind = if event.event != "notification" {
                "unexpected_event"
            } else {
                match serde_json::from_str::<BoardNotification>(&event.data) {
                    Ok(notice) => {
                        // 接收者或回合不匹配。
                        if notice.recipient != self.caller || notice.turn_id != self.turn_id {
                            "wrong_recipient_or_turn"
                        // 预览文本过长。
                        } else if notice.post.text_preview.chars().count() > 150 {
                            "oversized_preview"
                        } else {
                            return Ok(Some(notice));
                        }
                    }
                    Err(_) => "invalid_json",
                }
            };
            tracing::warn!(
                caller = %self.caller, turn_id = %self.turn_id, error_kind,
                "Skipping invalid remote board notification"
            );
        }
        Ok(None)
    }
}

/// 读取响应体（带大小上限）并反序列化；非成功状态转为对应错误。
async fn decode<T: DeserializeOwned>(mut response: HttpResponse) -> Result<T> {
    let status = response.status();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        // 响应体超过上限则报错。
        if body.len().saturating_add(chunk.len()) > MAX_RESPONSE {
            return Err(transport_error("board response exceeds the service limit"));
        }
        body.extend_from_slice(&chunk);
    }
    if !status.is_success() {
        let failure: Failure = serde_json::from_slice(&body)
            .with_context(|| format!("invalid board error response (HTTP {status})"))
            .map_err(transport_error)?;
        // 403 + permission_denied 解析为专门的权限错误。
        if status == http::StatusCode::FORBIDDEN && failure.code == "permission_denied" {
            let details: PermissionDeniedDetails = serde_json::from_slice(&body)?;
            return Err(PermissionDenied {
                message: failure.message,
                action: details.action,
                resource: details.resource,
            }
            .into());
        }
        let message = format!("{}: {}", failure.code, failure.message);
        return Err(if status.is_server_error() {
            transport_error(message)
        } else {
            CodexErr::InvalidRequest(message)
        });
    }
    serde_json::from_slice(&body).map_err(CodexErr::from)
}

/// 把任意错误转换为 `CodexErr::Io` 传输错误。
fn transport_error(error: impl Into<Box<dyn Error + Send + Sync>>) -> CodexErr {
    CodexErr::Io(std::io::Error::other(error))
}