//! 仅在状态变化时追加的有界命令会话快照。
//! 实时进程状态是权威的；持久化快照仅用于抑制重复更新。

// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;
// 引入有序映射类型
use std::collections::BTreeMap;

// 会话数量上限
const MAX_SESSIONS: usize = 16;

// 命令会话状态枚举
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) enum CommandSessionStatus {
    // 运行中
    Running,
    // 已退出
    Exited,
}

// 单个命令会话信息
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct CommandSession {
    // 会话 ID
    pub(crate) session_id: i32,
    // 会话状态
    pub(crate) status: CommandSessionStatus,
    // 是否正在使用中
    pub(crate) in_use: bool,
}

// 命令会话集合状态
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct CommandSessionsState {
    // 会话 ID 到会话的映射
    sessions: BTreeMap<i32, CommandSession>,
    // 被省略的会话数量
    omitted: usize,
    // 轮询是否不可用
    #[serde(default)]
    pub(crate) polling_unavailable: bool,
}

// 命令会话集合状态实现块
impl CommandSessionsState {
    // 从会话迭代器构造状态，超出上限时丢弃并计数
    pub(crate) fn new(sessions: impl Iterator<Item = CommandSession>) -> Self {
        // 初始化为空状态
        let mut state = Self::default();
        for session in sessions {
            // 插入会话，若超出上限则移除最大 ID 并累加省略计数
            state.sessions.insert(session.session_id, session);
            if state.sessions.len() > MAX_SESSIONS {
                state.sessions.pop_last();
                state.omitted += 1;
            }
        }
        state
    }
}

// 为命令会话集合状态实现世界状态节 trait
impl WorldStateSection for CommandSessionsState {
    // 节标识常量
    const ID: &'static str = "command_sessions";
    // 快照类型为自身
    type Snapshot = Self;

    // 支持保留片段匹配器
    fn has_retained_fragment_matcher() -> bool {
        true
    }

    // 判断保留片段是否匹配
    fn matches_retained_fragment(role: &str, text: &str) -> bool {
        role == "developer" && Self::matches_text(text)
    }

    // 渲染与上一快照的差异，仅在状态变化时更新
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 与上一快照相同时无需更新
        if matches!(previous, PreviousSectionState::Known(previous) if previous == self) {
            return (None, Vec::new());
        }
        (
            Some(self.clone()),
            vec![WorldStateUpdate::fragment(self.clone())],
        )
    }
}

/// 禁用时清除过期的句柄，或在轮询不可用时保留活动句柄。
#[derive(Default)]
pub(crate) struct DisabledCommandSessionsState(pub(crate) CommandSessionsState);

// 为禁用态命令会话状态实现世界状态节 trait
impl WorldStateSection for DisabledCommandSessionsState {
    // 复用命令会话集合的节标识
    const ID: &'static str = CommandSessionsState::ID;
    // 快照类型为命令会话集合状态
    type Snapshot = CommandSessionsState;

    // 旧版片段匹配委托给命令会话集合状态
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        CommandSessionsState::matches_retained_fragment(role, text)
    }

    // 渲染差异：仅当无历史且当前为空时不输出
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        match previous {
            PreviousSectionState::Absent if self.0.sessions.is_empty() => (None, Vec::new()),
            PreviousSectionState::Absent
            | PreviousSectionState::Unknown
            | PreviousSectionState::Known(_) => self.0.render_diff(previous),
        }
    }
}

// 为命令会话集合状态实现带上下文用户片段 trait
impl ContextualUserFragment for CommandSessionsState {
    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("exec.command_sessions".to_string())
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回命令会话的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        ("<command_sessions>", "</command_sessions>")
    }

    // 生成片段正文内容
    fn body(&self) -> ContentItem {
        // 此 developer 片段仅含 harness 分配的 ID 与固定生命周期标签，
        // 最多 16 条可使内容保持在 2 KiB 以下
        let mut text = String::from(
            "Current command sessions for this thread (supersedes earlier snapshots). Exited sessions retain results for write_stdin. In-use sessions are temporarily busy with a tool interaction or result finalization.\n",
        );
        // 轮询不可用时追加提示
        if self.polling_unavailable {
            text.push_str("write_stdin is unavailable with the current tool set.\n");
        }
        // 无会话且无省略时输出 None
        if self.sessions.is_empty() && self.omitted == 0 {
            text.push_str("None.");
        }
        // 逐条输出会话状态
        for session in self.sessions.values() {
            let id = session.session_id;
            let status = match session.status {
                CommandSessionStatus::Running => "running",
                CommandSessionStatus::Exited => "exited; poll to collect",
            };
            let in_use = if session.in_use { "; in use" } else { "" };
            text.push_str(&format!("{id}: {status}{in_use}\n"));
        }
        // 有省略会话时追加不完整提示
        if self.omitted > 0 {
            let omitted = self.omitted;
            text.push_str(&format!(
                "{omitted} additional sessions omitted; this snapshot is incomplete."
            ));
        }
        input_text(format!("\n{}\n", text.trim_end()))
    }
}