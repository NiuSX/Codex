// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入内容条目元数据类型
use codex_protocol::models::ContentItemMetadata;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 钩子附加上下文片段，持有文本与元数据
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HookAdditionalContext {
    // 上下文文本
    text: String,
    // 内容条目元数据
    metadata: ContentItemMetadata,
}

// 钩子附加上下文实现块
impl HookAdditionalContext {
    // 以文本与元数据构造实例
    pub(crate) fn new(text: String, metadata: ContentItemMetadata) -> Self {
        Self { text, metadata }
    }
}

// 为钩子附加上下文实现带上下文用户片段 trait
impl ContextualUserFragment for HookAdditionalContext {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("hooks.additional_context".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 类型标记为空
    fn type_markers() -> (&'static str, &'static str) {
        ("", "")
    }

    // 返回上下文文本作为正文
    fn body(&self) -> ContentItem {
        input_text(self.text.clone())
    }

    // 返回构造时提供的元数据
    fn content_metadata(&self) -> ContentItemMetadata {
        self.metadata.clone()
    }
}