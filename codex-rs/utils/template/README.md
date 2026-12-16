# codex-utils-template

用于提示词和文本资产的小型、严格的字符串模板引擎。

支持的语法：

- `{{ name }}` 占位符插值
- `{{{{` 表示字面量 `{{`
- `}}}}` 表示字面量 `}}`

该库有意保持严格：

- 占位符格式错误时解析失败
- 缺少值时渲染失败
- 存在重复值时渲染失败
- 存在模板未使用的多余值时渲染失败

## 示例

```rust
use codex_utils_template::Template;
use codex_utils_template::render;

let template = Template::parse(
    "Hello, {{ name }}.\nLiteral braces: {{{{ and }}}}.\nMode: {{ mode }}",
)?;

let rendered = template.render([
    ("name", "Codex"),
    ("mode", "strict"),
])?;

assert_eq!(
    rendered,
    "Hello, Codex.\nLiteral braces: {{ and }}.\nMode: strict"
);

let one_shot = render("Hi {{ who }}!", [("who", "there")])?;
assert_eq!(one_shot, "Hi there!");
# Ok::<(), Box<dyn std::error::Error>>(())
```
