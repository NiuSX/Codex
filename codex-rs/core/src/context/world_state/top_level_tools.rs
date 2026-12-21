//! 对单层 Responses Lite 目录做差异比较：可调用工具与内建工具的命名空间。
//! 缺失状态时从头开始全新目录；本节不迁移旧版历史。
//! 增量更新在首次命名空间声明前发送一次已配置的提示。
//! 整个命名空间的移除会在移除通知中涵盖其成员。
//! 指标统计渲染的工具增量，并衡量替换描述的字节数。

// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态哈希类型
use super::WorldStateHash;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入世界状态更新内容类型
use super::WorldStateUpdateContent;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入开发者指令类型
use crate::context::DeveloperInstructions;
// 引入 exec 定义类型
use codex_code_mode::ExecDefinition;
// 引入 exec 定义集合类型
use codex_code_mode::ExecDefinitions;
// 引入公开工具名常量
use codex_code_mode::PUBLIC_TOOL_NAME;
// 引入扩展指标 trait
use codex_extension_api::ExtensionMetrics;
// 引入 exec 工具条目更新指标常量
use codex_otel::EXEC_TOOL_ENTRY_UPDATES_METRIC;
// 引入 exec 工具更新字节指标常量
use codex_otel::EXEC_TOOL_UPDATE_BYTES_METRIC;
// 引入工具增量更新指标常量
use codex_otel::TOOL_INCREMENTAL_UPDATES_METRIC;
// 引入工具规范描述字节指标常量
use codex_otel::TOOL_SPEC_DESCRIPTION_BYTES_METRIC;
// 引入工具规范描述字节分桶常量
use codex_otel::TOOL_SPEC_DESCRIPTION_BYTES_METRIC_BUCKETS;
// 引入已解析增量工具消息类型
use codex_prompts::ResolvedIncrementalToolMessages;
// 引入默认函数命名空间常量
use codex_protocol::DEFAULT_FUNCTION_NAMESPACE;
// 引入错误详情类型
use codex_protocol::error::CodexErrorDetails;
// 引入结果类型
use codex_protocol::error::Result;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入内容条目元数据类型
use codex_protocol::models::ContentItemMetadata;
// 引入响应条目类型
use codex_protocol::models::ResponseItem;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入缓存字符串类型
use codex_utils_cached_str::CodexCachedStr;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;
// 引入 JSON 值类型
use serde_json::Value;
// 引入写时复制类型
use std::borrow::Cow;
// 引入有序映射类型
use std::collections::BTreeMap;
// 引入有序集合类型
use std::collections::BTreeSet;
// 引入原子引用计数类型
use std::sync::Arc;

// 动作标签：新增
const ACTION_ADDED: &str = "added";
// 动作标签：移除
const ACTION_REMOVED: &str = "removed";
// 动作标签：模式变更
const ACTION_SCHEMA_CHANGED: &str = "schema_changed";

/// 一次捕获步骤中对模型可见的精确序列化 Responses Lite 声明。
pub(crate) struct TopLevelToolsState {
    // 已解析的增量工具消息
    messages: ResolvedIncrementalToolMessages,
    // 工具定义 JSON 列表
    definitions: Vec<Value>,
    // 名称到定义哈希的映射
    hashes: BTreeMap<String, WorldStateHash>,
    // 可选的扩展指标收集器
    metrics: Option<Arc<dyn ExtensionMetrics>>,
    /// 本次捕获步骤是否使用细粒度 exec 目录更新。
    incremental_exec_tools: bool,
    /// 当前 CodeModeOnly 目录的可差异条目；其他工具模式下为 None。
    exec_definitions: Option<Arc<ExecDefinitions>>,
}

/// 普通目录保持其既有的扁平格式；exec 模式额外增加自身的比较状态。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum TopLevelToolsSnapshot {
    // 带 exec 状态的快照
    WithExec {
        // 名称到哈希的映射
        tools: BTreeMap<String, WorldStateHash>,
        /// 稳定的条目键与定义哈希，exec 不可用期间仍保留。
        exec: BTreeMap<String, WorldStateHash>,
        /// 仅在公布 exec 时记录，即使其辅助列表为空。
        exec_helpers: Option<WorldStateHash>,
    },
    // 仅含工具的旧式快照
    ToolsOnly(BTreeMap<String, WorldStateHash>),
}

// 顶层工具状态实现块
impl TopLevelToolsState {
    // 从消息、定义列表与指标收集器构造状态并校验名称不冲突
    #[expect(
        clippy::expect_used,
        reason = "the Responses Lite serializer emits objects with array-valued namespace members"
    )]
    pub(crate) fn new(
        messages: ResolvedIncrementalToolMessages,
        definitions: Vec<Value>,
        metrics: Option<Arc<dyn ExtensionMetrics>>,
    ) -> Result<Self> {
        let mut hashes = BTreeMap::new();
        // 定义插入哈希的闭包，重复名称时返回冲突错误
        let mut insert_hash = |name: String, definition: &Value| -> Result<()> {
            let hash = WorldStateHash::from_json(definition);
            if hashes.insert(name.clone(), hash).is_some() {
                return Err(CodexErrorDetails::ToolCollision(name).into());
            }
            Ok(())
        };
        for definition in &definitions {
            let name = definition_name(definition);
            let mut header = definition.clone();
            // 命名空间条目先拆出成员逐个插入，再插入命名空间头本身
            if let Some(tools) = header
                .as_object_mut()
                .expect("serialized tool object")
                .remove("tools")
            {
                for tool in tools.as_array().expect("serialized namespace members") {
                    insert_hash(format!("{name}.{}", definition_name(tool)), tool)?;
                }
            }
            insert_hash(name.to_string(), &header)?;
        }
        Ok(Self {
            messages,
            definitions,
            hashes,
            metrics,
            incremental_exec_tools: false,
            exec_definitions: None,
        })
    }

    /// 将细粒度 exec 更新纳入此工具目录的跟踪。
    pub(crate) fn with_incremental_exec_tools(
        mut self,
        exec_definitions: Option<Arc<ExecDefinitions>>,
    ) -> Self {
        self.incremental_exec_tools = true;
        self.exec_definitions = exec_definitions;
        self
    }
}

// 输入来自 create_tools_json_for_responses_lite：命名空间及其成员均有名称，
// 内建工具通过 type 标识。命名空间成员不能嵌套命名空间。
#[expect(
    clippy::expect_used,
    reason = "the Responses Lite serializer gives every declaration a name or type"
)]
// 取声明的名称，无名称时回退为 type 字段
fn definition_name(definition: &Value) -> &str {
    definition["name"]
        .as_str()
        .unwrap_or_else(|| definition["type"].as_str().expect("serialized tool type"))
}

// 记录已变更工具的新增或模式变更指标
fn record_changed_tool_metrics(
    name: &str,
    definition: &Value,
    previous: Option<&BTreeMap<String, WorldStateHash>>,
    metrics: Option<&dyn ExtensionMetrics>,
) {
    // 指标标签键名常量
    const ACTION_TAG: &str = "action";
    const TOOL_TAG: &str = "tool";

    // 缺少上一状态或指标收集器时不记录
    let (Some(previous), Some(metrics)) = (previous, metrics) else {
        return;
    };
    // 上一状态已含该工具时为模式变更，否则为新增
    let action = if previous.contains_key(name) {
        ACTION_SCHEMA_CHANGED
    } else {
        ACTION_ADDED
    };
    metrics.counter(
        TOOL_INCREMENTAL_UPDATES_METRIC,
        /*inc*/ 1,
        &[(ACTION_TAG, action), (TOOL_TAG, name)],
    );
    // 模式变更时记录描述字节数
    if action == ACTION_SCHEMA_CHANGED
        && let Some(description) = definition["description"].as_str()
    {
        metrics.histogram_with_boundaries(
            TOOL_SPEC_DESCRIPTION_BYTES_METRIC,
            i64::try_from(description.len()).unwrap_or(i64::MAX),
            TOOL_SPEC_DESCRIPTION_BYTES_METRIC_BUCKETS.as_slice(),
            &[(TOOL_TAG, name)],
        );
    }
}

// 为顶层工具状态实现世界状态节 trait
impl WorldStateSection for TopLevelToolsState {
    // 节标识常量
    const ID: &'static str = "top_level_tools";
    // 快照类型
    type Snapshot = TopLevelToolsSnapshot;

    // 渲染与上一快照的差异，处理声明、移除与 exec 更新
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 从上一快照提取工具哈希、exec 哈希与辅助哈希
        let (previous, previous_exec, previous_exec_helpers) = match previous {
            PreviousSectionState::Known(TopLevelToolsSnapshot::WithExec {
                tools,
                exec,
                exec_helpers,
            }) => (Some(tools), Some(exec), exec_helpers.as_ref()),
            PreviousSectionState::Known(TopLevelToolsSnapshot::ToolsOnly(tools)) => {
                (Some(tools), None, None)
            }
            PreviousSectionState::Absent | PreviousSectionState::Unknown => (None, None, None),
        };
        // 仅在公布了 CodeModeOnly 的 exec 声明时才做细粒度更新
        let exec_catalog = self.exec_definitions.as_deref().and_then(|definitions| {
            self.definitions.iter().find_map(|namespace| {
                // 需匹配默认函数命名空间
                if namespace["type"] != "namespace"
                    || namespace["name"] != DEFAULT_FUNCTION_NAMESPACE
                {
                    return None;
                }
                // 在其中找到公开 exec 自定义工具
                let exec = namespace["tools"]
                    .as_array()?
                    .iter()
                    .find(|tool| tool["type"] == "custom" && tool["name"] == PUBLIC_TOOL_NAME)?;
                Some((namespace, exec, definitions))
            })
        });
        let manages_exec = exec_catalog.is_some();
        // 先处理新增或变更的声明
        let mut updates = self.render_declaration_updates(previous, manages_exec);
        // 再追加移除通知
        self.append_removed_tools(previous, &mut updates);
        // 依据是否跟踪 exec 构造新快照
        let snapshot = if self.incremental_exec_tools {
            let exec_helpers = exec_catalog.map(|(_, _, definitions)| {
                WorldStateHash::from_json(&Value::String(definitions.helper_signatures.clone()))
            });
            let exec = self.append_exec_updates(
                previous,
                previous_exec,
                previous_exec_helpers == exec_helpers.as_ref(),
                exec_catalog,
                &mut updates,
            );
            TopLevelToolsSnapshot::WithExec {
                tools: self.hashes.clone(),
                exec,
                exec_helpers,
            }
        } else {
            TopLevelToolsSnapshot::ToolsOnly(self.hashes.clone())
        };
        // exec 与其兄弟声明可能分批到达但共享同一提示，需在首个含命名空间的更新前插入提示
        if previous.is_some()
            && !self.messages.tool_update_hint.is_empty()
            && let Some(index) = updates.iter().position(|update| {
                let WorldStateUpdateContent::Item(item) = &update.content else {
                    return false;
                };
                matches!(item.as_ref(), ResponseItem::AdditionalTools { tools, .. }
                    if tools.iter().any(|tool| tool["type"] == "namespace"))
            })
        {
            updates.insert(
                index,
                WorldStateUpdate::prefix_item(ContextualUserFragment::into(
                    IncrementalToolsUpdate(self.messages.tool_update_hint.as_cow()),
                )),
            );
        }
        // 空目录也作为已知比较基线持久化
        (Some(snapshot), updates)
    }
}

// 顶层工具状态的渲染辅助实现
impl TopLevelToolsState {
    /// 渲染新增或变更的声明以及命名空间指令更新。
    fn render_declaration_updates(
        &self,
        previous: Option<&BTreeMap<String, WorldStateHash>>,
        manages_exec: bool,
    ) -> Vec<WorldStateUpdate> {
        // 判断指定名称的哈希是否发生变化
        let changed =
            |name: &str| previous.and_then(|previous| previous.get(name)) != self.hashes.get(name);
        let mut namespace_updates = Vec::new();
        let mut tools = Vec::new();
        // 逐条处理工具定义：收集变更的独立工具与命名空间成员
        for definition in &self.definitions {
            let name = definition_name(definition);
            // 无 tools 数组时为独立工具，变更则直接加入
            let Some(members) = definition["tools"].as_array() else {
                if changed(name) {
                    record_changed_tool_metrics(
                        name,
                        definition,
                        previous,
                        self.metrics.as_deref(),
                    );
                    tools.push(definition.clone());
                }
                continue;
            };
            let mut changed_members = Vec::new();
            for tool in members {
                let tool_name = format!("{name}.{}", definition_name(tool));
                // exec 由 exec 更新逻辑单独管理，此处跳过
                if manages_exec && previous.is_some() && tool_name == "functions.exec" {
                    continue;
                }
                if changed(&tool_name) {
                    record_changed_tool_metrics(
                        &tool_name,
                        tool,
                        previous,
                        self.metrics.as_deref(),
                    );
                    changed_members.push(tool.clone());
                }
            }
            // 有变更成员时构造仅含变更成员的命名空间声明
            if !changed_members.is_empty() {
                let mut namespace = definition.clone();
                namespace["tools"] = Value::Array(changed_members);
                tools.push(namespace);
            } else if changed(name) && (previous.is_some() || !manages_exec) {
                // 命名空间指令更新以文本形式发送，因为声明需要至少一个成员
                let instructions = definition["description"].as_str().unwrap_or_default();
                let text = if instructions.is_empty() {
                    self.messages
                        .namespace_instructions_cleared
                        .replace("{name}", name)
                } else {
                    let mut text = self
                        .messages
                        .namespace_instructions_prefix
                        .replace("{name}", name);
                    text.push_str(instructions);
                    text
                };
                // 文本非空时生成带命名空间元数据的开发者指令更新
                if !text.is_empty() {
                    namespace_updates.push(WorldStateUpdate::fragment(
                        DeveloperInstructions::new(text).with_metadata(ContentItemMetadata::tool(
                            Some(name.to_string().into()),
                        )),
                    ));
                }
            }
        }
        let mut updates = Vec::new();
        // 有变更工具时生成 AdditionalTools 响应条目
        if !tools.is_empty() {
            updates.push(WorldStateUpdate::prefix_item(
                ResponseItem::AdditionalTools {
                    id: None,
                    role: "developer".to_string(),
                    tools: Arc::from(tools),
                },
            ));
        }
        updates.extend(namespace_updates);
        updates
    }

    /// 追加移除通知，列出被移除的命名空间而非其各成员。
    fn append_removed_tools(
        &self,
        previous: Option<&BTreeMap<String, WorldStateHash>>,
        updates: &mut Vec<WorldStateUpdate>,
    ) {
        if let Some(previous) = previous {
            // 移除通知：撤回当前目录中缺失的命名空间与工具
            // 命名空间与成员名不含点号；带限定前缀的键可在不改持久化哈希格式的前提下标识其旧命名空间
            let namespaces = previous
                .keys()
                .filter_map(|key| key.split_once('.').map(|(namespace, _)| namespace))
                .filter(|namespace| {
                    previous.contains_key(*namespace) && !self.hashes.contains_key(*namespace)
                })
                .collect::<BTreeSet<_>>();
            // 找出被移除的工具，排除已包含在被移除命名空间中的成员
            let tools = previous
                .keys()
                .filter(|key| !self.hashes.contains_key(*key))
                .filter(|key| !namespaces.contains(key.as_str()))
                .inspect(|name| {
                    // 即使命名空间被合并撤回，也逐个统计成员移除指标
                    if let Some(metrics) = self.metrics.as_deref() {
                        metrics.counter(
                            TOOL_INCREMENTAL_UPDATES_METRIC,
                            /*inc*/ 1,
                            &[("action", ACTION_REMOVED), ("tool", name.as_str())],
                        );
                    }
                })
                .filter(|key| {
                    !key.split_once('.')
                        .is_some_and(|(namespace, _)| namespaces.contains(namespace))
                })
                .cloned()
                .collect::<Vec<_>>();
            // 存在被移除项时追加独立移除通知片段
            if !namespaces.is_empty() || !tools.is_empty() {
                updates.push(
                    WorldStateUpdate::fragment(RemovedTools {
                        messages: self.messages.clone(),
                        namespaces: namespaces.into_iter().map(str::to_string).collect(),
                        tools,
                    })
                    .standalone(),
                );
            }
        }
    }

    /// 追加 exec 目录更新并返回对应的比较快照。
    fn append_exec_updates(
        &self,
        previous: Option<&BTreeMap<String, WorldStateHash>>,
        previous_exec: Option<&BTreeMap<String, WorldStateHash>>,
        helper_signatures_unchanged: bool,
        exec_catalog: Option<(&Value, &Value, &ExecDefinitions)>,
        updates: &mut Vec<WorldStateUpdate>,
    ) -> BTreeMap<String, WorldStateHash> {
        // 当 functions.exec 未公布时保留条目哈希；
        // 其恢复时发送完整当前目录并撤回已移除条目
        let mut exec = BTreeMap::new();
        if let Some((namespace, declaration, definitions)) = exec_catalog {
            let entries = &definitions.entries;
            // 由各条目描述构造当前 exec 哈希映射
            exec = entries
                .iter()
                .map(|entry| {
                    (
                        entry.key.clone(),
                        WorldStateHash::from_json(&Value::String(entry.description.clone())),
                    )
                })
                .collect();
            if let Some(previous_exec) = previous_exec
                && helper_signatures_unchanged
            {
                // 增量工具更新：追加条目，exec 声明保持不变
                let changed = entries
                    .iter()
                    .filter(|entry| previous_exec.get(&entry.key) != exec.get(&entry.key))
                    .collect::<Vec<_>>();
                if !changed.is_empty() {
                    let update =
                        render_exec_update(&changed, &self.messages.exec_tools_update_hint);
                    // 记录新增与变更条目数及更新字节数
                    if let Some(metrics) = self.metrics.as_deref() {
                        let added = changed
                            .iter()
                            .filter(|entry| !previous_exec.contains_key(&entry.key))
                            .count();
                        for (action, count) in [
                            (ACTION_ADDED, added),
                            (ACTION_SCHEMA_CHANGED, changed.len() - added),
                        ] {
                            if count > 0 {
                                metrics.counter(
                                    EXEC_TOOL_ENTRY_UPDATES_METRIC,
                                    i64::try_from(count).unwrap_or(i64::MAX),
                                    &[("action", action)],
                                );
                            }
                        }
                        metrics.histogram_with_boundaries(
                            EXEC_TOOL_UPDATE_BYTES_METRIC,
                            i64::try_from(update.0.len()).unwrap_or(i64::MAX),
                            TOOL_SPEC_DESCRIPTION_BYTES_METRIC_BUCKETS.as_slice(),
                            &[],
                        );
                    }
                    updates.push(WorldStateUpdate::fragment(update).standalone());
                }
            } else if previous.is_some() {
                // 在启用细粒度更新、恢复 exec 或辅助签名变化时刷新 exec
                if previous_exec.is_some() {
                    record_changed_tool_metrics(
                        "functions.exec",
                        declaration,
                        previous,
                        self.metrics.as_deref(),
                    );
                }
                let mut namespace = namespace.clone();
                namespace["tools"] = Value::Array(vec![declaration.clone()]);
                updates.push(WorldStateUpdate::prefix_item(
                    ResponseItem::AdditionalTools {
                        id: None,
                        role: "developer".to_string(),
                        tools: Arc::from(vec![namespace]),
                    },
                ));
            }
            // 移除通知：包含 exec 不可用期间被移除的条目
            if let Some(previous) = previous_exec {
                let removed = previous
                    .keys()
                    .filter(|key| !exec.contains_key(*key))
                    .cloned()
                    .collect::<Vec<_>>();
                if !removed.is_empty() {
                    if let Some(metrics) = self.metrics.as_deref() {
                        metrics.counter(
                            EXEC_TOOL_ENTRY_UPDATES_METRIC,
                            i64::try_from(removed.len()).unwrap_or(i64::MAX),
                            &[("action", ACTION_REMOVED)],
                        );
                    }
                    updates.push(
                        WorldStateUpdate::fragment(RemovedExecDefinitions {
                            header: self.messages.exec_tools_removed_definitions_header.clone(),
                            names: removed,
                        })
                        .standalone(),
                    );
                }
            }
        } else if let Some(previous) = previous_exec {
            // exec 未公布时沿用上一哈希
            exec = previous.clone();
        }
        exec
    }
}

/// 追加的目录提示或 exec 定义更新，随其基线一并保留或丢弃。
pub(crate) struct IncrementalToolsUpdate<'a>(pub(crate) Cow<'a, str>);

// 增量工具更新实现块
impl IncrementalToolsUpdate<'_> {
    // 内容条目种类常量
    pub(crate) const KIND: &str = "tools.incremental_update";
}

// 为增量工具更新实现带上下文用户片段 trait
impl ContextualUserFragment for IncrementalToolsUpdate<'_> {
    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind(Self::KIND.to_string())
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 类型标记为空
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 返回正文为提示文本
    fn body(&self) -> ContentItem {
        input_text(self.0.as_ref())
    }
}

// 被移除工具的通知结构
#[derive(Default)]
struct RemovedTools {
    // 已解析的增量工具消息
    messages: ResolvedIncrementalToolMessages,
    // 被移除的命名空间列表
    namespaces: Vec<String>,
    // 被移除的独立工具列表
    tools: Vec<String>,
}

// 为移除工具通知实现带上下文用户片段 trait
impl ContextualUserFragment for RemovedTools {
    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("tools.removed_definition".to_string())
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 类型标记为空
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    /// 在一个通知中分两节列出被移除的命名空间与独立工具。
    fn body(&self) -> ContentItem {
        // 构造命名空间与工具两节的标题及名称列表
        let sections = [
            (
                self.messages.removed_namespaces_header.as_str(),
                &self.namespaces,
            ),
            (self.messages.removed_tools_header.as_str(), &self.tools),
        ];
        let mut body = String::new();
        for (header, names) in sections {
            // 跳过空节
            if names.is_empty() {
                continue;
            }
            // 节之间以空行分隔
            if !body.is_empty() {
                body.push_str("\n\n");
            }
            body.push_str(header);
            // 逐条以列表项形式输出名称
            for name in names {
                body.push_str("\n- ");
                body.push_str(name);
            }
        }
        input_text(body)
    }
}

/// 用 exec 更新提示渲染一批非空的完整替换定义。
fn render_exec_update(
    definitions: &[&ExecDefinition],
    hint: &str,
) -> IncrementalToolsUpdate<'static> {
    // 将各条目描述以空行连接
    let description = definitions
        .iter()
        .map(|entry| entry.description.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut text = hint.to_owned();
    // 有提示时在正文前空一行
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str("## Namespace: functions\n");
    text.push_str(&description);
    IncrementalToolsUpdate(Cow::Owned(text))
}

/// 包含被撤回工具或命名空间指令稳定键的移除通知。
struct RemovedExecDefinitions {
    /// 移除键之前的引导文本；为空时仅输出键。
    header: CodexCachedStr,
    /// 当前目录中已不存在的稳定条目键。
    names: Vec<String>,
}

// 为移除 exec 定义通知实现带上下文用户片段 trait
impl ContextualUserFragment for RemovedExecDefinitions {
    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("tools.removed_definition".to_string())
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 类型标记为空
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 返回由标题与键列表组成的正文
    fn body(&self) -> ContentItem {
        let mut text = self.header.to_string();
        // 有标题时先输出标题与换行
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str("- ");
        text.push_str(&self.names.join("\n- "));
        input_text(text)
    }
}

// 测试模块：顶层工具测试
#[cfg(test)]
#[path = "top_level_tools_tests.rs"]
mod tests;