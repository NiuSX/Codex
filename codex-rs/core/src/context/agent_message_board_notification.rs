//! 识别已保存的用户角色消息中的旧版公告板通知。新通知使用代理邮件。

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 代理消息公告板通知片段
pub(crate) struct AgentMessageBoardNotification;

// 为代理消息公告板通知实现带上下文用户片段 trait
impl ContextualUserFragment for AgentMessageBoardNotification {
    // 返回角色为 assistant
    fn role(&self) -> &'static str {
        "assistant"
    }
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("agent_message_board.notification".into())
    }
    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        ("", "")
    }
    // 返回类型标记，用于识别此格式写入之前 rollout 中的用户角色通知
    fn type_markers() -> (&'static str, &'static str) {
        (
            "<agent_message_board_notification>",
            "</agent_message_board_notification>",
        )
    }
    // 返回空正文内容
    fn body(&self) -> ContentItem {
        input_text(String::new())
    }
}