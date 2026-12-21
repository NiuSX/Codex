//! 初始基础指令，记录在增量工具窗口的历史中。

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入响应条目类型
use codex_protocol::models::ResponseItem;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 基础指令片段，持有指令文本
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BaseInstructionsFragment(pub(crate) String);

// 基础指令片段实现块
impl BaseInstructionsFragment {
    // 内容条目种类常量
    pub(crate) const KIND: &str = "model.base_instructions";

    /// 仅读取由 harness 专门分类的基础条目，包括显式为空的基础指令。
    pub(crate) fn text_from_item(item: &ResponseItem) -> Option<&str> {
        // 必须是带内部元数据的消息条目
        let ResponseItem::Message {
            role,
            content,
            internal_chat_message_metadata_passthrough: Some(metadata),
            ..
        } = item
        else {
            return None;
        };
        // 校验角色、内容与内容条目种类均符合基础指令格式
        match (
            role.as_str(),
            content.as_slice(),
            metadata.content_item_kinds.as_deref(),
        ) {
            ("developer", [ContentItem::InputText { text }], Some([kind]))
                if kind.as_str() == Self::KIND =>
            {
                Some(text)
            }
            _ => None,
        }
    }
}

// 为基础指令片段实现带上下文用户片段 trait
impl ContextualUserFragment for BaseInstructionsFragment {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind(Self::KIND.to_string())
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
        input_text(self.0.clone())
    }
}