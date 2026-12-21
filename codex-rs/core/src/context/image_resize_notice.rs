// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;

// 图片缩放通知来源枚举
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImageResizeNoticeSource {
    // 来自用户消息
    UserMessage,
    // 来自工具输出
    ToolOutput,
}

// 单张已缩放图片的信息
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResizedImage {
    // 图片序号
    pub(crate) image_number: usize,
    // 图片总数
    pub(crate) image_count: usize,
    // 原始宽度
    pub(crate) source_width: u32,
    // 原始高度
    pub(crate) source_height: u32,
    // 处理后宽度
    pub(crate) prepared_width: u32,
    // 处理后高度
    pub(crate) prepared_height: u32,
}

// 图片缩放通知片段
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImageResizeNotice {
    // 通知来源
    source: ImageResizeNoticeSource,
    // 已缩放图片列表
    resized_images: Vec<ResizedImage>,
}

// 图片缩放通知实现块
impl ImageResizeNotice {
    // 以来源与已缩放图片列表构造实例
    pub(crate) fn new(source: ImageResizeNoticeSource, resized_images: Vec<ResizedImage>) -> Self {
        Self {
            source,
            resized_images,
        }
    }
}

// 为图片缩放通知实现带上下文用户片段 trait
impl ContextualUserFragment for ImageResizeNotice {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("images.resize_notice".to_string())
    }

    // 返回角色为 developer
    fn role(&self) -> &'static str {
        "developer"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回图片缩放通知的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        ("<image_resize_notice>", "</image_resize_notice>")
    }

    // 返回逐张图片的缩放说明正文
    fn body(&self) -> ContentItem {
        // 将来源枚举映射为可读文本
        let source = match self.source {
            ImageResizeNoticeSource::UserMessage => "user message",
            ImageResizeNoticeSource::ToolOutput => "tool output",
        };
        // 为每张图片生成一条缩放说明并以换行连接
        let notices = self
            .resized_images
            .iter()
            .map(|image| {
                format!(
                    "Image {} of {} in the preceding {source} was resized from {}x{} to {}x{} pixels.",
                    image.image_number,
                    image.image_count,
                    image.source_width,
                    image.source_height,
                    image.prepared_width,
                    image.prepared_height,
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        input_text(format!("\n{notices}\n"))
    }
}