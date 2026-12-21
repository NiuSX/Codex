// 引入类型擦除的世界状态节 trait
use super::ErasedWorldStateSection;
// 引入放置策略类型
use super::Placement;
// 引入上一节状态类型
use super::PreviousSectionState;
// 引入世界状态类型
use super::WorldState;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态快照类型
use super::WorldStateSnapshot;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入世界状态更新内容类型
use super::WorldStateUpdateContent;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入响应条目类型
use codex_protocol::models::ResponseItem;

// 渲染一组前后状态对应的节差异文本，用于测试断言
pub(super) fn render_section_cases<'a, S: WorldStateSection>(
    cases: &[(PreviousSectionState<'a, S>, PreviousSectionState<'a, S>)],
) -> String {
    cases
        .iter()
        .map(|(before, after)| {
            // 计算前后状态间的更新
            let updates = render_diff(before, after);
            // 无更新时输出 None，否则逐条渲染更新内容
            let rendered = if updates.is_empty() {
                "\nNone".to_string()
            } else {
                updates
                    .into_iter()
                    .map(|update| match update.content.into_fragment() {
                        // 片段类型输出角色与渲染文本
                        Ok(fragment) => {
                            let rendered = match fragment.render() {
                                ContentItem::InputText { text }
                                | ContentItem::OutputText { text, .. } => text,
                                content => format!("{content:?}"),
                            };
                            format!(" (role - {})\n{rendered}", fragment.role())
                        }
                        // 条目类型输出放置策略与格式化 JSON
                        Err(item) => {
                            let placement = match update.placement {
                                Placement::Prefix => "prefix",
                                Placement::Standalone => "standalone",
                                Placement::Mergeable => "mergeable",
                            };
                            let value = serde_json::to_value(&item)
                                .expect("world-state item should serialize");
                            let content = serde_json::to_string_pretty(&sort_json(value))
                                .expect("world-state item should serialize");
                            format!(" (item - {placement})\n{content}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            // 拼接前后状态与渲染结果
            format!(
                "{} -> {}{rendered}",
                render_state(before),
                render_state(after),
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

// 将上一节状态渲染为字符串
fn render_state<S: WorldStateSection>(state: &PreviousSectionState<'_, S>) -> String {
    match state {
        PreviousSectionState::Absent => "Absent".to_string(),
        PreviousSectionState::Unknown => "Unknown".to_string(),
        PreviousSectionState::Known(section) => render_snapshot(*section),
    }
}

// 计算前后状态间的更新列表
fn render_diff<S: WorldStateSection>(
    before: &PreviousSectionState<'_, S>,
    after: &PreviousSectionState<'_, S>,
) -> Vec<WorldStateUpdate> {
    // after 必须为已知状态，否则无更新
    let PreviousSectionState::Known(after) = after else {
        return Vec::new();
    };
    let previous_snapshot;
    // 将 before 转换为以 JSON 值表示的上一状态
    let previous = match before {
        PreviousSectionState::Absent => PreviousSectionState::Absent,
        PreviousSectionState::Unknown => PreviousSectionState::Unknown,
        PreviousSectionState::Known(before) => {
            previous_snapshot = snapshot_value(*before);
            PreviousSectionState::Known(&previous_snapshot)
        }
    };
    // 委托给类型擦除节的差异渲染并取更新列表
    ErasedWorldStateSection::render_diff(*after, previous, /*retained*/ None).1
}

// 将节快照序列化为排序后的 JSON 字符串
fn render_snapshot<S: WorldStateSection>(section: &S) -> String {
    serde_json::to_string(&sort_json(snapshot_value(section)))
        .expect("world-state section snapshot should serialize")
}

// 递归对 JSON 值的对象键排序
fn sort_json(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Array(values) => {
            serde_json::Value::Array(values.into_iter().map(sort_json).collect())
        }
        serde_json::Value::Object(values) => {
            let mut values = values.into_iter().collect::<Vec<_>>();
            values.sort_by(|(left, _), (right, _)| left.cmp(right));
            serde_json::Value::Object(
                values
                    .into_iter()
                    .map(|(key, value)| (key, sort_json(value)))
                    .collect(),
            )
        }
        value => value,
    }
}

// 获取节从缺失状态渲染出的快照 JSON 值
fn snapshot_value<S: WorldStateSection>(section: &S) -> serde_json::Value {
    ErasedWorldStateSection::render_diff(
        section,
        PreviousSectionState::Absent,
        /*retained*/ None,
    )
    .0
    .expect("world-state section snapshot should serialize to a non-null value")
}

/// 当节产出条目输出时，保持仅文本的节断言显式。
pub(crate) fn expect_fragments(
    updates: Vec<WorldStateUpdate>,
) -> Vec<Box<dyn ContextualUserFragment>> {
    updates
        .into_iter()
        .map(|update| expect_fragment(update.content))
        .collect()
}

// 断言更新内容为片段，否则 panic
fn expect_fragment(content: WorldStateUpdateContent) -> Box<dyn ContextualUserFragment> {
    match content.into_fragment() {
        Ok(fragment) => fragment,
        Err(item) => panic!("expected a context fragment, got {item:?}"),
    }
}

/// 渲染预期至多产出一个上下文片段的节。
pub(crate) trait FragmentSectionTestExt: WorldStateSection {
    // 渲染差异并断言至多返回一个片段
    fn render_fragment_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> (
        Option<Self::Snapshot>,
        Option<Box<dyn ContextualUserFragment>>,
    ) {
        let (snapshot, updates) = self.render_diff(previous);
        let mut fragments = expect_fragments(updates);
        assert!(fragments.len() <= 1, "expected at most one fragment");
        (snapshot, fragments.pop())
    }
}

// 为所有世界状态节自动实现片段测试扩展 trait
impl<S: WorldStateSection> FragmentSectionTestExt for S {}

// 世界状态的测试辅助实现
impl WorldState {
    // 渲染完整上下文并断言仅产出片段（无前缀条目）
    pub(crate) fn render_full_fragments(
        &self,
    ) -> (WorldStateSnapshot, Vec<Box<dyn ContextualUserFragment>>) {
        let (snapshot, updates) = self.render_full();
        let (prefix, context) = super::split_prefix_updates(updates);
        assert!(
            prefix.is_empty(),
            "expected fragments, got prefix {prefix:?}"
        );
        (snapshot, expect_fragments(context))
    }

    // 渲染历史差异并断言仅产出片段
    pub(crate) fn render_history_fragment_diff<'a>(
        &self,
        previous: Option<&WorldStateSnapshot>,
        items: impl IntoIterator<Item = &'a ResponseItem, IntoIter: DoubleEndedIterator> + Clone,
    ) -> (WorldStateSnapshot, Vec<Box<dyn ContextualUserFragment>>) {
        let (snapshot, updates) = self.render_history_diff(previous, items);
        (snapshot, expect_fragments(updates))
    }
}