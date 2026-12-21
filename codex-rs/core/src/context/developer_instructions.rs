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

// 开发者指令片段，持有指令文本
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeveloperInstructions {
    // 指令文本
    instructions: String,
}

// 开发者指令实现块
impl DeveloperInstructions {
    // 从可转换为字符串的指令构造实例
    pub(crate) fn new(instructions: impl Into<String>) -> Self {
        Self {
            instructions: instructions.into(),
        }
    }
}

// 为开发者指令实现带上下文用户片段 trait
impl ContextualUserFragment for DeveloperInstructions {
    // 返回非附加需求来源的开发者指令元数据
    fn content_metadata(&self) -> ContentItemMetadata {
        ContentItemMetadata::developer_instructions(/*from_additional_requirements*/ false)
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("generic.developer_instructions".to_string())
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

    // 返回指令文本作为正文
    fn body(&self) -> ContentItem {
        input_text(self.instructions.clone())
    }
}