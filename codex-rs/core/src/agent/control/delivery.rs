//! Converts agent messages into attributed input while preserving their wake mode.
//! 将代理消息转换为带来源归属的输入，同时保留其唤醒模式（wake mode）。

use crate::agent::types::AgentMessage;
use crate::agent::types::MessageDeliveryMode;
use crate::context::ContextualUserFragment;
use crate::context::InterAgentMessage;
use crate::context::InterAgentMessageType;
use codex_protocol::AgentPath;
use codex_protocol::protocol::InterAgentCommunication;

impl AgentMessage {
    /// 将代理消息转换为代理间通信对象（InterAgentCommunication）。
    /// 根据投递模式决定是否触发新一轮轮次（trigger_turn）。
    pub(crate) fn into_communication(
        self,
        author: AgentPath,
        recipient: AgentPath,
        mode: MessageDeliveryMode,
    ) -> InterAgentCommunication {
        // 仅当投递模式为 TriggerTurn 时才唤醒/触发新轮次。
        let trigger_turn = mode == MessageDeliveryMode::TriggerTurn;
        match self {
            // 加密消息：直接以加密形式构造通信对象。
            Self::Encrypted(message) => InterAgentCommunication::new_encrypted(
                author,
                recipient,
                Vec::new(),
                message,
                trigger_turn,
            ),
            // 明文消息：需先渲染为带归属的上下文文本，再构造通信对象。
            Self::Plaintext(message) => {
                // 根据投递模式确定消息类型：
                // - QueueOnly：普通消息（仅入队，不唤醒）
                // - TriggerTurn：新任务（触发新一轮）
                let message_type = match mode {
                    MessageDeliveryMode::QueueOnly => InterAgentMessageType::Message,
                    MessageDeliveryMode::TriggerTurn => InterAgentMessageType::NewTask,
                };
                // 构造带接收方、发送方归属信息的代理间消息，并渲染为文本内容。
                let content = InterAgentMessage::new(
                    message_type,
                    recipient.clone(),
                    author.clone(),
                    message,
                )
                .render()
                .into_text()
                .unwrap_or_default();
                InterAgentCommunication::new(author, recipient, Vec::new(), content, trigger_turn)
            }
        }
    }
}