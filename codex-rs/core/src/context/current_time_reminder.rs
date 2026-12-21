// 引入日期时间类型
use chrono::DateTime;
// 引入 UTC 时区类型
use chrono::Utc;

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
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

// 当前时间提醒片段，持有当前时间
pub(crate) struct CurrentTimeReminder {
    // 当前 UTC 时间
    current_time: DateTime<Utc>,
}

// 当前时间提醒实现块
impl CurrentTimeReminder {
    // 以给定当前时间构造提醒
    pub(crate) fn new(current_time: DateTime<Utc>) -> Self {
        Self { current_time }
    }

    // 返回按 "%Y-%m-%d %H:%M:%S UTC" 格式化的时间字符串
    pub(crate) fn formatted_time(&self) -> String {
        self.current_time
            .format("%Y-%m-%d %H:%M:%S UTC")
            .to_string()
    }
}

// 为当前时间提醒实现带上下文用户片段 trait
impl ContextualUserFragment for CurrentTimeReminder {
    // 返回时钟命名空间的工具元数据
    fn content_metadata(&self) -> ContentItemMetadata {
        ContentItemMetadata::tool(Some(ContentItemNamespace::Clock))
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("current_time.reminder".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回当前时间提醒的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        ("<current_time_reminder>", "</current_time_reminder>")
    }

    // 返回含格式化时间的正文
    fn body(&self) -> ContentItem {
        input_text(format!("It is {}.", self.formatted_time()))
    }
}

// 当前时间不可用片段
pub(crate) struct CurrentTimeUnavailable;

// 当前时间不可用实现块
impl CurrentTimeUnavailable {
    // 失败提示文本常量
    pub(crate) const MESSAGE: &str = "failed to read current time";
}

// 为当前时间不可用实现带上下文用户片段 trait
impl ContextualUserFragment for CurrentTimeUnavailable {
    // 返回时钟命名空间的工具元数据
    fn content_metadata(&self) -> ContentItemMetadata {
        ContentItemMetadata::tool(Some(ContentItemNamespace::Clock))
    }

    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("current_time.unavailable".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回当前时间不可用的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        ("<current_time_unavailable>", "</current_time_unavailable>")
    }

    // 返回失败提示文本作为正文
    fn body(&self) -> ContentItem {
        input_text(Self::MESSAGE.to_string())
    }
}