use super::ContextualUserFragment;
use super::world_state::PreviousSectionState;
use super::world_state::WorldStateSection;
use crate::config::TokenBudgetConfig;
use crate::context::world_state::Placement;
use crate::context::world_state::SectionTransition;
use crate::context::world_state::WorldStateUpdate;
use crate::context::world_state::WorldStateUpdateContent;
use crate::state::AutoCompactWindowIds;
use codex_context_fragments::AnnotatedContent;
use codex_context_fragments::message_from_parts;
use codex_protocol::AgentPath;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::FunctionCallOutputPayload;
use codex_protocol::models::ResponseItem;
use codex_protocol::models::input_text;
use codex_protocol::protocol::CONTEXT_WINDOW_CLOSE_TAG;
use codex_protocol::protocol::CONTEXT_WINDOW_GUIDANCE_CLOSE_TAG;
use codex_protocol::protocol::CONTEXT_WINDOW_GUIDANCE_OPEN_TAG;
use codex_protocol::protocol::CONTEXT_WINDOW_OPEN_TAG;

// 上下文窗口预算信息结构体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TokenBudgetContext {
    agent_path: AgentPath,
    ids: AutoCompactWindowIds,
    as_tool_output: bool,
}

impl TokenBudgetContext {
    // 创建上下文窗口预算实例，并根据配置确定输出方式。
    pub(crate) fn new(
        agent_path: AgentPath,
        ids: AutoCompactWindowIds,
        token_budget: Option<&TokenBudgetConfig>,
    ) -> Self {
        Self {
            agent_path,
            ids,
            as_tool_output: token_budget.is_some_and(|budget| budget.context_window_as_tool_output),
        }
    }

    // 生成包含代理名称和上下文窗口标识的描述文本。
    fn description(&self) -> String {
        let first_window_id = &self.ids.first_window_id;
        let window_id = &self.ids.window_id;
        let mut lines = vec![
            format!("Agent name: {}", self.agent_path),
            format!("First context window id: {first_window_id}"),
            format!("Current context window id: {window_id}"),
        ];
        // 存在上一个上下文窗口时，追加其标识。
        if let Some(previous_window_id) = &self.ids.previous_window_id {
            lines.push(format!("Previous context window id: {previous_window_id}"));
        }
        lines.join("\n")
    }

    /// 将上下文窗口信息与当前窗口提供的提示内容一起渲染。
    pub(crate) fn render_with_hints(&self, hints: Vec<AnnotatedContent>) -> ResponseItem {
        // 配置为工具输出时，将描述和提示内容合并为工具调用结果。
        if self.as_tool_output {
            let mut text = self.description();
            for hint in hints {
                // 提取提示内容中的文本并追加到结果中。
                if let Some(hint) = hint.into_parts().0.into_text() {
                    text.push('\n');
                    text.push_str(&hint);
                }
            }
            return ResponseItem::FunctionCallOutput {
                id: None,
                call_id: None,
                namespace: Some("agent".into()),
                name: Some("thread_hint".into()),
                output: FunctionCallOutputPayload::from_text(text),
                internal_chat_message_metadata_passthrough: None,
            };
        }
        // 获取上下文窗口的起止标记。
        let (open, close) = self.markers();
        // 创建带有内容类型和元数据的注释内容。
        let annotate = |content| {
            AnnotatedContent::from_parts(content, self.content_kind(), self.content_metadata())
        };
        // 按顺序添加开始标记和上下文窗口描述。
        let mut content = vec![annotate(input_text(open)), annotate(self.body())];
        // 依次追加提示内容及换行符。
        for hint in hints {
            content.push(hint);
            content.push(annotate(input_text("\n")));
        }
        // 添加结束标记并组装最终消息。
        content.push(annotate(input_text(close)));
        message_from_parts(self.role(), content)
    }
}

impl ContextualUserFragment for TokenBudgetContext {
    // 返回上下文窗口预算的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("token_budget.context_window".to_string())
    }

    // 指定上下文预算信息的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回上下文窗口预算的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义上下文窗口的 XML 标记。
    fn type_markers() -> (&'static str, &'static str) {
        (CONTEXT_WINDOW_OPEN_TAG, CONTEXT_WINDOW_CLOSE_TAG)
    }

    // 将上下文窗口描述转换为文本内容。
    fn body(&self) -> ContentItem {
        input_text(format!("\n{}\n", self.description()))
    }
}

impl WorldStateSection for TokenBudgetContext {
    // 定义世界状态中上下文窗口部分的唯一标识。
    const ID: &'static str = "context_window";
    type Snapshot = AgentPath;

    // 根据前后状态差异生成上下文窗口更新。
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        let mut updates = Vec::new();
        // 仅当已知的上一次代理路径与当前路径不同时生成更新。
        if matches!(previous, PreviousSectionState::Known(path) if path != &self.agent_path) {
            updates.push(if self.as_tool_output {
                // 工具输出模式下，将上下文窗口信息作为独立工具输出。
                WorldStateUpdate {
                    placement: Placement::Standalone,
                    content: WorldStateUpdateContent::Item(Box::new(
                        self.render_with_hints(Vec::new()),
                    )),
                }
            } else {
                // 普通模式下，将上下文窗口信息作为独立片段更新。
                WorldStateUpdate::fragment(self.clone()).standalone()
            });
        }
        // 返回当前代理路径快照和生成的更新列表。
        (Some(self.agent_path.clone()), updates)
    }
}

// 上下文窗口使用指导信息结构体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContextWindowGuidance {
    message: String,
}

impl ContextWindowGuidance {
    // 创建包含指定指导信息的实例。
    pub(crate) fn new(message: &str) -> Self {
        Self {
            message: message.to_string(),
        }
    }
}

impl ContextualUserFragment for ContextWindowGuidance {
    // 返回上下文窗口指导信息的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("token_budget.context_window_guidance".to_string())
    }

    // 指定指导信息的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回指导信息的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义上下文窗口指导信息的 XML 标记。
    fn type_markers() -> (&'static str, &'static str) {
        (
            CONTEXT_WINDOW_GUIDANCE_OPEN_TAG,
            CONTEXT_WINDOW_GUIDANCE_CLOSE_TAG,
        )
    }

    // 将上下文窗口指导信息转换为文本内容。
    fn body(&self) -> ContentItem {
        input_text(format!("\n{}\n", self.message))
    }
}

// 上下文窗口剩余 Token 数量结构体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TokenBudgetRemainingContext {
    tokens_left: Option<i64>,
}

impl TokenBudgetRemainingContext {
    // 创建包含已知剩余 Token 数量的实例。
    pub(crate) fn new(tokens_left: i64) -> Self {
        Self {
            tokens_left: Some(tokens_left),
        }
    }

    // 创建剩余 Token 数量未知的实例。
    pub(crate) fn unknown() -> Self {
        Self { tokens_left: None }
    }
}

impl ContextualUserFragment for TokenBudgetRemainingContext {
    // 返回剩余 Token 数量的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("token_budget.remaining_tokens".to_string())
    }

    // 指定剩余 Token 信息的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回剩余 Token 信息的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义空的起止标记。
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 根据剩余 Token 数量是否已知生成提示文本。
    fn body(&self) -> ContentItem {
        input_text(match self.tokens_left {
            // 已知剩余数量时显示具体数值。
            Some(tokens_left) => {
                format!("You have {tokens_left} tokens left in this context window.")
            }
            // 未知剩余数量时返回默认提示。
            None => "You have unknown tokens left in this context window.".to_string(),
        })
    }
}

// Token 预算提醒结构体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TokenBudgetReminder {
    message: String,
}

impl TokenBudgetReminder {
    // 创建预算提醒，并替换模板中的剩余数量占位符。
    pub(crate) fn new(message_template: &str, n_remaining: i64) -> Self {
        Self {
            message: message_template.replace("{n_remaining}", &n_remaining.to_string()),
        }
    }
}

impl ContextualUserFragment for TokenBudgetReminder {
    // 返回 Token 预算提醒的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("token_budget.reminder".to_string())
    }

    // 指定预算提醒的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回预算提醒的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义空的起止标记。
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 将预算提醒文本转换为 ContentItem。
    fn body(&self) -> ContentItem {
        input_text(self.message.clone())
    }
}

// 自动压缩失败时使用的备用提示结构体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AutoCompactFallbackPrompt {
    message: String,
}

impl AutoCompactFallbackPrompt {
    // 创建自动压缩备用提示实例。
    pub(crate) fn new(message: &str) -> Self {
        Self {
            message: message.to_string(),
        }
    }
}

impl ContextualUserFragment for AutoCompactFallbackPrompt {
    // 返回自动压缩备用提示的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("compaction.auto_fallback_prompt".to_string())
    }

    // 指定备用提示的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回备用提示的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义空的起止标记。
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 将备用提示文本转换为 ContentItem。
    fn body(&self) -> ContentItem {
        input_text(self.message.clone())
    }
}