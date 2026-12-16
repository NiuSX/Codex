# codex-execpolicy

## 概览

- 策略引擎和 CLI 围绕 `prefix_rule(pattern=[...], decision?, justification?, match?, not_match?)` 以及 `host_executable(name=..., paths=[...])` 构建。
- 本版本覆盖 execpolicy 语言的前缀规则子集以及宿主可执行文件元数据；后续会支持更丰富的语言。
- Token 按顺序匹配；`pattern` 中的任意元素都可以是列表，表示候选选项。`decision` 默认为 `allow`；有效值为 `allow`、`prompt`、`forbidden`。
- `justification` 是可选的人类可读说明，解释规则存在的原因。它可以用于任何 `decision`，并可能在不同上下文中呈现（例如审批提示或拒绝消息）。当 `decision = "forbidden"` 时，适当时请在 `justification` 中给出推荐的替代方案（例如 ``"Use `jj` instead of `git`."``）。
- `match` / `not_match` 提供在加载时校验的示例调用（可以看作单元测试）；示例可以是 token 数组或字符串（字符串使用 `shlex` 分词）。
- CLI 始终打印评估结果的 JSON 序列化形式。

## 策略形态

- 前缀规则使用 Starlark 语法：

```starlark
prefix_rule(
    pattern = ["cmd", ["alt1", "alt2"]], # ordered tokens; list entries denote alternatives
    decision = "prompt",                 # allow | prompt | forbidden; defaults to allow
    justification = "explain why this rule exists",
    match = [["cmd", "alt1"], "cmd alt2"],           # examples that must match this rule
    not_match = [["cmd", "oops"], "cmd alt3"],       # examples that must not match this rule
)
```

- 宿主可执行文件元数据可以选择性地约束哪些绝对路径可以通过 basename 规则解析：

```starlark
host_executable(
    name = "git",
    paths = [
        "/opt/homebrew/bin/git",
        "/usr/bin/git",
    ],
)
```

- 匹配语义：
  - execpolicy 总是优先尝试精确的第一个 token 匹配。
  - 禁用宿主可执行文件解析时，`/usr/bin/git status` 只匹配第一个 token 为 `/usr/bin/git` 的规则。
  - 启用宿主可执行文件解析时，如果没有精确规则匹配，execpolicy 可以从 `/usr/bin/git` 回退到 `git` 的 basename 规则。
  - `host_executable()` 声明会将 basename 回退限制在其列出的绝对路径上。声明同时应用于命令的 basename 和匹配规则中的程序名；如果两者都有声明，路径必须同时出现在两个列表中。
  - 如果没有适用的声明，则允许 basename 回退。

## CLI

- 在 Codex CLI 中，使用 `codex execpolicy check` 子命令并传入一个或多个策略文件（例如 `src/default.rules`）来检查命令：

```bash
codex execpolicy check --rules path/to/policy.rules git status
```

- 若要为绝对程序路径启用 basename 回退，请传入 `--resolve-host-executables`：

```bash
codex execpolicy check \
  --rules path/to/policy.rules \
  --resolve-host-executables \
  /usr/bin/git status
```

- 传入多个 `--rules` 标志可合并规则，按提供的顺序评估；使用 `--pretty` 输出格式化 JSON。
- 开发期间也可以直接运行独立的 dev 二进制：

```bash
cargo run -p codex-execpolicy -- check --rules path/to/policy.rules git status
```

- 结果示例：
  - 匹配：`{"matchedRules":[{...}],"decision":"allow"}`
  - 不匹配：`{"matchedRules":[]}`

## 响应形态

```json
{
  "matchedRules": [
    {
      "prefixRuleMatch": {
        "matchedPrefix": ["<token>", "..."],
        "decision": "allow|prompt|forbidden",
        "resolvedProgram": "/absolute/path/to/program",
        "justification": "..."
      }
    }
  ],
  "decision": "allow|prompt|forbidden"
}
```

- 当没有规则匹配时，`matchedRules` 为空数组，且省略 `decision`。
- `matchedRules` 列出所有前缀匹配该命令的规则；`matchedPrefix` 是实际匹配的精确前缀。
- 除非通过 basename 回退匹配到绝对可执行文件路径，否则省略 `resolvedProgram`。
- 最终 `decision` 是所有匹配中最严格的严重级别（`forbidden` > `prompt` > `allow`）。

注意：`execpolicy` 命令仍处于预览阶段。API 将来可能会有破坏性变更。

在 `prefix_rule` 上设置 `canonical_matching=True`，可对前缀中的每个 token（包括备选项）使用 Unicode 规范无大小写匹配。例如，`["bash", "run"]` 可匹配 `bAſh RUN`，包含 `café` 的规则也可匹配后跟组合重音符的 `CAFE`。此比较在不解析文件系统可执行文件的情况下对比提供的 token。前缀规则默认区分大小写精确匹配。
