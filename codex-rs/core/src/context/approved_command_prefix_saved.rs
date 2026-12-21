// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 已保存前缀的内容条目种类常量
pub(crate) const SAVED_PREFIX_KIND: &str = "permissions.approved_command_prefix_saved";

// 已批准命令前缀保存消息的前缀常量
pub(crate) const APPROVED_COMMAND_PREFIX_SAVED_MESSAGE_PREFIX: &str =
    "Approved command prefix saved:";

// 已批准命令前缀保存片段，持有通知文本
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ApprovedCommandPrefixSaved {
    // 通知文本
    text: String,
}

// 已批准命令前缀保存片段实现块
impl ApprovedCommandPrefixSaved {
    /// 目录标题上限为 500 个 UTF-8 字节。将内置标记置于最前，
    /// 使旧客户端可在回滚时裁剪此通知。前缀列表保留其自身的
    /// 大小限制与截断提示。
    pub(crate) fn new(prefixes: String, heading: Option<&str>) -> Self {
        let marker = APPROVED_COMMAND_PREFIX_SAVED_MESSAGE_PREFIX;
        // 有自定义标题时插入标题行，否则仅输出标记与前缀
        let text = match heading {
            Some(heading) if heading != marker => format!("{marker}\n{heading}\n{prefixes}"),
            Some(_) | None => format!("{marker}\n{prefixes}"),
        };
        Self { text }
    }
}

// 为已批准命令前缀保存片段实现带上下文用户片段 trait
impl ContextualUserFragment for ApprovedCommandPrefixSaved {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind(SAVED_PREFIX_KIND.to_string())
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

    // 返回通知文本作为正文
    fn body(&self) -> ContentItem {
        input_text(self.text.clone())
    }
}