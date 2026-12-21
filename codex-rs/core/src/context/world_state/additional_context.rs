//! 将客户端输入渲染为独立条目。WorldState 跟踪它们的指纹与历史 ID。

// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态哈希类型
use super::WorldStateHash;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态快照类型
use super::WorldStateSnapshot;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入带注解内容类型
use codex_context_fragments::AnnotatedContent;
// 引入渲染片段类型
use codex_context_fragments::RenderedFragment;
// 引入响应条目信封类型
use codex_history::ResponseItemEnvelope;
// 引入附加上下文计数指标常量
use codex_otel::ADDITIONAL_CONTEXT_COUNT_METRIC;
// 引入附加上下文值字节分桶常量
use codex_otel::ADDITIONAL_CONTEXT_VALUE_BYTES_BUCKETS;
// 引入附加上下文值字节指标常量
use codex_otel::ADDITIONAL_CONTEXT_VALUE_BYTES_METRIC;
// 引入会话遥测类型
use codex_otel::SessionTelemetry;
// 引入响应条目 ID 类型
use codex_protocol::ResponseItemId;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入内容条目元数据类型
use codex_protocol::models::ContentItemMetadata;
// 引入函数调用输出载荷类型
use codex_protocol::models::FunctionCallOutputPayload;
// 引入响应条目类型
use codex_protocol::models::ResponseItem;
// 引入附加上下文条目类型
use codex_protocol::protocol::AdditionalContextEntry;
// 引入附加上下文种类类型
use codex_protocol::protocol::AdditionalContextKind;
// 引入线程上下文 ID 类型
use codex_thread_context_ids::ThreadContextIds;
// 引入按令牌预算截断中部的函数
use codex_utils_string::truncate_middle_with_token_budget;
// 引入反序列化 trait
use serde::Deserialize;
// 引入有序映射类型
use std::collections::BTreeMap;
// 引入哈希映射类型
use std::collections::HashMap;

// 附加上下文值的最大令牌数
const MAX_ADDITIONAL_CONTEXT_VALUE_TOKENS: usize = 10_000;
// 派生工具名的最大字符数
const MAX_DERIVED_TOOL_NAME_CHARS: usize = 128;

/// 一次交付的客户端提交会替换活动的来源；扩展输入只更新自己的键。
pub(crate) struct AdditionalContextState {
    // 键到响应条目的映射列表
    items: Vec<(String, ResponseItem)>,
    // 线程上下文 ID 生成器
    ids: ThreadContextIds,
    // 是否在上一快照基础上扩展
    extend: bool,
}

// 快照类型：键到哈希与条目 ID 的映射
type Snapshot = BTreeMap<String, (WorldStateHash, ResponseItemId)>;

// 附加上下文状态实现块
impl AdditionalContextState {
    // 从条目映射构造状态，按种类渲染为相应响应条目
    pub(crate) fn new(
        entries: &BTreeMap<String, AdditionalContextEntry>,
        tool_outputs: bool,
        telemetry: &SessionTelemetry,
        ids: &ThreadContextIds,
    ) -> Self {
        // 逐条截断、记录指标并渲染为响应条目
        let items = entries
            .iter()
            .map(|(key, entry)| {
                // 按令牌预算截断值中部并得到原始令牌数
                let (value, original_tokens) = truncate_middle_with_token_budget(
                    &entry.value,
                    MAX_ADDITIONAL_CONTEXT_VALUE_TOKENS,
                );
                Self::record_metrics(entry, value.len(), original_tokens.is_some(), telemetry);
                // 按上下文种类构造对应响应条目
                let item = match entry.kind {
                    AdditionalContextKind::Untrusted if tool_outputs => {
                        ResponseItem::FunctionCallOutput {
                            id: None,
                            call_id: None,
                            name: Some(
                                entry
                                    .name
                                    .clone()
                                    .unwrap_or_else(|| tool_name_from_key(key)),
                            ),
                            namespace: Some("agent".to_owned()),
                            output: FunctionCallOutputPayload::from_text(value),
                            internal_chat_message_metadata_passthrough: None,
                        }
                    }
                    AdditionalContextKind::Untrusted => message(
                        "user",
                        key,
                        format!("<external_{key}>{value}</external_{key}>"),
                    ),
                    AdditionalContextKind::Application => {
                        message("developer", key, format!("<{key}>{value}</{key}>"))
                    }
                };
                (key.clone(), item)
            })
            .collect();
        Self {
            items,
            ids: ids.clone(),
            extend: false,
        }
    }

    // 标记为扩展模式：只更新自身键并保留上一快照
    pub(crate) fn extending(mut self) -> Self {
        self.extend = true;
        self
    }

    // 判断文本是否为 external 包裹的用户文本格式
    pub(crate) fn matches_user_text(text: &str) -> bool {
        text.trim()
            .strip_prefix("<external_")
            .and_then(|rest| rest.split_once('>'))
            .is_some_and(|(key, rest)| rest.ends_with(&format!("</external_{key}>")))
    }

    // 记录附加上下文的计数与字节大小指标
    fn record_metrics(
        entry: &AdditionalContextEntry,
        bounded_bytes: usize,
        truncated: bool,
        telemetry: &SessionTelemetry,
    ) {
        // 将种类映射为指标标签值
        let kind = match entry.kind {
            AdditionalContextKind::Untrusted => "untrusted",
            AdditionalContextKind::Application => "application",
        };
        let truncated = truncated.to_string();
        let mut tags = vec![("kind", kind), ("truncated", truncated.as_str())];
        // 有名称时追加名称标签
        if let Some(name) = entry.name.as_deref() {
            tags.push(("name", name));
        }
        telemetry.counter(ADDITIONAL_CONTEXT_COUNT_METRIC, /*inc*/ 1, &tags);
        // 分别记录截断前与截断后的字节直方图
        for (stage, bytes) in [("before", entry.value.len()), ("after", bounded_bytes)] {
            let mut size_tags = tags.clone();
            size_tags.push(("stage", stage));
            telemetry.histogram_with_boundaries(
                ADDITIONAL_CONTEXT_VALUE_BYTES_METRIC,
                i64::try_from(bytes).unwrap_or(i64::MAX),
                ADDITIONAL_CONTEXT_VALUE_BYTES_BUCKETS.as_slice(),
                &size_tags,
            );
        }
    }
}

// 为附加上下文状态实现世界状态节 trait
impl WorldStateSection for AdditionalContextState {
    // 节标识常量
    const ID: &'static str = "additional_context";
    // 快照类型
    type Snapshot = Snapshot;

    // 有条目时才需持久化
    fn should_persist(&self) -> bool {
        !self.items.is_empty()
    }

    // 渲染与上一快照的差异，生成更新列表与新快照
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 已知上一快照时取出，否则为空
        let previous = match previous {
            PreviousSectionState::Known(previous) => Some(previous),
            PreviousSectionState::Absent | PreviousSectionState::Unknown => None,
        };
        // 扩展模式下克隆上一快照，否则新建空快照
        let mut snapshot = previous
            .filter(|_| self.extend)
            .cloned()
            .unwrap_or_default();
        let mut updates = Vec::new();
        for (key, item) in &self.items {
            // 计算条目的 JSON 指纹哈希
            let hash = WorldStateHash::from_json(&serde_json::json!(item));
            // 指纹相同则复用旧 ID，跳过更新
            if let Some((old_hash, id)) = previous.and_then(|entries| entries.get(key))
                && *old_hash == hash
            {
                snapshot.insert(key.clone(), (hash, id.clone()));
                continue;
            }
            // 取条目 ID 前缀并生成新 ID
            let Some(prefix) = item.id_prefix() else {
                unreachable!("additional context has an item ID")
            };
            let id = self.ids.next_item(prefix);
            // 为条目设置新 ID 并加入更新列表
            let mut item = item.clone();
            item.set_id(Some(id.clone()));
            updates.push(WorldStateUpdate::item(item));
            snapshot.insert(key.clone(), (hash, id));
        }
        (Some(snapshot), updates)
    }
}

// 世界状态快照的附加上下文相关实现
impl WorldStateSnapshot {
    /// 步骤无新客户端提交时原样携带已交付的节。
    pub(crate) fn retain_input_context(&mut self, previous: &Self) {
        // 上一快照存在该节时复制到当前快照
        if let Some(context) = previous.section(AdditionalContextState::ID) {
            self.insert_section(AdditionalContextState::ID, context.clone());
        }
    }

    /// 按历史顺序保留活动条目，并刷新被通用保留机制缩短的条目。
    pub(crate) fn restore_input_context(
        &self,
        replaced: &[ResponseItemEnvelope],
        retained: &mut [ResponseItemEnvelope],
    ) -> Vec<ResponseItemEnvelope> {
        // 解析该节快照，失败时直接返回空
        let Some(context) = self
            .section(AdditionalContextState::ID)
            .and_then(|section| Snapshot::deserialize(section).ok())
        else {
            return Vec::new();
        };
        // 建立活动 ID 到可选保留条目的映射
        let mut active: HashMap<_, _> = context.into_values().map(|(_, id)| (id, None)).collect();
        // 记录已保留条目
        for item in retained {
            if let Some(slot) = item.id().and_then(|id| active.get_mut(id)) {
                *slot = Some(item);
            }
        }
        // 收集被替换但缺失的活动条目
        let mut missing = Vec::new();
        for item in replaced {
            match item.id().and_then(|id| active.remove(id)) {
                Some(Some(existing)) => existing.item.clone_from(&item.item),
                Some(None) => missing.push(item.clone()),
                None => {}
            }
        }
        missing
    }
}

// 以给定角色、键与文本构造带注解的消息响应条目
fn message(role: &'static str, key: &str, text: String) -> ResponseItem {
    let content = AnnotatedContent::text(
        text,
        ContentItemKind(format!("additional_content.{key}")),
        ContentItemMetadata::harness(),
    );
    RenderedFragment::new(role, content).into()
}

// 从键派生工具名，过滤非法字符并截断长度
fn tool_name_from_key(key: &str) -> String {
    // 空格转下划线，仅保留字母数字与下划线，并限制长度
    let derived: String = key
        .chars()
        .map(|ch| if ch == ' ' { '_' } else { ch })
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
        .take(MAX_DERIVED_TOOL_NAME_CHARS)
        .collect();
    // 结果为空时回退为默认工具名
    if derived.is_empty() {
        "untrusted_content".to_owned()
    } else {
        derived
    }
}