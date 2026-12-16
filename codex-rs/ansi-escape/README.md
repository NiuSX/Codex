# oai-codex-ansi-escape

对 <https://crates.io/crates/ansi-to-tui> 功能进行封装的小型辅助函数：

```rust
pub fn ansi_escape_line(s: &str) -> Line<'static>
pub fn ansi_escape<'a>(s: &'a str) -> Text<'a>
```

优点：

- `ansi_to_tui::IntoText` 不需要在整个 TUI crate 中引入作用域
- 当 `IntoText` 返回 `Err` 时我们会 `panic!()` 并记录日志，这样调用方无需自行处理
