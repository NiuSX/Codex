// 附加上下文模块
mod additional_context;
// AGENTS.md 模块
mod agents_md;
// Apps 指令模块
mod apps_instructions;
// 协作模式模块
mod collaboration_mode;
// 命令会话模块
mod command_sessions;
// 紧凑权限模块
mod compact_permissions;
// 上下文窗口指引模块
mod context_window_guidance;
// 环境模块
mod environment;
// 环境指引模块
mod environments_instructions;
// 托管开发者指令模块
mod managed_developer_instructions;
// 模型模块
mod model;
// 模型目录模块
mod model_catalog;
// 多代理模式模块
mod multi_agent_mode;
// 多代理使用提示模块
mod multi_agent_usage_hint;
// 权限模块
mod permissions;
// 持久模式模块
mod persistent_mode;
// 插件指引模块
mod plugins_instructions;
// 实时模块
mod realtime;
// 测试支持模块（仅测试下）
#[cfg(test)]
pub(crate) mod test_support;
// 工具模块
mod tools;
// 顶层工具模块
mod top_level_tools;

// 引入代理会话读取器 trait
use crate::AgentSessionReader;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入上一世界状态节类型
use codex_extension_api::PreviousWorldStateSection;
// 引入渲染后的世界状态片段类型
use codex_extension_api::RenderedWorldStateFragment;
// 引入世界状态节贡献类型
use codex_extension_api::WorldStateSectionContribution;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入响应条目类型
use codex_protocol::models::ResponseItem;
// 引入有序索引映射类型
use indexmap::IndexMap;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;
// 引入可拥有反序列化 trait
use serde::de::DeserializeOwned;
// 引入 JSON 映射类型
use serde_json::Map;
// 引入 JSON 值类型
use serde_json::Value;
// 引入 SHA1 摘要 trait
use sha1::Digest;
// 引入 SHA1 哈希器
use sha1::Sha1;
// 引入有序映射类型
use std::collections::BTreeMap;
// 引入有序集合类型
use std::collections::BTreeSet;
// 引入格式化 trait
use std::fmt;
// 引入原子引用计数类型
use std::sync::Arc;

// 重导出附加上下文状态
pub(crate) use additional_context::AdditionalContextState;
// 重导出 AGENTS.md 状态
pub(crate) use agents_md::AgentsMdState;
// 重导出 Apps 指令状态
pub(crate) use apps_instructions::AppsInstructionsState;
// 重导出协作模式状态
pub(crate) use collaboration_mode::CollaborationModeState;
// 重导出命令会话类型
pub(crate) use command_sessions::CommandSession;
// 重导出命令会话状态枚举
pub(crate) use command_sessions::CommandSessionStatus;
// 重导出命令会话集合状态
pub(crate) use command_sessions::CommandSessionsState;
// 重导出禁用态命令会话状态
pub(crate) use command_sessions::DisabledCommandSessionsState;
// 重导出紧凑权限状态
pub(crate) use compact_permissions::CompactPermissionsState;
// 重导出上下文窗口指引状态
pub(crate) use context_window_guidance::ContextWindowGuidanceState;
// 重导出环境状态
pub(crate) use environment::EnvironmentsState;
// 引入渲染后的环境信息类型
use environment::RenderedEnvironments;
// 重导出代理路径格式化函数
pub(crate) use environment::format_agent_paths;
// 重导出环境指引状态
pub(crate) use environments_instructions::EnvironmentsInstructionsState;
// 重导出托管开发者指令类型
pub(crate) use managed_developer_instructions::ManagedDeveloperInstructions;
// 重导出托管开发者指令状态
pub(crate) use managed_developer_instructions::ManagedDeveloperInstructionsState;
// 重导出托管开发者指令校验函数
pub(crate) use managed_developer_instructions::validate_managed_developer_instructions;
// 重导出模型指令状态
pub(crate) use model::ModelInstructionsState;
// 重导出模型目录状态
pub(crate) use model_catalog::ModelCatalogState;
// 重导出多代理模式状态
pub(crate) use multi_agent_mode::MultiAgentModeState;
// 重导出多代理使用提示状态
pub(crate) use multi_agent_usage_hint::MultiAgentUsageHintState;
// 重导出权限描述类型
pub(crate) use permissions::PermissionDescription;
// 重导出权限状态
pub(crate) use permissions::PermissionsState;
// 重导出持久模式状态
pub(crate) use persistent_mode::PersistentModeState;
// 重导出插件指引状态
pub(crate) use plugins_instructions::PluginsInstructionsState;
// 重导出实时状态
pub(crate) use realtime::RealtimeState;
// 重导出工具状态
pub(crate) use tools::ToolsState;
// 重导出增量工具更新类型
pub(crate) use top_level_tools::IncrementalToolsUpdate;
// 重导出顶层工具状态
pub(crate) use top_level_tools::TopLevelToolsState;

/// 对模型上下文的一次贡献及其放置策略。
pub(crate) struct WorldStateUpdate {
    // 放置策略
    pub(crate) placement: Placement,
    // 更新内容
    pub(crate) content: WorldStateUpdateContent,
}

// 更新放置策略枚举
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Placement {
    /// 在组装初始上下文时置于前部的独立条目。
    Prefix,
    // 独立条目
    Standalone,
    // 可合并条目
    Mergeable,
}

// 世界状态片段类型别名：可发送的带上下文用户片段
pub(crate) type WorldStateFragment = Box<dyn ContextualUserFragment + Send>;

// 世界状态更新内容枚举
pub(crate) enum WorldStateUpdateContent {
    // 片段
    Fragment(WorldStateFragment),
    // 环境信息
    Environment(Box<RenderedEnvironments>),
    // 响应条目
    Item(Box<ResponseItem>),
}

// 世界状态更新内容实现块
impl WorldStateUpdateContent {
    // 尝试转为片段，条目类型返回错误
    pub(crate) fn into_fragment(self) -> Result<WorldStateFragment, Box<ResponseItem>> {
        match self {
            Self::Fragment(fragment) => Ok(fragment),
            Self::Environment(environment) => Ok(environment),
            Self::Item(item) => Err(item),
        }
    }
}

// 世界状态更新实现块
impl WorldStateUpdate {
    // 从片段构造可合并更新
    pub(crate) fn fragment(fragment: impl ContextualUserFragment + Send + 'static) -> Self {
        Self::boxed_fragment(Box::new(fragment))
    }

    // 从装箱片段构造可合并更新
    fn boxed_fragment(fragment: WorldStateFragment) -> Self {
        Self {
            placement: Placement::Mergeable,
            content: WorldStateUpdateContent::Fragment(fragment),
        }
    }

    // 将可选片段转为更新列表
    pub(crate) fn optional_boxed_fragment(fragment: Option<WorldStateFragment>) -> Vec<Self> {
        fragment.into_iter().map(Self::boxed_fragment).collect()
    }

    // 将可选片段转为独立更新列表
    pub(crate) fn optional_standalone_boxed_fragment(
        fragment: Option<WorldStateFragment>,
    ) -> Vec<Self> {
        fragment
            .into_iter()
            .map(Self::boxed_fragment)
            .map(Self::standalone)
            .collect()
    }

    // 将放置策略改为独立
    pub(crate) fn standalone(mut self) -> Self {
        self.placement = Placement::Standalone;
        self
    }

    // 从响应条目构造独立更新
    pub(crate) fn item(item: ResponseItem) -> Self {
        Self {
            placement: Placement::Standalone,
            content: WorldStateUpdateContent::Item(Box::new(item)),
        }
    }

    // 从响应条目构造前缀更新
    pub(crate) fn prefix_item(item: ResponseItem) -> Self {
        Self {
            placement: Placement::Prefix,
            content: WorldStateUpdateContent::Item(Box::new(item)),
        }
    }
}

// 节转换类型别名：新快照与更新列表
pub(crate) type SectionTransition<S = Value> = (Option<S>, Vec<WorldStateUpdate>);

/// 将渲染的窗口前缀与其余初始上下文更新分离。
pub(crate) fn split_prefix_updates(
    updates: Vec<WorldStateUpdate>,
) -> (Vec<ResponseItem>, Vec<WorldStateUpdate>) {
    let mut prefix = Vec::new();
    let mut context = Vec::new();
    for update in updates {
        match update.placement {
            // 前缀更新转为响应条目放入前缀列表
            Placement::Prefix => prefix.push(match update.content.into_fragment() {
                Ok(fragment) => fragment.into_boxed_response_item(),
                Err(item) => *item,
            }),
            // 其余更新放入上下文列表
            Placement::Standalone | Placement::Mergeable => context.push(update),
        }
    }
    (prefix, context)
}

// 类型擦除的世界状态节 trait
trait ErasedWorldStateSection: Send + Sync {
    // 是否纳入完整上下文，默认纳入
    fn include_in_full_context(&self) -> bool {
        true
    }

    // 判断片段是否为旧版格式
    fn matches_legacy_fragment(&self, role: &str, text: &str) -> bool;

    // 是否支持保留片段匹配器
    fn has_retained_fragment_matcher(&self) -> bool;

    // 判断保留片段是否匹配
    fn matches_retained_fragment(&self, role: &str, text: &str) -> bool;

    // 是否需要最新片段，默认否
    fn needs_latest_fragment(&self) -> bool {
        false
    }

    // 渲染差异
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Value>,
        retained: Option<&str>,
    ) -> SectionTransition;
}

// 将节快照序列化为非空 JSON 值
fn section_snapshot<S: WorldStateSection>(section: &S, snapshot: S::Snapshot) -> Option<Value> {
    // 不持久化时返回 None
    if !WorldStateSection::should_persist(section) {
        return None;
    }
    // 序列化失败时记录错误并返回 None
    let mut snapshot = match serde_json::to_value(snapshot) {
        Ok(snapshot) => snapshot,
        Err(err) => {
            tracing::error!(
                section_id = S::ID,
                %err,
                "failed to serialize world-state section snapshot"
            );
            return None;
        }
    };
    // 移除对象中的 null 字段
    remove_null_object_fields(&mut snapshot);
    // 快照为 null 时非法
    if snapshot.is_null() {
        tracing::error!(
            section_id = S::ID,
            "world-state section snapshot cannot be null"
        );
        return None;
    }
    Some(snapshot)
}

// 为所有世界状态节实现类型擦除 trait
impl<S: WorldStateSection> ErasedWorldStateSection for S {
    // 委托给节 trait 的旧版片段匹配
    fn matches_legacy_fragment(&self, role: &str, text: &str) -> bool {
        WorldStateSection::matches_current_legacy_fragment(self, role, text)
    }

    // 委托给节 trait 的保留匹配器判断
    fn has_retained_fragment_matcher(&self) -> bool {
        WorldStateSection::has_current_retained_fragment_matcher(self)
    }

    // 委托给节 trait 的保留片段匹配
    fn matches_retained_fragment(&self, role: &str, text: &str) -> bool {
        S::matches_retained_fragment(role, text)
    }

    // 返回节是否需最新片段
    fn needs_latest_fragment(&self) -> bool {
        S::NEEDS_LATEST_FRAGMENT
    }

    // 反序列化上一快照后渲染差异
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Value>,
        retained: Option<&str>,
    ) -> SectionTransition {
        let typed_snapshot;
        let previous = match previous {
            PreviousSectionState::Known(previous) => {
                // 借用快照反序列化，避免复制 JSON 树
                match S::Snapshot::deserialize(previous) {
                    Ok(previous) => {
                        typed_snapshot = previous;
                        PreviousSectionState::Known(&typed_snapshot)
                    }
                    Err(err) => {
                        tracing::warn!(
                            section_id = S::ID,
                            %err,
                            "failed to restore world-state section snapshot"
                        );
                        PreviousSectionState::Unknown
                    }
                }
            }
            PreviousSectionState::Absent => PreviousSectionState::Absent,
            PreviousSectionState::Unknown => PreviousSectionState::Unknown,
        };
        // 渲染并序列化新快照
        let (snapshot, updates) = self.render_retained_diff(previous, retained);
        (
            snapshot.map(|snapshot| section_snapshot(self, snapshot).unwrap_or(Value::Null)),
            updates,
        )
    }
}

// 扩展世界状态节包装器
struct ExtensionWorldStateSection(WorldStateSectionContribution);

// 为扩展世界状态节实现类型擦除 trait
impl ErasedWorldStateSection for ExtensionWorldStateSection {
    // 委托是否纳入完整上下文
    fn include_in_full_context(&self) -> bool {
        self.0.include_in_full_context()
    }

    // 委托旧版片段匹配
    fn matches_legacy_fragment(&self, role: &str, text: &str) -> bool {
        self.0.matches_legacy_fragment(role, text)
    }

    // 委托保留匹配器判断
    fn has_retained_fragment_matcher(&self) -> bool {
        self.0.has_retained_fragment_matcher()
    }

    // 委托保留片段匹配
    fn matches_retained_fragment(&self, role: &str, text: &str) -> bool {
        self.0.matches_retained_fragment(role, text)
    }

    // 渲染差异并转换扩展片段为世界状态更新
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Value>,
        _retained: Option<&str>,
    ) -> SectionTransition {
        // 将上一状态转换为扩展 API 的类型
        let previous = match previous {
            PreviousSectionState::Absent => PreviousWorldStateSection::Absent,
            PreviousSectionState::Unknown => PreviousWorldStateSection::Unknown,
            PreviousSectionState::Known(previous) => PreviousWorldStateSection::Known(previous),
        };
        let (snapshot, fragment) = self.0.render_diff(previous);
        // 清理快照中的 null 字段
        let snapshot = snapshot.map(|mut snapshot| {
            remove_null_object_fields(&mut snapshot);
            snapshot
        });
        // 将扩展片段转为更新，窗口前缀仅保留 developer 角色
        let updates = fragment
            .into_iter()
            .filter(|fragment| !self.0.is_window_prefix() || fragment.role() == "developer")
            .map(|fragment| {
                let update = WorldStateUpdate::fragment(WorldStateContextFragment {
                    fragment,
                    content_kind: ContentItemKind(format!("{}.instructions", self.0.id())),
                });
                if self.0.is_window_prefix() {
                    WorldStateUpdate {
                        placement: Placement::Prefix,
                        ..update
                    }
                } else {
                    update
                }
            })
            .collect();
        (snapshot, updates)
    }
}

// 世界状态上下文片段包装器
struct WorldStateContextFragment {
    // 渲染后的世界状态片段
    fragment: RenderedWorldStateFragment,
    // 内容条目种类
    content_kind: ContentItemKind,
}

// 为世界状态上下文片段实现带上下文用户片段 trait
impl ContextualUserFragment for WorldStateContextFragment {
    // 返回片段元数据
    fn content_metadata(&self) -> codex_protocol::models::ContentItemMetadata {
        self.fragment.metadata().clone()
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        self.content_kind.clone()
    }

    // 返回片段角色
    fn role(&self) -> &'static str {
        self.fragment.role()
    }

    // 返回片段标记
    fn markers(&self) -> (&'static str, &'static str) {
        self.fragment.markers()
    }

    // 返回片段正文
    fn body(&self) -> ContentItem {
        self.fragment.body().clone()
    }

    // 类型标记为空
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }
}

/// 关于某节此前对模型可见状态所已知的信息。
pub(crate) enum PreviousSectionState<'a, T> {
    /// 保留历史中没有持久化快照或匹配片段。
    Absent,
    /// 保留历史含该节，但类型化快照不可用。
    Unknown,
    /// 精确的持久化快照可用。
    Known(&'a T),
}

/// 对模型可见状态的类型化部分。
///
/// 实现方负责相对同一节先前快照渲染当前状态。`ID` 持久化于 rollout 中
/// 且必须保持稳定。`Snapshot` 只应包含决定下一步需告知模型所需的比较数据，
/// 且不得序列化为 null，因为合并补丁中的 null 表示删除。从旧上下文迁移的节
/// 可通过 `matches_legacy_fragment` 识别其先前片段。
pub(crate) trait WorldStateSection: Send + Sync + 'static {
    // 节标识常量
    const ID: &'static str;
    // 快照类型
    type Snapshot: DeserializeOwned + Serialize;

    /// 历史恢复是否需要最近一次匹配而非任意匹配。
    const NEEDS_LATEST_FRAGMENT: bool = false;

    // 结合保留片段渲染差异，默认委托给 render_diff
    fn render_retained_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
        _retained: Option<&str>,
    ) -> SectionTransition<Self::Snapshot> {
        self.render_diff(previous)
    }

    /// 该节是否向持久化 rollout 贡献比较状态。
    fn should_persist(&self) -> bool {
        true
    }

    // 判断片段是否为旧版格式，默认否
    fn matches_legacy_fragment(_role: &str, _text: &str) -> bool {
        false
    }

    /// 识别身份依赖本节当前值的旧版片段。
    fn matches_current_legacy_fragment(&self, role: &str, text: &str) -> bool {
        Self::matches_legacy_fragment(role, text)
    }

    /// 保留历史是否必须仍含本节渲染的片段。
    fn has_retained_fragment_matcher() -> bool {
        false
    }

    /// 本实例是否要求其渲染片段保留在历史中。
    fn has_current_retained_fragment_matcher(&self) -> bool {
        Self::has_retained_fragment_matcher()
    }

    /// 在保留的模型历史中识别本节渲染的片段。
    fn matches_retained_fragment(_role: &str, _text: &str) -> bool {
        false
    }

    /// 返回可选快照更新与有序的模型上下文更新。
    /// 快照缺失时保持已存储的比较状态不变。
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot>;
}

/// 模型可见世界状态内容的稳定指纹。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct WorldStateHash(String);

// 世界状态哈希实现块
impl WorldStateHash {
    // 由 JSON 值计算稳定哈希
    pub(crate) fn from_json(value: &Value) -> Self {
        let mut value = value.clone();
        // 对对象键排序以保证稳定性
        value.sort_all_objects();
        Self(format!("{:x}", Sha1::digest(value.to_string().as_bytes())))
    }

    // 由上下文片段计算稳定哈希
    pub(crate) fn from_fragment(fragment: &(impl ContextualUserFragment + ?Sized)) -> Self {
        let mut hasher = Sha1::new();
        match fragment.render() {
            // 输入文本按 v1 格式哈希
            ContentItem::InputText { text } => {
                hasher.update(b"codex-world-state-fragment-v1\0");
                hash_component(&mut hasher, fragment.role());
                hash_component(&mut hasher, &text);
            }
            // 其他内容类型按 v2 格式哈希
            content => {
                let content = serde_json::to_vec(&content)
                    .unwrap_or_else(|_| unreachable!("ContentItem always serializes"));
                hasher.update(b"codex-world-state-fragment-v2\0");
                hash_component(&mut hasher, fragment.role());
                hasher.update((content.len() as u64).to_be_bytes());
                hasher.update(content);
            }
        }
        Self(format!("{:x}", hasher.finalize()))
    }
}

// 向哈希器写入带长度前缀的字符串组件
fn hash_component(hasher: &mut Sha1, value: &str) {
    // 统一换行符
    let value = value.replace("\r\n", "\n");
    hasher.update((value.len() as u64).to_be_bytes());
    hasher.update(value.as_bytes());
}

/// 实时模型可见状态，以与 rollout 相同的稳定节 ID 为键。
#[derive(Default)]
pub(crate) struct WorldState {
    // 可选的宿主代理花名册读取器
    pub(crate) host_roster_reader: Option<Arc<dyn AgentSessionReader>>,
    // 节 ID 到类型擦除节的索引映射
    sections: IndexMap<&'static str, Box<dyn ErasedWorldStateSection>>,
}

/// 每个模型可见世界状态节的紧凑比较状态。
#[derive(Clone, Debug, Default, PartialEq, Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct WorldStateSnapshot {
    // 节 ID 到快照值的映射
    sections: BTreeMap<String, Value>,
    // 渲染时可能需刷新，而持久化仍需精确的原状态
    #[serde(skip)]
    invalidated_sections: BTreeSet<String>,
}

// 从 JSON 映射转换为世界状态快照
impl From<&Map<String, Value>> for WorldStateSnapshot {
    fn from(state: &Map<String, Value>) -> Self {
        Self {
            sections: state
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
            invalidated_sections: BTreeSet::new(),
        }
    }
}

// 世界状态快照实现块
impl WorldStateSnapshot {
    // 移除指定节
    pub(crate) fn remove_section(&mut self, id: &str) {
        self.sections.remove(id);
        self.invalidated_sections.remove(id);
    }

    // 标记指定节为失效
    pub(crate) fn invalidate_section(&mut self, id: &str) {
        self.invalidated_sections.insert(id.to_string());
    }

    // 将快照转换为 JSON 对象
    pub(crate) fn into_object(self) -> Map<String, Value> {
        self.sections.into_iter().collect()
    }

    // 读取指定节的快照值（处理插件退役检查点兼容）
    fn section(&self, id: &str) -> Option<&Value> {
        // 已失效时视为不存在
        if self.invalidated_sections.contains(id) {
            return None;
        }
        let snapshot = self.sections.get(id)?;
        // 插件指引节为 false 且存在退役检查点时返回退役检查点
        if id == PluginsInstructionsState::ID
            && snapshot == &Value::Bool(false)
            && let Some(retired) = self
                .sections
                .get(plugins_instructions::RETIRED_CHECKPOINT_ID)
            && plugins_instructions::is_retired_checkpoint(retired)
        {
            return Some(retired);
        }
        Some(snapshot)
    }

    // 插入指定节的快照值（处理退役检查点兼容）
    fn insert_section(&mut self, id: &str, mut snapshot: Value) {
        if id == PluginsInstructionsState::ID
            && plugins_instructions::is_retired_checkpoint(&snapshot)
        {
            // 将退役检查点存入兼容键，原节保持 bool 类型可读
            self.sections.insert(
                plugins_instructions::RETIRED_CHECKPOINT_ID.to_string(),
                snapshot,
            );
            snapshot = Value::Bool(false);
        }
        self.sections.insert(id.to_string(), snapshot);
    }

    /// 返回将 `previous` 推进到 `self` 的 RFC 7386 合并补丁。
    pub(crate) fn merge_patch_from(&self, previous: &Self) -> Option<Map<String, Value>> {
        let mut patch = Map::new();
        // 先发出删除项以保持 JSON 补丁输出顺序
        for key in previous.sections.keys() {
            if !self.sections.contains_key(key) {
                patch.insert(key.clone(), Value::Null);
            }
        }
        // 再发出新增与修改项
        for (key, current) in &self.sections {
            if let Some(previous) = previous.sections.get(key) {
                if let Some(value) = create_merge_patch(previous, current) {
                    patch.insert(key.clone(), value);
                }
            } else {
                patch.insert(key.clone(), current.clone());
            }
        }
        (!patch.is_empty()).then_some(patch)
    }

    // 应用合并补丁到当前快照
    pub(crate) fn apply_merge_patch(&mut self, patch: &Map<String, Value>) {
        // 借用现有键，仅新插入的节需要拥有键
        for (key, value) in patch {
            self.invalidated_sections.remove(key);
            if value.is_null() {
                // null 表示删除该节
                self.sections.remove(key);
            } else if let Some(current) = self.sections.get_mut(key) {
                apply_merge_patch_value(current, value);
            } else {
                let mut current = Value::Null;
                apply_merge_patch_value(&mut current, value);
                self.sections.insert(key.clone(), current);
            }
        }
    }
}

// 为世界状态实现格式化 trait，仅输出节数量
impl fmt::Debug for WorldState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorldState")
            .field("section_count", &self.sections.len())
            .finish()
    }
}

// 渲染范围枚举
enum RenderScope {
    // 完整上下文
    FullContext,
    // 历史差异
    HistoryDiff,
}

// 世界状态实现块
impl WorldState {
    /// 仅在渲染环境片段时读取花名册；读取失败时继续渲染片段其余部分。
    pub(crate) async fn resolve_host_roster(&self, updates: &mut [WorldStateUpdate]) {
        if let Some(reader) = &self.host_roster_reader
            && let Some(environment) =
                updates
                    .iter_mut()
                    .find_map(|update| match &mut update.content {
                        WorldStateUpdateContent::Environment(environment) => Some(environment),
                        WorldStateUpdateContent::Fragment(_) | WorldStateUpdateContent::Item(_) => {
                            None
                        }
                    })
        {
            // 读取宿主代理花名册并格式化写入环境片段
            match reader.children().await {
                Ok(children) => {
                    let roster = format_agent_paths(children.into_iter().map(|agent| agent.path));
                    environment.subagents = (!roster.is_empty()).then_some(roster);
                }
                Err(_) => tracing::warn!("failed to read host agent roster for prompt context"),
            }
        }
    }

    // 返回不纳入完整上下文的节 ID 迭代器
    pub(crate) fn full_context_excluded_section_ids(
        &self,
    ) -> impl Iterator<Item = &'static str> + '_ {
        self.sections
            .iter()
            .filter_map(|(id, section)| (!section.include_in_full_context()).then_some(*id))
    }

    // 添加一个世界状态节，断言 ID 不重复
    pub(crate) fn add_section<S: WorldStateSection>(&mut self, section: S) {
        let id = S::ID;
        assert!(
            id != plugins_instructions::RETIRED_CHECKPOINT_ID && !self.sections.contains_key(id),
            "duplicate world-state section ID: {id}"
        );
        self.sections.insert(id, Box::new(section));
    }

    // 添加扩展世界状态节，host_skills 特定位插入权限节之前
    pub(crate) fn add_extension_section(&mut self, section: WorldStateSectionContribution) {
        let id = section.id();
        assert!(
            id != plugins_instructions::RETIRED_CHECKPOINT_ID && !self.sections.contains_key(id),
            "duplicate world-state section ID: {id}"
        );
        let section = Box::new(ExtensionWorldStateSection(section));
        if id == "host_skills"
            && let Some(index) = self.sections.get_index_of(PermissionsState::ID)
        {
            self.sections.shift_insert(index, id, section);
        } else {
            self.sections.insert(id, section);
        }
    }

    /// 将可恢复节渲染为新内容，保留更新顺序与放置策略。
    pub(crate) async fn render_full_with_host_roster(
        &self,
    ) -> (WorldStateSnapshot, Vec<WorldStateUpdate>) {
        let (snapshot, mut updates) = self.render_full();
        self.resolve_host_roster(&mut updates).await;
        (snapshot, updates)
    }

    /// 渲染单个输入驱动的节，不丢弃无关的步骤状态。
    pub(crate) fn render_section<'a, S: WorldStateSection>(
        section: S,
        previous: Option<&WorldStateSnapshot>,
        items: impl IntoIterator<Item = &'a ResponseItem, IntoIter: DoubleEndedIterator> + Clone,
    ) -> (WorldStateSnapshot, Vec<WorldStateUpdate>) {
        let mut state = Self::default();
        state.add_section(section);
        let (current, updates) = state.render_history_diff(previous, items);
        // 在上一快照基础上仅替换该节
        let mut snapshot = previous.cloned().unwrap_or_default();
        snapshot.remove_section(S::ID);
        snapshot.sections.extend(current.sections);
        (snapshot, updates)
    }

    // 渲染完整上下文
    pub(crate) fn render_full(&self) -> (WorldStateSnapshot, Vec<WorldStateUpdate>) {
        self.render_with(RenderScope::FullContext, /*stored*/ None, |_, _| {
            (PreviousSectionState::Absent, None)
        })
    }

    /// 无精确持久化快照时回退到保留的模型历史。
    pub(crate) fn render_history_diff<'a>(
        &self,
        previous: Option<&WorldStateSnapshot>,
        items: impl IntoIterator<Item = &'a ResponseItem, IntoIter: DoubleEndedIterator> + Clone,
    ) -> (WorldStateSnapshot, Vec<WorldStateUpdate>) {
        self.render_with(RenderScope::HistoryDiff, previous, |id, section| {
            // 取持久化快照
            let stored = previous.and_then(|previous| previous.section(id));
            // 有快照且节无需保留匹配器时直接使用
            if let Some(stored) = stored
                && !section.has_retained_fragment_matcher()
            {
                return (PreviousSectionState::Known(stored), None);
            }
            // 定义片段匹配谓词：有快照用保留匹配器，否则用旧版匹配器
            let matches = |role: &str, text: &str| {
                if stored.is_some() {
                    section.matches_retained_fragment(role, text)
                } else {
                    section.matches_legacy_fragment(role, text)
                }
            };
            // 从历史条目中筛选匹配的消息文本
            let mut fragments = items
                .clone()
                .into_iter()
                .filter_map(|item| match item {
                    ResponseItem::Message { role, content, .. } => Some((role, content)),
                    _ => None,
                })
                .flat_map(|(role, content)| {
                    content.iter().filter_map(move |item| match item {
                        ContentItem::InputText { text } if matches(role, text) => {
                            Some(text.as_str())
                        }
                        _ => None,
                    })
                });
            // 需要最新片段时取最后一个，否则取第一个
            let retained = if section.needs_latest_fragment() {
                fragments.next_back()
            } else {
                fragments.next()
            };
            // 根据快照与保留片段确定上一节状态
            let state = match (stored, retained) {
                (_, None) => PreviousSectionState::Absent,
                (None, Some(_)) => PreviousSectionState::Unknown,
                (Some(stored), Some(_)) => PreviousSectionState::Known(stored),
            };
            (state, retained)
        })
    }

    // 按范围渲染所有节，收集快照与更新
    fn render_with<'a>(
        &self,
        scope: RenderScope,
        stored: Option<&WorldStateSnapshot>,
        mut previous: impl FnMut(
            &str,
            &dyn ErasedWorldStateSection,
        ) -> (PreviousSectionState<'a, Value>, Option<&'a str>),
    ) -> (WorldStateSnapshot, Vec<WorldStateUpdate>) {
        let mut snapshot = WorldStateSnapshot::default();
        let mut updates = Vec::new();
        for (id, section) in &self.sections {
            // 完整上下文时跳过不纳入的节
            if matches!(scope, RenderScope::FullContext) && !section.include_in_full_context() {
                continue;
            }
            // 获取上一状态与保留片段
            let (prior, retained) = previous(id, section.as_ref());
            let (section_snapshot, section_updates) = section.render_diff(prior, retained);
            // 快照跳过时保留已存储状态，即使历史要求重新渲染
            let section_snapshot = section_snapshot
                .or_else(|| stored.and_then(|snapshot| snapshot.section(id)).cloned());
            if let Some(section_snapshot) = section_snapshot
                && !section_snapshot.is_null()
            {
                snapshot.insert_section(id, section_snapshot);
            }
            updates.extend(section_updates);
        }
        (snapshot, updates)
    }
}

// 递归移除对象中的 null 字段
fn remove_null_object_fields(value: &mut Value) {
    // RFC 7386 中对象里的 null 表示删除，但数组整体替换
    match value {
        Value::Object(values) => {
            values.retain(|_, value| !value.is_null());
            values.values_mut().for_each(remove_null_object_fields);
        }
        Value::Array(_) => {}
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

// 计算从 previous 到 current 的合并补丁
fn create_merge_patch(previous: &Value, current: &Value) -> Option<Value> {
    // 完全相同时无补丁
    if previous == current {
        return None;
    }

    let Value::Object(current) = current else {
        return Some(current.clone());
    };
    let previous = previous.as_object();
    let mut patch = Map::new();

    // 上一对象中存在而当前缺失的键标记为删除
    if let Some(previous) = previous {
        for key in previous.keys() {
            if !current.contains_key(key) {
                patch.insert(key.clone(), Value::Null);
            }
        }
    }

    // 逐键递归计算新增或修改
    for (key, current_value) in current {
        let Some(previous_value) = previous.and_then(|previous| previous.get(key)) else {
            patch.insert(key.clone(), current_value.clone());
            continue;
        };
        if let Some(value_patch) = create_merge_patch(previous_value, current_value) {
            patch.insert(key.clone(), value_patch);
        }
    }

    Some(Value::Object(patch))
}

// 将合并补丁值应用到目标值
fn apply_merge_patch_value(target: &mut Value, patch: &Value) {
    // 嵌套补丁可用标量或数组替换对象
    let Value::Object(patch) = patch else {
        target.clone_from(patch);
        return;
    };
    // RFC 7386 规定非对象值先替换为空对象再合并
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    if let Value::Object(target) = target {
        for (key, value) in patch {
            if value.is_null() {
                target.remove(key);
            } else if let Some(current) = target.get_mut(key) {
                apply_merge_patch_value(current, value);
            } else {
                let mut current = Value::Null;
                apply_merge_patch_value(&mut current, value);
                target.insert(key.clone(), current);
            }
        }
    }
}

// 测试模块：世界状态测试
#[cfg(test)]
#[path = "world_state_tests.rs"]
mod tests;