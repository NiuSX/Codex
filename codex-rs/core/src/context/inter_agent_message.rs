// 引入代理路径类型
use codex_protocol::AgentPath;

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 代理间消息类型枚举
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InterAgentMessageType {
    // 普通消息
    Message,
    // 新任务
    NewTask,
}

// 代理间消息类型实现块
impl InterAgentMessageType {
    // 返回消息类型对应的字符串表示
    fn as_str(self) -> &'static str {
        match self {
            Self::Message => "MESSAGE",
            Self::NewTask => "NEW_TASK",
        }
    }
}

// 代理间消息片段
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InterAgentMessage {
    // 消息类型
    message_type: InterAgentMessageType,
    // 任务名
    task_name: AgentPath,
    // 发送者路径
    sender: AgentPath,
    // 消息载荷
    payload: String,
}

// 代理间消息实现块
impl InterAgentMessage {
    // 以消息类型、任务名、发送者与载荷构造实例
    pub(crate) fn new(
        message_type: InterAgentMessageType,
        task_name: AgentPath,
        sender: AgentPath,
        payload: impl Into<String>,
    ) -> Self {
        Self {
            message_type,
            task_name,
            sender,
            payload: payload.into(),
        }
    }
}

// 为代理间消息实现带上下文用户片段 trait
impl ContextualUserFragment for InterAgentMessage {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("multi_agent.inter_agent_message".to_string())
    }

    // 返回角色为 assistant
    fn role(&self) -> &'static str {
        "assistant"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 类型标记为空
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 返回含消息类型、任务名、发送者与载荷的正文
    fn body(&self) -> ContentItem {
        input_text(format!(
            "Message Type: {}\nTask name: {}\nSender: {}\nPayload:\n{}",
            self.message_type.as_str(),
            self.task_name,
            self.sender,
            self.payload,
        ))
    }
}