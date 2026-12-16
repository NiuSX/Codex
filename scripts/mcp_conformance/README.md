# MCP 客户端一致性测试

本目录针对官方 Model Context Protocol 客户端一致性测试套件，测试实际的 Codex 可执行文件。它覆盖已发布的 legacy、中间版本 `2025-11-25` 和现代 `2026-07-28` 协议、localhost HTTP、stdio、OAuth，以及额外的传输和安全回归 fixture。

官方上游套件固定为 `modelcontextprotocol/conformance@49103de6ed70804e940637bf3e9e29e4a3f54e64`。请使用仓库 `.nvmrc` 中的 Node.js 版本以及 Python 3.10 或更高版本。

## 运行一致性门禁

首先安装冻结的工作区依赖并构建 Codex：

```bash
pnpm install --frozen-lockfile
cargo build --locked --manifest-path codex-rs/Cargo.toml -p codex-cli --bin codex
```

在已发布的 Codex 检出中运行：

```bash
python3 scripts/mcp_conformance/run_codex_compliance.py \
  codex-rs/target/debug/codex \
  --conformance-cli node_modules/@modelcontextprotocol/conformance/dist/index.js \
  --baseline-report scripts/mcp_conformance/regression-baseline-v1.json \
  --report /tmp/codex-mcp-conformance.json
```

位置参数可执行文件也可以指向已构建的 Codex 二进制。`--conformance-cli` 会选择由 lockfile 安装的确切上游 JavaScript runner，而不是在测试期间下载会变化的版本。

## 基线的含义

`regression-baseline-v1.json` 是一个紧凑、经过评审的快照，记录上游修订版本、必需协议版本、HTTP 与 stdio 传输、启用的现代特性、OAuth 覆盖范围以及各个通过和失败的检查标识。

门禁只有在以下条件全部满足时才成功退出：

- 上游套件和现代特性与已提交的基线一致。
- 已实际测试发布的 legacy、中间和现代协议。
- 已实际运行必需的 HTTP、stdio 和认证场景。
- 所有之前通过的检查仍然通过。
- 没有新增失败检查。

已有的已知失败仍会显示在完整 JSON 报告中。特别是，`success` 描述完整的上游一致性，而 `regressionGate.success` 描述无新增回归的合并门禁；门禁不会把已有失败重新标记为通过。

从经过评审的完整报告创建紧凑基线，无需再次联系上游套件：

```bash
python3 scripts/mcp_conformance/run_codex_compliance.py \
  /absolute/path/to/codex \
  --baseline-report /absolute/path/to/full-conformance-report.json \
  --extract-baseline /tmp/mcp-conformance-regression-baseline-v1.json
```

或者在完整一致性运行中添加 `--write-baseline /tmp/mcp-conformance-regression-baseline-v1.json`。请评审每一次基线变更；不要为了隐藏回归而重新生成基线。

## 运行生产评审器回归门禁

单独的评审器门禁在全部三种协议模式（发布、legacy 和 modern）下测试真实的 Codex app-server。它覆盖 stdio 和 localhost HTTP、精确整数工具与 elicitation schema、有界多轮请求、格式错误的发现响应 ID、重复分页游标、SSE 帧格式与 keepalive，以及目录边界。在已发布的 Codex 检出中运行：

```bash
python3 scripts/mcp_conformance/review_regressions.py \
  /absolute/path/to/codex \
  --mode all \
  --baseline-report scripts/mcp_conformance/review-regression-baseline-v1.json \
  --report /tmp/codex-mcp-review-regressions.json
```

完整的、基于 main 的基线记录全部 186 个真实检查标识和全部 21 个必需用例。已有失败仍会在完整报告中明确显示；`regressionGate.success: true` 表示不存在新失败或缺失的检查。改进项记录在 `fixedChecks` 下。门禁绝不会把已有失败归类为通过检查。

从经过评审的完整生产报告提取紧凑、确定性的评审器基线，无需重新运行客户端：

```bash
python3 scripts/mcp_conformance/review_regressions.py \
  /absolute/path/to/codex \
  --baseline-report /absolute/path/to/full-review-regressions.json \
  --extract-baseline /tmp/review-regression-baseline-v1.json
```

请评审每一次基线更新。不要为了隐藏回归而重新生成基线。

## 运行 fixture 自测

```bash
env PYTEST_DISABLE_PLUGIN_AUTOLOAD=1 \
  python3 -m pytest -q scripts/mcp_conformance
```

## 运行必需的 SDK 集成

现有的必需 SDK 工作流会运行完整的 Python fixture 自测。其 TypeScript job 会构建实际的 Codex 可执行文件、设置 `CODEX_EXEC_PATH`、安装固定版本的上游一致性 runner，并运行官方认证套件和单独的生产评审器回归矩阵。两个门禁都不能跳过。若要在本地复现聚焦的集成测试：

```bash
CODEX_EXEC_PATH=/absolute/path/to/codex \
  pnpm --filter @openai/codex-sdk test -- \
  --runInBand tests/mcpConformance.test.ts
```
