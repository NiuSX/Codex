// 引入插件指令关闭标签常量
use codex_protocol::protocol::PLUGINS_INSTRUCTIONS_CLOSE_TAG;
// 引入插件指令开启标签常量
use codex_protocol::protocol::PLUGINS_INSTRUCTIONS_OPEN_TAG;

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 可用插件指令片段，持有指令文本
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AvailablePluginsInstructions(pub(crate) String);

// 从已解析的通用插件消息构造插件指令，组装简介与用法章节
impl From<codex_prompts::ResolvedGenericPluginMessages> for AvailablePluginsInstructions {
    fn from(messages: codex_prompts::ResolvedGenericPluginMessages) -> Self {
        let intro = messages.intro;
        let usage = messages.usage_instructions;
        Self(format!(
            "\n## Plugins\n{intro}\n### How to use plugins\n{usage}\n"
        ))
    }
}

// 默认实现：取内置模型消息中的通用插件指引
impl Default for AvailablePluginsInstructions {
    fn default() -> Self {
        Self::from(codex_prompts::ResolvedModelMessages::bundled().generic_plugin())
    }
}

// 为可用插件指令实现带上下文用户片段 trait
impl ContextualUserFragment for AvailablePluginsInstructions {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("plugins.usage_instructions".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回插件指令的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        (
            PLUGINS_INSTRUCTIONS_OPEN_TAG,
            PLUGINS_INSTRUCTIONS_CLOSE_TAG,
        )
    }

    // 返回指令文本作为正文
    fn body(&self) -> ContentItem {
        input_text(self.0.clone())
    }
}