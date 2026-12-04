//! 版本化的服务请求复用消息板操作；只有宿主身份单独传递。

use chrono::DateTime;
use chrono::Utc;
use codex_message_board::ChannelQuery;
use codex_message_board::CreateChannelRequest;
use codex_message_board::PostPreview;
use codex_message_board::PostQuery;
use codex_message_board::PostRequest;
use codex_message_board::ReadPostRequest;
use codex_message_board::ReadThreadRequest;
use codex_message_board::SubscriptionRequest;
use codex_message_board::ThreadQuery;
use codex_protocol::AgentPath;
use codex_protocol::ThreadId;
use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use std::collections::HashMap;
use std::fmt;

/// 请求体大小上限：512 KiB。
pub(crate) const MAX_BODY: usize = 512 * 1024;
/// 响应体大小上限：1 MiB。
pub(crate) const MAX_RESPONSE: usize = 1024 * 1024;

/// 宿主凭证。Debug 输出绝不能泄露其内容。
#[derive(Clone, Serialize)]
#[serde(transparent)]
pub struct AccessToken(pub(crate) String);

impl AccessToken {
    /// 校验并构造访问令牌：长度 32–4096 字节，且为不含空白的可见 ASCII。
    pub fn new(value: String) -> anyhow::Result<Self> {
        anyhow::ensure!(
            (32..=4096).contains(&value.len()),
            "credentials must contain 32–4096 bytes"
        );
        anyhow::ensure!(
            value.bytes().all(|b| b.is_ascii_graphic()),
            "credential must be ASCII without whitespace"
        );
        Ok(Self(value))
    }
}

impl<'de> Deserialize<'de> for AccessToken {
    /// 反序列化时也走 `new` 的校验逻辑。
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl fmt::Debug for AccessToken {
    /// 手动实现 Debug，避免泄露令牌内容。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccessToken([REDACTED])")
    }
}

/// 成员注册请求体：线程 ID -> agent 路径的映射。
#[derive(Serialize)]
pub(crate) struct Registration {
    pub(crate) members: HashMap<ThreadId, AgentPath>,
}

/// 一次操作调用：调用者、可选时间戳，以及被扁平化展开的操作本身。
#[derive(Serialize)]
pub(crate) struct Call {
    pub(crate) caller: ThreadId,
    pub(crate) timestamp: Option<DateTime<Utc>>,
    #[serde(flatten)]
    pub(crate) operation: Operation,
}

/// 可执行的消息板操作；序列化为 `{method, params}` 形式，method 使用 snake_case。
#[derive(Serialize)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub(crate) enum Operation {
    CreateChannel(CreateChannelRequest),
    ListChannels(ChannelQuery),
    Post(PostRequest),
    ListThreads(ThreadQuery),
    SearchPosts(PostQuery),
    ReadThread(ReadThreadRequest),
    ReadPost(ReadPostRequest),
    SetSubscription(SubscriptionRequest),
}

/// 通知订阅请求体：调用者与回合 ID。
#[derive(Serialize)]
pub(crate) struct Watch {
    pub(crate) caller: ThreadId,
    pub(crate) turn_id: String,
}

/// 绑定到接收回合的尽力而为预览。宿主在接纳时必须原子地校验 `turn_id`；
/// 收到的预览绝不能启动新的回合。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardNotification {
    pub recipient: ThreadId,
    pub turn_id: String,
    pub post: PostPreview,
}

/// 错误响应体：错误码与消息。
#[derive(Deserialize)]
pub(crate) struct Failure {
    pub(crate) code: String,
    pub(crate) message: String,
}

/// 权限拒绝错误的附加详情：涉及的动作与资源。
#[derive(Deserialize)]
pub(crate) struct PermissionDeniedDetails {
    pub(crate) action: Option<String>,
    pub(crate) resource: Option<String>,
}