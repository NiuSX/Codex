//! 将可生成代理的模型选项保存在追加式上下文中，而非工具模式中。
//! 快照比较实际展示给模型的有界文本；目录刷新从不重写早期消息，
//! 且缺失保留上下文时重新提供一份目录。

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
// 引入可生成代理模型覆盖数量上限常量
use crate::agent::child_config::MAX_SPAWN_AGENT_MODEL_OVERRIDES;
// 引入模型是否支持多代理后端的判断函数
use crate::agent::child_config::model_supports_multi_agent_backend;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入 XML 转义文本追加函数
use crate::context::environment_context::push_xml_escaped_text;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入内容条目元数据类型
use codex_protocol::models::ContentItemMetadata;
// 引入内容条目命名空间类型
use codex_protocol::models::ContentItemNamespace;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入模型预设类型
use codex_protocol::openai_models::ModelPreset;
// 引入多代理版本类型
use codex_protocol::protocol::MultiAgentVersion;

// 渲染字节上限（含 XML 转义与标记；即便按字节回退也不超过 1,000 令牌）
const MAX_RENDERED_BYTES: usize = 1_000;
// 描述文本最大字符数
const MAX_DESCRIPTION_CHARS: usize = 250;
// 省略提示文本
const OMITTED_NOTICE: &str = "Additional model choices omitted.\n";

/// 当前模型选项，或用于使保留列表失效的空目录。
#[derive(Clone, Default)]
pub(crate) struct ModelCatalogState {
    // 目录文本
    catalog: String,
    // 可选的内容命名空间
    namespace: Option<ContentItemNamespace>,
}

// 模型目录状态实现块
impl ModelCatalogState {
    // 从模型预设列表与多代理版本构造目录状态
    pub(crate) fn new(models: &[ModelPreset], multi_agent_version: MultiAgentVersion) -> Self {
        let mut catalog = String::new();
        // 筛选选择器中可见、支持多代理后端并限制数量的模型
        let mut models = models
            .iter()
            .filter(|model| model.show_in_picker)
            .filter(|model| model_supports_multi_agent_backend(model, multi_agent_version))
            .take(MAX_SPAWN_AGENT_MODEL_OVERRIDES)
            .collect::<Vec<_>>();
        // 按模型名排序，使选项不受选择器顺序影响
        models.sort_by(|left, right| left.model.cmp(&right.model));
        // 无模型时给出说明
        if models.is_empty() {
            catalog.push_str("No picker-visible model overrides are currently loaded.\n");
        }
        // 计算正文字节预算
        let (open, close) = Self::type_markers();
        let body_budget = MAX_RENDERED_BYTES - open.len() - close.len() - 2;
        for model in models {
            // 构造该模型的描述行
            let mut line = format!("- `{}`: ", model.model);
            line.extend(model.description.chars().take(MAX_DESCRIPTION_CHARS));
            // 描述超出上限时追加省略号
            if model.description.chars().count() > MAX_DESCRIPTION_CHARS {
                line.push('…');
            }
            // 追加推理强度列表并标注默认项
            if !model.supported_reasoning_efforts.is_empty() {
                line.push_str(" Reasoning efforts: ");
                for (index, preset) in model.supported_reasoning_efforts.iter().enumerate() {
                    if index > 0 {
                        line.push_str(", ");
                    }
                    line.push_str(preset.effort.as_str());
                    if preset.effort == model.default_reasoning_effort {
                        line.push_str(" (default)");
                    }
                }
                line.push('.');
            }
            // 追加服务层级列表
            if !model.service_tiers.is_empty() {
                line.push_str(" Service tiers: ");
                for (index, tier) in model.service_tiers.iter().enumerate() {
                    if index > 0 {
                        line.push_str(", ");
                    }
                    line.push_str(tier.id.as_str());
                }
                line.push('.');
            }
            // 对行文本做 XML 转义
            let mut escaped = String::new();
            push_xml_escaped_text(&mut escaped, &line);
            // 超出预算时追加省略提示并停止，避免截断模型 ID 或能力列表
            if catalog.len() + escaped.len() + 1 + OMITTED_NOTICE.len() > body_budget {
                catalog.push_str(OMITTED_NOTICE);
                break;
            }
            catalog.push_str(&escaped);
            catalog.push('\n');
        }
        Self {
            catalog,
            namespace: None,
        }
    }

    // 设置内容命名空间
    pub(crate) fn with_namespace(mut self, namespace: Option<ContentItemNamespace>) -> Self {
        self.namespace = namespace;
        self
    }
}

// 为模型目录状态实现带上下文用户片段 trait
impl ContextualUserFragment for ModelCatalogState {
    // 返回工具类型元数据
    fn content_metadata(&self) -> ContentItemMetadata {
        ContentItemMetadata::tool(self.namespace.clone())
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("multi_agent.model_catalog".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回模型目录的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        ("<model_catalog>", "</model_catalog>")
    }

    // 返回正文内容，空目录时输出失效提示
    fn body(&self) -> ContentItem {
        input_text(if self.catalog.is_empty() {
            "\nThe previous spawn_agent model catalog no longer applies.\n".to_string()
        } else {
            format!("\n{}", self.catalog)
        })
    }
}

// 为模型目录状态实现世界状态节 trait
impl WorldStateSection for ModelCatalogState {
    // 节标识常量
    const ID: &'static str = "model_catalog";
    // 快照类型为哈希值
    type Snapshot = WorldStateHash;

    // 判断片段是否为旧版模型目录格式
    fn matches_legacy_fragment(role: &str, text: &str) -> bool {
        role == "developer" && Self::matches_text(text)
    }

    // 支持保留片段匹配器
    fn has_retained_fragment_matcher() -> bool {
        true
    }

    // 判断保留片段是否匹配
    fn matches_retained_fragment(role: &str, text: &str) -> bool {
        Self::matches_legacy_fragment(role, text)
    }

    // 渲染与上一快照的差异，仅在目录内容变化时输出
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 计算当前片段的哈希
        let current = WorldStateHash::from_fragment(self);
        // 哈希未变，或空目录且上一状态缺失时无需更新
        if matches!(previous, PreviousSectionState::Known(previous) if previous == &current)
            || self.catalog.is_empty() && matches!(previous, PreviousSectionState::Absent)
        {
            return (Some(current), Vec::new());
        }
        (
            Some(current),
            vec![WorldStateUpdate::fragment(self.clone())],
        )
    }
}