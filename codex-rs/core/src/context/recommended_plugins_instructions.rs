use super::ContextualUserFragment;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ContentItemKind;
use codex_protocol::models::input_text;
use codex_tools::DiscoverableTool;

// 端点候选项的显示名称最多为 64 个 Unicode 字符，标识最多为 64 个 ASCII 字符。
// 加上精选市场后缀、50 条记录、500 字节介绍文本和片段标记，最终内容最多为 17,946 字节。
// 如果上游标识限制或市场后缀发生变化，需要重新评估此限制，不能截断这些信息。
const MAX_RECOMMENDED_PLUGINS: usize = 50;

// 推荐插件指令结构体。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RecommendedPluginsInstructions {
    plugins: Vec<DiscoverableTool>,
    intro: String,
}

impl RecommendedPluginsInstructions {
    // 根据插件列表和推荐消息创建实例，列表为空时返回 None。
    pub(crate) fn from_plugins(
        plugins: &[DiscoverableTool],
        messages: &codex_prompts::ResolvedPluginRecommendationMessages,
    ) -> Option<Self> {
        // 没有可推荐的插件时不生成指令。
        if plugins.is_empty() {
            return None;
        }
        Some(Self {
            // 保存插件推荐介绍文本。
            intro: messages.intro.clone(),
            // 限制推荐插件数量并克隆插件数据。
            plugins: plugins
                .iter()
                .take(MAX_RECOMMENDED_PLUGINS)
                .cloned()
                .collect(),
        })
    }
}

impl ContextualUserFragment for RecommendedPluginsInstructions {
    // 返回插件推荐指令的内容类型。
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("plugins.recommendations".to_string())
    }

    // 指定指令内容的角色为 developer。
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回插件推荐内容的起止标记。
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 定义插件推荐内容的 XML 标记。
    fn type_markers() -> (&'static str, &'static str) {
        ("<recommended_plugins>", "</recommended_plugins>")
    }

    // 将插件名称、标识和介绍文本组合为推荐内容。
    fn body(&self) -> ContentItem {
        // 遍历插件列表并生成格式化的推荐条目。
        let plugins = self
            .plugins
            .iter()
            .map(|plugin| format!("- {} ({})", plugin.name(), plugin.id()))
            .collect::<Vec<_>>()
            .join("\n");
        // 获取插件推荐介绍文本。
        let intro = &self.intro;
        input_text(format!("\n{intro}\n\n{plugins}\n"))
    }
}

// 引入插件推荐指令相关的单元测试。
#[cfg(test)]
#[path = "recommended_plugins_instructions_tests.rs"]
mod tests;