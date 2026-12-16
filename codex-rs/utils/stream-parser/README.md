# codex-utils-stream-parser

用于增量解析流式文本的小型无依赖工具。

**免责声明**：这段代码相当复杂，Codex 当初没能把它写出来，因此在更新代码之前，请务必深入理解它，不要盲目信任 Codex。修改代码时欢迎同步更新文档。

## 提供的能力

- `StreamTextParser`：消费字符串分块的增量解析器 trait
- `InlineHiddenTagParser<T>`：隐藏行内标签并提取其内容的通用解析器
- `CitationStreamParser`：针对 `<oai-mem-citation>...</oai-mem-citation>` 的便捷封装
- `strip_citations(...)`：用于非流式字符串的一次性辅助函数
- `Utf8StreamParser<P>`：用于可能拆分 UTF-8 码点的原始 `&[u8]` 流的适配器

## 为什么需要它

某些模型输出以流的形式到达，并可能包含隐藏标记（例如 `<oai-mem-citation>...</oai-mem-citation>`），这些标记可能跨越分块边界。独立解析每个分块是错误的，因为标签可能被拆开（`<oai-mem-` + `citation>`）。

本 crate 会跨分块保留解析器状态，返回可立即渲染的安全可见文本，并单独提取隐藏载荷。

## 示例：引用流式解析

```rust
use codex_utils_stream_parser::CitationStreamParser;
use codex_utils_stream_parser::StreamTextParser;

let mut parser = CitationStreamParser::new();

let first = parser.push_str("Hello <oai-mem-");
assert_eq!(first.visible_text, "Hello ");
assert!(first.extracted.is_empty());

let second = parser.push_str("citation>doc A</oai-mem-citation> world");
assert_eq!(second.visible_text, " world");
assert_eq!(second.extracted, vec!["doc A".to_string()]);

let tail = parser.finish();
assert!(tail.visible_text.is_empty());
assert!(tail.extracted.is_empty());
```

## 示例：处理拆分 UTF-8 码点的原始字节流

```rust
use codex_utils_stream_parser::CitationStreamParser;
use codex_utils_stream_parser::Utf8StreamParser;

# fn demo() -> Result<(), codex_utils_stream_parser::Utf8StreamParserError> {
let mut parser = Utf8StreamParser::new(CitationStreamParser::new());

// "é" 跨分块拆分：0xC3 + 0xA9
let first = parser.push_bytes(&[b'H', 0xC3])?;
assert_eq!(first.visible_text, "H");

let second = parser.push_bytes(&[0xA9, b'!'])?;
assert_eq!(second.visible_text, "é!");

let tail = parser.finish()?;
assert!(tail.visible_text.is_empty());
# Ok(())
# }
```

## 示例：自定义隐藏标签

```rust
use codex_utils_stream_parser::InlineHiddenTagParser;
use codex_utils_stream_parser::InlineTagSpec;
use codex_utils_stream_parser::StreamTextParser;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tag {
    Secret,
}

let mut parser = InlineHiddenTagParser::new(vec![InlineTagSpec {
    tag: Tag::Secret,
    open: "<secret>",
    close: "</secret>",
}]);

let out = parser.push_str("a<secret>x</secret>b");
assert_eq!(out.visible_text, "ab");
assert_eq!(out.extracted.len(), 1);
assert_eq!(out.extracted[0].content, "x");
```

## 已知限制

- 标签按字面量、区分大小写匹配
- 不支持嵌套标签
- 流可能返回空对象。
