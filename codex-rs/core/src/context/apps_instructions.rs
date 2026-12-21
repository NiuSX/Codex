//! 以相同的开发者来源信息渲染内置 Apps 指引与目录更新。
//! 旧客户端在从保留历史恢复时只识别内置标记。

// 引入 Codex Apps MCP 服务器名常量
use codex_mcp::CODEX_APPS_MCP_SERVER_NAME;
// 引入 Apps 指令关闭标签常量
use codex_protocol::protocol::APPS_INSTRUCTIONS_CLOSE_TAG;
// 引入 Apps 指令开启标签常量
use codex_protocol::protocol::APPS_INSTRUCTIONS_OPEN_TAG;
// 引入目录 Apps 指令关闭标签常量
use codex_protocol::protocol::CATALOG_APPS_INSTRUCTIONS_CLOSE_TAG;
// 引入目录 Apps 指令开启标签常量
use codex_protocol::protocol::CATALOG_APPS_INSTRUCTIONS_OPEN_TAG;

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 内置 Apps 指令片段，持有指令文本
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AppsInstructions(pub(crate) String);

// 内置 Apps 指令的默认实现，取内置模型消息中的使用指引
impl Default for AppsInstructions {
    fn default() -> Self {
        Self(
            codex_prompts::ResolvedModelMessages::bundled()
                .apps_usage_instructions(CODEX_APPS_MCP_SERVER_NAME)
                .usage_instructions,
        )
    }
}

// 为内置 Apps 指令实现带上下文用户片段 trait
impl ContextualUserFragment for AppsInstructions {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("apps.instructions".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回内置 Apps 指令的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        (APPS_INSTRUCTIONS_OPEN_TAG, APPS_INSTRUCTIONS_CLOSE_TAG)
    }

    // 返回指令文本作为正文
    fn body(&self) -> ContentItem {
        input_text(self.0.clone())
    }
}

// 目录 Apps 指令片段，持有指令文本
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CatalogAppsInstructions(pub(crate) String);

// 为目录 Apps 指令实现带上下文用户片段 trait
impl ContextualUserFragment for CatalogAppsInstructions {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("apps.instructions".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回目录 Apps 指令的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        (
            CATALOG_APPS_INSTRUCTIONS_OPEN_TAG,
            CATALOG_APPS_INSTRUCTIONS_CLOSE_TAG,
        )
    }

    // 返回指令文本作为正文
    fn body(&self) -> ContentItem {
        input_text(self.0.clone())
    }
}