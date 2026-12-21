//! 隐藏的用户上下文片段，供扩展拥有的模型引导使用。

// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入错误 trait
use std::error::Error;
// 引入格式化 trait
use std::fmt;

// 内部上下文起始标记
const CONTEXT_START_MARKER: &str = "<codex_internal_context";
// 内部上下文结束标记
const CONTEXT_END_MARKER: &str = "</codex_internal_context>";
// 旧版目标上下文起始标记
const LEGACY_GOAL_CONTEXT_START_MARKER: &str = "<goal_context>";
// 旧版目标上下文结束标记
const LEGACY_GOAL_CONTEXT_END_MARKER: &str = "</goal_context>";
// source 属性起始片段
const SOURCE_ATTR_START: &str = " source=\"";
// source 属性结束片段
const SOURCE_ATTR_END: &str = "\">";

/// 隐藏内部模型上下文的来源标签。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternalContextSource(String);

// 内部上下文来源实现块
impl InternalContextSource {
    /// 为内部模型上下文片段创建来源标签。
    ///
    /// 来源被有意限制，以便该值可无转义地嵌入包装器，且在存储历史中易于审计。
    pub fn new(source: impl Into<String>) -> Result<Self, InvalidInternalContextSource> {
        let source = source.into();
        if is_valid_source(&source) {
            Ok(Self(source))
        } else {
            Err(InvalidInternalContextSource { source })
        }
    }

    /// 从受信任的静态字符串创建来源标签。
    pub fn from_static(source: &'static str) -> Self {
        Self::new(source)
            .unwrap_or_else(|_| panic!("invalid static internal context source: {source}"))
    }

    // 返回来源标签字符串
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// 当内部模型上下文来源非法时返回的错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidInternalContextSource {
    // 非法来源字符串
    source: String,
}

// 为非法内部上下文来源实现格式化 trait
impl fmt::Display for InvalidInternalContextSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let source = &self.source;
        write!(
            f,
            "invalid internal model context source {source:?}; expected [a-z][a-z0-9_]*"
        )
    }
}

// 标记该错误类型为错误
impl Error for InvalidInternalContextSource {}

/// 注入模型输入的隐藏运行时拥有上下文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternalModelContextFragment {
    // 来源标签
    source: InternalContextSource,
    // 上下文正文
    body: String,
}

// 内部模型上下文片段实现块
impl InternalModelContextFragment {
    /// 创建带扩展拥有来源标签的隐藏模型上下文。
    pub fn new(source: InternalContextSource, body: impl Into<String>) -> Self {
        Self {
            source,
            body: body.into(),
        }
    }
}

// 为内部模型上下文片段实现带上下文用户片段 trait
impl ContextualUserFragment for InternalModelContextFragment {
    // 返回含来源前缀的内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind(format!("{}.internal_context", self.source.as_str()))
    }

    // 返回角色为 user
    fn role(&self) -> &'static str {
        "user"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回内部上下文的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        (CONTEXT_START_MARKER, CONTEXT_END_MARKER)
    }

    // 判断文本是否为内部上下文片段格式（含旧版目标上下文兼容）
    fn matches_text(text: &str) -> bool {
        let trimmed = text.trim();
        if matches_legacy_goal_context(trimmed) {
            return true;
        }

        // 校验起始标记、source 属性与结束标记
        let Some(rest) = trimmed.strip_prefix(CONTEXT_START_MARKER) else {
            return false;
        };
        let Some(rest) = rest.strip_prefix(SOURCE_ATTR_START) else {
            return false;
        };
        let Some((source, body_and_close)) = rest.split_once(SOURCE_ATTR_END) else {
            return false;
        };

        is_valid_source(source) && body_and_close.ends_with(CONTEXT_END_MARKER)
    }

    // 返回含 source 属性与正文的片段内容
    fn body(&self) -> ContentItem {
        let source = self.source.as_str();
        let body = &self.body;
        input_text(format!(" source=\"{source}\">\n{body}\n"))
    }
}

// 判断文本是否为旧版目标上下文格式
fn matches_legacy_goal_context(text: &str) -> bool {
    text.starts_with(LEGACY_GOAL_CONTEXT_START_MARKER)
        && text.ends_with(LEGACY_GOAL_CONTEXT_END_MARKER)
}

// 判断来源标签是否合法：首字符为小写字母，其余为小写字母、数字或下划线
fn is_valid_source(source: &str) -> bool {
    let mut chars = source.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_lowercase()
        && chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}