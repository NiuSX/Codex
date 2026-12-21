//! 有界的延迟命名空间摘要，在描述之前优先保留命名空间。
//! 渲染分配不会改变持久化的命名空间快照。

// 引入描述截断后缀常量
use self::budget::DESCRIPTION_TRUNCATION_SUFFIX;
// 引入截断命名空间行的函数
use self::budget::truncate_namespace_rows;
// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态上下文片段类型
use super::WorldStateContextFragment;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入扩展指标 trait
use codex_extension_api::ExtensionMetrics;
// 引入渲染后的世界状态片段类型
use codex_extension_api::RenderedWorldStateFragment;
// 引入线程工具片段字节指标常量
use codex_otel::THREAD_TOOLS_FRAGMENT_BYTES_METRIC;
// 引入线程工具指标分桶常量
use codex_otel::THREAD_TOOLS_METRIC_BUCKETS;
// 引入线程工具命名空间总数指标常量
use codex_otel::THREAD_TOOLS_NAMESPACES_TOTAL_METRIC;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入内容条目元数据类型
use codex_protocol::models::ContentItemMetadata;
// 引入内容条目命名空间类型
use codex_protocol::models::ContentItemNamespace;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入工具关闭标签常量
use codex_protocol::protocol::TOOLS_CLOSE_TAG;
// 引入工具开启标签常量
use codex_protocol::protocol::TOOLS_OPEN_TAG;
// 引入有序映射类型
use std::collections::BTreeMap;
// 引入原子引用计数类型
use std::sync::Arc;

// 引入预算子模块
#[path = "tools_budget.rs"]
mod budget;

// 渲染片段的最大字节数
const MAX_RENDERED_FRAGMENT_BYTES: usize = 4 * 1024;
// 命名空间描述的最大字符数
const MAX_NAMESPACE_DESCRIPTION_CHARS: usize = 250;
// 省略行的预留字节数
const OMITTED_LINE_RESERVE_BYTES: usize = 64;

/// 对模型可见的、用于单个采样步骤的延迟工具命名空间。
pub(crate) struct ToolsState {
    // 命名空间到描述的映射
    deferred_namespaces: BTreeMap<String, String>,
    // 扩展指标收集器
    metrics: Arc<dyn ExtensionMetrics>,
}

// 片段大小统计
struct FragmentSize {
    // 命名空间数量
    namespaces: usize,
    // 字节数
    bytes: usize,
}

// 渲染后的命名空间结果
struct RenderedNamespaces {
    // 渲染正文
    body: String,
    // 截断前的片段大小
    before: FragmentSize,
    // 截断后的片段大小
    after: FragmentSize,
}

// 工具状态实现块
impl ToolsState {
    // 从延迟命名空间迭代器与指标收集器构造状态
    pub(crate) fn new(
        deferred_namespaces: impl IntoIterator<Item = (String, String)>,
        metrics: Arc<dyn ExtensionMetrics>,
    ) -> Self {
        Self {
            deferred_namespaces: deferred_namespaces
                .into_iter()
                // 规范化每个描述：取首行、去空白、按字符上限截断
                .map(|(namespace, description)| {
                    let mut characters = description
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .chars();
                    // 取最多上限个字符
                    let mut description = characters
                        .by_ref()
                        .take(MAX_NAMESPACE_DESCRIPTION_CHARS)
                        .collect::<String>();
                    // 仍有剩余字符时按字节截断并追加省略后缀
                    if characters.next().is_some() {
                        let prefix_bytes = description
                            .char_indices()
                            .nth(
                                MAX_NAMESPACE_DESCRIPTION_CHARS
                                    - DESCRIPTION_TRUNCATION_SUFFIX.len(),
                            )
                            .map_or(description.len(), |(index, _)| index);
                        description.truncate(prefix_bytes);
                        description.push_str(DESCRIPTION_TRUNCATION_SUFFIX);
                    }
                    (namespace, description)
                })
                .collect(),
            metrics,
        }
    }
}

// 为工具状态实现世界状态节 trait
impl WorldStateSection for ToolsState {
    // 节标识常量
    const ID: &'static str = "tools";
    // 对象形式的条目使 RFC 7386 补丁可逐个增删命名空间
    type Snapshot = BTreeMap<String, String>;

    // 仅在存在延迟命名空间时持久化
    fn should_persist(&self) -> bool {
        !self.deferred_namespaces.is_empty()
    }

    // 渲染与上一快照的差异，按新增与移除分组输出
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 克隆当前命名空间映射作为快照
        let current = self.deferred_namespaces.clone();
        // 快照未变，或空映射且上一状态未知/缺失时无需更新
        if matches!(previous, PreviousSectionState::Known(previous) if previous == &current)
            || self.deferred_namespaces.is_empty()
                && matches!(
                    previous,
                    PreviousSectionState::Absent | PreviousSectionState::Unknown
                )
        {
            return (Some(current), Vec::new());
        }

        // 按上一状态决定渲染完整快照或增量分组
        let rendered = match previous {
            // 上一状态缺失或未知时渲染完整命名空间组
            PreviousSectionState::Absent | PreviousSectionState::Unknown => {
                render_namespace_groups(
                    &[("Deferred tool namespaces", &self.deferred_namespaces)],
                    self.deferred_namespaces.is_empty(),
                )
            }
            // 已知上一状态时计算新增与移除的命名空间
            PreviousSectionState::Known(previous) => {
                // 新增或描述变化的命名空间
                let added = self
                    .deferred_namespaces
                    .iter()
                    .filter(|(namespace, description)| {
                        previous.get(*namespace) != Some(*description)
                    })
                    .map(|(namespace, description)| (namespace.clone(), description.clone()))
                    .collect();
                // 已被移除的命名空间
                let removed = previous
                    .iter()
                    .filter(|(namespace, _)| !self.deferred_namespaces.contains_key(*namespace))
                    .map(|(namespace, description)| (namespace.clone(), description.clone()))
                    .collect();
                render_namespace_groups(
                    &[
                        ("Added deferred tool namespaces", &added),
                        ("Removed deferred tool namespaces", &removed),
                    ],
                    self.deferred_namespaces.is_empty(),
                )
            }
        };
        // 记录渲染前后的大小指标
        record_fragment_metrics(self.metrics.as_ref(), previous, &rendered);
        (
            Some(current),
            vec![WorldStateUpdate::fragment(
                WorldStateContextFragment {
                    fragment: RenderedWorldStateFragment::new(
                        "developer",
                        (TOOLS_OPEN_TAG, TOOLS_CLOSE_TAG),
                        input_text(rendered.body),
                    ),
                    content_kind: ContentItemKind("tools.deferred_namespaces".to_string()),
                }
                // 附加工具搜索命名空间元数据
                .with_metadata(ContentItemMetadata::tool(Some(
                    ContentItemNamespace::ToolSearch,
                ))),
            )],
        )
    }
}

// 渲染分组命名空间文本并按字节预算截断
fn render_namespace_groups(
    groups: &[(&'static str, &BTreeMap<String, String>)],
    current_is_empty: bool,
) -> RenderedNamespaces {
    // 正文预算为总上限减去工具起止标签长度
    let body_budget =
        MAX_RENDERED_FRAGMENT_BYTES.saturating_sub(TOOLS_OPEN_TAG.len() + TOOLS_CLOSE_TAG.len());
    // 当前为空时的提示文本
    let empty_state = current_is_empty.then_some("No deferred tool namespaces remain.\n");
    // 计算固定开销：换行、非空分组标题与空状态提示
    let fixed_bytes = 1
        + groups
            .iter()
            .filter(|(_, namespaces)| !namespaces.is_empty())
            .map(|(label, _)| label.len() + ":\n".len())
            .sum::<usize>()
        + empty_state.map_or(0, str::len);
    // 条目可用预算
    let entry_budget = body_budget.saturating_sub(fixed_bytes);
    // 为每个非空分组预留省略行字节
    let omission_reserve_bytes = groups
        .iter()
        .filter(|(_, namespaces)| !namespaces.is_empty())
        .count()
        * OMITTED_LINE_RESERVE_BYTES;
    // 按预算截断得到保留的条目迭代器
    let mut entries =
        truncate_namespace_rows(groups, entry_budget, omission_reserve_bytes).into_iter();
    let mut rendered = "\n".to_string();
    // 记录截断前的大小统计
    let mut before = FragmentSize {
        namespaces: 0,
        bytes: TOOLS_OPEN_TAG.len() + TOOLS_CLOSE_TAG.len() + 1 + empty_state.map_or(0, str::len),
    };
    let mut kept = 0;

    for (label, namespaces) in groups {
        // 跳过空分组
        if namespaces.is_empty() {
            continue;
        }
        // 输出分组标题
        rendered.push_str(label);
        rendered.push_str(":\n");
        before.namespaces += namespaces.len();
        before.bytes += label.len() + ":\n".len();
        let mut omitted = 0usize;
        // 逐条输出保留的条目，超出预算的计入省略
        for ((namespace, description), entry) in namespaces.iter().zip(entries.by_ref()) {
            before.bytes += "- ".len() + namespace.len() + "\n".len();
            if !description.is_empty() {
                before.bytes += ": ".len() + description.len();
            }
            if let Some(entry) = entry {
                rendered.push_str(&entry);
            } else {
                omitted += 1;
            }
        }
        kept += namespaces.len() - omitted;
        // 有省略条目时输出省略提示行
        if omitted > 0 {
            rendered.push_str("... ");
            rendered.push_str(&omitted.to_string());
            rendered.push_str(" additional namespaces omitted.\n");
        }
    }
    // 追加空状态提示
    if let Some(empty_state) = empty_state {
        rendered.push_str(empty_state);
    }
    RenderedNamespaces {
        before,
        after: FragmentSize {
            namespaces: kept,
            bytes: TOOLS_OPEN_TAG.len() + rendered.len() + TOOLS_CLOSE_TAG.len(),
        },
        body: rendered,
    }
}

// 记录字节上限前后（描述规范化之后）的渲染命名空间块指标
fn record_fragment_metrics(
    metrics: &dyn ExtensionMetrics,
    previous: PreviousSectionState<'_, BTreeMap<String, String>>,
    rendered: &RenderedNamespaces,
) {
    // 上一状态缺失/未知时为快照，已知时为增量
    let kind = match previous {
        PreviousSectionState::Absent | PreviousSectionState::Unknown => "snapshot",
        PreviousSectionState::Known(_) => "delta",
    };
    // 分别记录截断前后的命名空间数量与字节直方图
    for (stage, size) in [("before", &rendered.before), ("after", &rendered.after)] {
        let tags = [("stage", stage), ("kind", kind)];
        metrics.histogram_with_boundaries(
            THREAD_TOOLS_NAMESPACES_TOTAL_METRIC,
            i64::try_from(size.namespaces).unwrap_or(i64::MAX),
            THREAD_TOOLS_METRIC_BUCKETS.as_slice(),
            &tags,
        );
        metrics.histogram_with_boundaries(
            THREAD_TOOLS_FRAGMENT_BYTES_METRIC,
            i64::try_from(size.bytes).unwrap_or(i64::MAX),
            THREAD_TOOLS_METRIC_BUCKETS.as_slice(),
            &tags,
        );
    }
}

// 测试模块：工具测试
#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;