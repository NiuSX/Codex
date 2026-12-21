//! 针对被未指定内容过滤器拦截的响应提供的有界恢复指引。

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 内容过滤器指引片段，持有指引文本
pub(crate) struct ContentFilterGuidance {
    // 指引文本
    pub(crate) text: String,
}

// 为内容过滤器指引实现带上下文用户片段 trait
impl ContextualUserFragment for ContentFilterGuidance {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("generic.content_filter_guidance".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回内容过滤器指引的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        ("<content_filter_guidance>", "</content_filter_guidance>")
    }

    // 返回带换行包裹的指引文本作为正文
    fn body(&self) -> ContentItem {
        input_text(format!("\n{}\n", self.text))
    }
}