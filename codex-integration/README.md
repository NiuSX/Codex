# OpenAI Codex 代码解析 与 自有系统集成指南

> 版本基线：本仓库快照（`codex-rs` 工作区共 **176 个 crate**、约 6000 个 Rust 源文件，TypeScript/Python SDK 各一套）
> 阅读对象：想在自有系统中引入 Codex，让 Codex 具备"查数据 / 改配置 / 查设置 / 启停设备"能力的工程师
> 结论先行：**不要把"操控系统"写成给模型一段 shell 脚本。正确做法是把你的系统能力封装成 MCP 工具，Codex 只负责编排与决策；权限、审计、幂等在 MCP 服务端实现。**

---

## 0. 五分钟快速接入（TL;DR）

如果你只想尽快跑通，按这 5 步走，细节后面各章再补：

```bash
# 1) 装 Codex 并确认可用
npm install -g @openai/codex && codex --version && codex login

# 2) 拉起示例 MCP server（把「你的系统」包成工具）
pip install "mcp>=1.2"
python codex-integration/examples/mcp_server_ops.py --selftest     # 先自测业务逻辑

# 3) 注册进 Codex（写 ~/.codex/config.toml）
codex mcp add ops -- python D:/work/codex-integration/examples/mcp_server_ops.py --profile staging
codex mcp list

# 4) 放一份操作规约到项目根（模板：examples/AGENTS.md）
cp codex-integration/examples/AGENTS.md ./AGENTS.md

# 5) 分三级验证
codex exec "用 ops 工具查询所有 running 设备，表格输出"                  # 只读
codex exec "把 max_workers 从 8 改成 16，只给 diff 不要应用"            # 干跑
codex                                                                  # 写操作在 TUI 里做，看得见审批
```

三条铁律（后面会反复出现）：

1. **能力 MCP 化**：不写 `run_shell`，写 `device_stop(device_id)`。
2. **约束在 server 侧**：MCP 工具不受 Codex shell 沙箱约束，鉴权/白名单/幂等/审计必须在你自己的服务里。
3. **写操作永远 `prompt`**：只读 `approve`，写 `prompt`，危险的不暴露。

---

## 目录

1. [这个项目到底是什么](#1-这个项目到底是什么)
2. [仓库物理结构](#2-仓库物理结构)
3. [核心架构：三层与四条运行通道](#3-核心架构三层与四条运行通道)
4. [一次对话的完整生命周期](#4-一次对话的完整生命周期)
5. [关键子系统逐个拆解](#5-关键子系统逐个拆解)
6. [配置体系（config.toml 详解）](#6-配置体系configtoml-详解)
7. [安全模型：审批 / 沙箱 / 执行策略 / 信任](#7-安全模型审批--沙箱--执行策略--信任)
8. [集成路径选型：四条路怎么选](#8-集成路径选型四条路怎么选)
9. [实战：让 Codex 操控你的系统](#9-实战让-codex-操控你的系统)
10. [实战：把 Codex 嵌进自有系统（app-server）](#10-实战把-codex-嵌进自有系统app-server)
11. [实战：脚本化与非交互调用（codex exec / SDK）](#11-实战脚本化与非交互调用codex-exec--sdk)
12. [踩坑清单与生产化建议](#12-踩坑清单与生产化建议)
13. [附录：crate 索引与命令速查](#13-附录crate-索引与命令速查)

---

## 1. 这个项目到底是什么

**OpenAI Codex CLI**：一个跑在**本机**的编码 Agent（coding agent）。

- 它不是"云端代码助手"，而是一个**本地进程**：读你的仓库、执行命令、改文件、跑测试，然后把结果喂回模型继续迭代。
- 它不是"一个提示词套壳"，而是一个**完整的 Agent 运行时**：会话管理、上下文压缩、工具调用、审批流、沙箱、策略引擎、MCP 客户端、插件、记忆、遥测，全部在仓库里。
- 它同时是一个**可嵌入的引擎**：`core` 是引擎，`tui` / `exec` / `app-server` 是三种不同的"UI 外壳"。也就是说，**Codex 天生就是被别的程序驱动的**。

三种使用形态（同一个二进制）：

| 形态 | 命令 | 适用 |
|---|---|---|
| 交互式 TUI | `codex` | 人机结对，人在环审批 |
| 非交互 | `codex exec "..."` | CI、定时任务、脚本编排 |
| 服务端 | `codex app-server` | 自有系统 / IDE 插件 / 桌面端接入 |
| 桌面端 | `codex app` | macOS / Windows 桌面体验 |

> 许可：Apache-2.0，可商用、可改、可闭源分发（保留 NOTICE）。

### 1.1 技术栈事实

| 维度 | 事实 |
|---|---|
| 语言 | Rust 2024 edition（核心），TypeScript（SDK / npm 包），少量 Python（SDK） |
| 构建 | Cargo workspace 为主，同时提供 Bazel（`MODULE.bazel` / `defs.bzl`）与 Nix（`flake.nix`） |
| 异步 | tokio；进程内用 SQ/EQ（提交队列 / 事件队列）消息通道 |
| 协议 | 模型侧：OpenAI **Responses API**（`/v1/responses`，SSE 流式）；客户端侧：JSON-RPC 2.0（app-server）；工具侧：**MCP**（Model Context Protocol） |
| 沙箱 | macOS Seatbelt、Linux Landlock/seccomp（`linux-sandbox`）、Windows 专用沙箱（`windows-sandbox-rs`），另有容器/远程执行环境抽象 |
| 前端 | ratatui TUI |
| 持久化 | 会话 rollout（JSONL）+ SQLite 状态库 |

**一个必须提前知道的硬约束**：`WireApi` 枚举当前**只有 `Responses` 一种**（`codex-rs/model-provider-info/src/lib.rs`）。也就是说，自定义 `base_url` 的模型网关必须实现 **Responses API**，只有 Chat Completions 的网关需要加一层转换（仓库自带 `responses-api-proxy` crate 就是干这个的）。

---

## 2. 仓库物理结构

```
codex/
├── codex-rs/              # ★ 全部核心逻辑（Rust workspace，176 个 crate）
│   ├── core/              # Agent 引擎：会话、任务、轮次、工具编排、上下文
│   ├── protocol/          # 线协议与领域模型：Op / EventMsg / 权限 / 沙箱 / 审批
│   ├── tui/               # 交互式终端界面
│   ├── exec/              # 非交互模式（--json 输出 JSONL 事件流）
│   ├── app-server/        # ★ JSON-RPC 服务端（自有系统集成的正门）
│   ├── app-server-protocol/# 服务端协议定义（v1 / v2 方法表）
│   ├── tools/             # 工具抽象：定义、schema、执行器、动态工具、tool_search
│   ├── codex-mcp/         # MCP 客户端：连接管理、工具目录、OAuth、elicitation
│   ├── config/            # 分层配置加载、合并、校验、写回、requirements
│   ├── sandboxing/        # 沙箱策略抽象与跨平台实现选择
│   ├── linux-sandbox/     # Linux Landlock + seccomp
│   ├── windows-sandbox-rs/# Windows 沙箱
│   ├── execpolicy/ + execpolicy-rules/  # Starlark 执行策略引擎
│   ├── apply-patch/       # 结构化补丁应用（不是 sed，是带上下文的 patch）
│   ├── skills/            # Skills（SKILL.md）发现与注入
│   ├── hooks/             # 生命周期钩子（PreToolUse / Stop / SessionStart…）
│   ├── plugin*/ + ext/    # 插件体系与内置扩展（web-search、image-gen、memories…）
│   ├── memories/          # 长期记忆读写
│   ├── rollout/ history/ state/  # 会话历史、回放、SQLite 状态
│   ├── otel/ analytics/   # 可观测性
│   ├── cli/               # 子命令装配（codex / codex exec / codex mcp / codex app-server…）
│   └── vendor/            # 少量 vendored 依赖
├── sdk/
│   ├── typescript/        # @openai/codex-sdk（包装 codex exec）
│   └── python/            # openai-codex（同上）
├── codex-cli/             # npm 包包装器（下载/分发二进制）
├── docs/                  # 薄文档，正文指向 developers.openai.com
├── .github/ scripts/ tools/  # CI 与构建脚本
└── BUILD.bazel / MODULE.bazel / justfile  # 多构建系统
```

**读代码的推荐入口顺序**：

1. `codex-rs/cli/src/main.rs` — 看整个产品有哪些入口（子命令枚举就是能力清单）
2. `codex-rs/protocol/src/protocol.rs` — 看 `Op` / `EventMsg`，这是引擎的"接口契约"
3. `codex-rs/protocol/src/config_types.rs` — 看 `SandboxMode` / `AskForApproval` 等策略枚举
4. `codex-rs/core/src/` — 看 `codex.rs`(会话)、`tasks/`(任务)、`tools/`(工具路由)
5. `codex-rs/config/src/config_toml.rs` — 一份文件看全所有配置项
6. `codex-rs/app-server-protocol/src/protocol/common.rs` — 一份文件看全所有 RPC 方法

---

## 3. 核心架构：三层与四条运行通道

### 3.1 分层

```
┌──────────────────────────────────────────────────────────────┐
│ UI 外壳层                                                     │
│  tui/        exec/         app-server/        app(desktop)    │
│  人机交互     脚本/CI        JSON-RPC 服务      桌面壳          │
└───────────────┬──────────────────────────────────────────────┘
                │  SQ: Op（提交）        EQ: EventMsg（事件）
┌───────────────▼──────────────────────────────────────────────┐
│ Agent 引擎层  core/                                           │
│  Session ── Task ── Turn ── 上下文管理 ── 工具编排 ── 审批门    │
└───────┬───────────────┬───────────────────┬──────────────────┘
        │               │                   │
┌───────▼──────┐ ┌──────▼───────┐ ┌─────────▼──────────┐
│ 模型通道      │ │ 本地执行通道  │ │ 外部工具通道        │
│ Responses API│ │ shell/apply  │ │ MCP servers        │
│ (SSE 流式)    │ │ patch/沙箱   │ │ (stdio / HTTP)     │
└──────────────┘ └──────────────┘ └────────────────────┘
        ▲
┌───────┴──────────────────────────────────────────────────────┐
│ 支撑层：config 分层合并 / execpolicy 策略 / hooks / skills     │
│         rollout 历史 / state SQLite / otel / analytics        │
└──────────────────────────────────────────────────────────────┘
```

关键设计决策（读代码能确认的）：

- **引擎与 UI 解耦**：`core` 只吃 `Op`、只吐 `EventMsg`，不关心你长什么样。所以 VSCode 插件、桌面端、你自己的 Web 前端可以共用同一个引擎。
- **单任务串行**：一个 Session 同时最多一个 Task 在跑（`docs/protocol_v1.md` 明确写了）。要并行就开多个 session/thread。
- **事件驱动**：所有 UI 反馈都是事件流，天然适配流式渲染、断线重连、审计落库。

### 3.2 四条通道，各管一段

| 通道 | 代码位置 | 用途 | 你能拿它做什么 |
|---|---|---|---|
| **入站 UI 通道** | `tui/` `exec/` `app-server/` | 用户/程序如何驱动 Codex | 嵌入、自动化、UI 定制 |
| **模型通道** | `core/src/client*.rs` + `model-provider/` | 与 LLM 通信 | 换模型、换网关、私有化 |
| **本地执行通道** | `core/src/exec.rs` `apply-patch/` `sandboxing/` | 跑命令、改文件 | 受沙箱与审批约束 |
| **外部工具通道** | `codex-mcp/` `tools/` | 接入你的业务能力 | **★ 你要用的那条** |

---

## 4. 一次对话的完整生命周期

以"用户要求重启 3 号设备"为例（走 app-server）：

```
客户端                          app-server                  core(引擎)               模型              你的 MCP Server
  │                                │                          │                      │                     │
  ├─ initialize ──────────────────►│  能力协商、版本握手        │                      │                     │
  │◄──────── result ───────────────┤                          │                      │                     │
  ├─ thread/start ────────────────►│── 创建 Session ─────────►│                      │                     │
  │◄── thread/started (threadId) ──┤                          │── 建 MCP 连接 ───────────────────────────────►│
  ├─ turn/start {input} ──────────►│── Op::UserTurn ─────────►│                      │                     │
  │                                │                          ├─ 组装上下文(AGENTS.md/历史/工具表) ─────────►│
  │                                │                          ├─ POST /v1/responses ─►│                     │
  │◄── turn/started ───────────────┤                          │◄─ SSE: function_call ─┤                     │
  │                                │                          ├─ 工具路由：mcp__ops__device_start ─────────►│
  │◄── 审批请求(如需) ──────────────┤                          │◄─ 审批结果 ───────────┤                     │
  │── 审批通过 ───────────────────►│                          ├─ tools/call ────────────────────────────────►│
  │                                │                          │◄─ result ────────────────────────────────────┤
  │                                │                          ├─ 把结果回填对话，继续 ────────────────────────►│
  │◄── item/completed (agent msg) ─┤                          │◄─ 最终消息 ───────────┤                     │
  │◄── turn/completed ─────────────┤                          │                      │                     │
```

`docs/protocol_v1.md` 里把实体定义得非常清楚，直接沿用这套词汇沟通最省事：

- **Model**：模型服务（这里是 Responses API）
- **Session**：配置 + 状态的集合，由 `Op::ConfigureSession` 初始化
- **Task**：一次用户输入触发的完整工作，包含多个 Turn，同一 Session 内串行
- **Turn**：一次"请求模型 → 执行动作 → 回填结果"的循环；无输出则 Task 结束

---

## 5. 关键子系统逐个拆解

### 5.1 `core` — 引擎

职责：会话状态机、上下文组装（系统提示 + AGENTS.md + 历史 + 工具清单）、工具调用编排、审批门、自动压缩、错误重试。

值得注意的机制：

- **上下文自动压缩**：`model_auto_compact_token_limit` 触发 compact，压缩前后有 `PreCompact` / `PostCompact` 钩子。
- **统一执行工具**：`experimental_use_unified_exec_tool`，把 exec/PTY/后台进程统一成一个工具面（对新模型更省 token）。
- **工具搜索**：工具太多时不全量塞进提示词，改用 `tool_search` 按需检索（`tools/tool_search.rs`）。**这对你接入大量业务工具非常关键**，否则几十个工具会把上下文吃光。
- **Code Mode**：`code_mode*` 系列 crate，让模型写代码来批量调用工具，而不是一个个 function call。

### 5.2 `protocol` — 契约

`protocol.rs` 里的 `Op`（提交）与 `EventMsg`（事件）就是引擎的 API。核心几个：

| Op | 语义 |
|---|---|
| `Op::UserTurn` | 启动一轮，携带 cwd / model / sandbox / approval 等全量上下文 |
| `Op::Interrupt` | 打断当前轮 |
| `Op::ExecApproval` | 对命令执行请求批准/拒绝 |
| `Op::UserInputAnswer` | 回答 `request_user_input` 工具的提问 |

| EventMsg | 语义 |
|---|---|
| `AgentMessage` / `AgentMessageContentDelta` | 助手消息 / 流式增量 |
| `ExecApprovalRequest` | 请求批准执行命令 |
| `RequestUserInput` | 请求用户补充信息（可带选项） |
| `TurnStarted` / `TurnComplete` | 轮次边界，后者带 `response_id` 书签 |
| `Error` / `Warning` | 致命错误 / 非致命告警 |

`response_id` 是"可续接书签"，能用于 fork/续写线程——做长任务编排时很有用。

### 5.3 `tools` — 工具抽象层

统一了三种来源的工具：内置工具、MCP 工具、动态工具（运行时注入）。关键文件：

- `tool_definition.rs`：名称 / 描述 / 输入 schema / 输出 schema
- `tool_executor.rs`：执行与结果封装
- `mcp_tool.rs`：MCP 工具 → 内部工具定义的转换（**注意：会强制补 `properties` 字段，兼容不规范的 MCP server**）
- `tool_discovery.rs` / `tool_search.rs`：工具过多时的按需发现

MCP 工具的对外名称是 **`mcp__<server_name>__<tool_name>`**（`codex-mcp/src/mcp/mod.rs` 的 `MCP_TOOL_NAME_PREFIX` + `__` 分隔符）。写 execpolicy、写审计规则时用的就是这个全名。

### 5.4 `codex-mcp` — 外部能力接入（重点）

这是"让 Codex 操控你的系统"的技术核心。它实现了一个完整的 MCP **客户端**：

- **传输**：stdio（子进程）与 streamable HTTP（`--url`）两种
- **连接管理**：`connection_manager.rs` / `connection_pool.rs`，支持惰性启动与工具目录缓存（`tool_catalog_cache.rs`）
- **鉴权**：OAuth（含 DCR / CIMD 客户端注册）、Bearer Token、企业托管鉴权（EMA）
- **elicitation**：MCP server 反向向用户要信息/要授权
- **资源**：除工具外还支持 MCP resources（`mcpServer/resource/read`）

配置能力（每台 server 都能单独调）：

| 配置项 | 作用 |
|---|---|
| `enabled` | 关掉但不删除配置 |
| `required` | 启动失败即报错（配合 `startup_readiness` 可用缓存目录兜底） |
| `startup_timeout_sec` | 启动 + 首次列工具超时 |
| `tool_timeout_sec` | 单次工具调用超时 |
| `enabled_tools` / `disabled_tools` | 工具白名单 / 黑名单 |
| `default_tools_approval_mode` | 该 server 下工具的默认审批模式 |
| `[mcp_servers.x.tools.<tool>]` | 单工具级 `approval_mode` / `output_token_limit` |
| `env` / `env_vars` | 传环境变量（`env_vars` 支持从本地/远端环境取值） |
| `supports_parallel_tool_calls` | 声明该 server 的工具可并行 |

### 5.5 `config` — 分层配置

`config_toml.rs` 一个文件里有 **150+ 个配置项**。加载器（`config/src/loader/mod.rs`）的层级顺序（**后覆盖前**）：

```
package（随包默认）
  → admin（macOS 托管设备配置）
  → system（/etc/codex/config.toml 或 %ProgramData%\OpenAI\Codex\config.toml）
  → cloud（企业云端下发片段）
  → user（$CODEX_HOME/config.toml，默认 ~/.codex/config.toml）
  → profile（$CODEX_HOME/<name>.config.toml，-p 选中）
  → cwd（$PWD/config.toml）
  → tree（向上查找 ./.codex/config.toml）
  → repo（git 根目录/.codex/config.toml）
  → runtime（--config 覆盖、UI 里改的模型等）
```

**重要**：项目级（cwd / tree / repo）配置在项目**未被信任**时会被加载但**禁用**。这是防"clone 一个仓库就被偷家"的设计，落地时务必理解（见 7.4）。

另有独立的 `requirements.toml`（系统层 / 企业层），是**管理员强约束**，可以覆盖用户配置（例如强制 `allow_managed_hooks_only = true` 只允许受管钩子）。

### 5.6 `execpolicy` — 执行策略引擎

用 **Starlark** 写规则（`starlark_module` 定义 `prefix_rule` / `network_rule`），三档决策：`allow` / `prompt` / `forbidden`。

```python
# ops.rules
prefix_rule(pattern=["docker", "ps"], decision="allow")
prefix_rule(pattern=["systemctl", "restart"], decision="prompt")
prefix_rule(pattern=["rm", "-rf", "/"], decision="forbidden")
```

这层比"审批弹窗"更硬：它是**声明式白名单**，适合把"哪些命令永远不许跑"固化下来，而不是靠模型自觉。

### 5.7 `hooks` — 生命周期钩子

14 个事件点：`PreModelRequest`、`PostModelRequest`、`PreToolUse`、`PermissionRequest`、`PostToolUse`、`PreCompact`、`PostCompact`、`SessionStart`、`SessionEnd`、`UserPromptSubmit`、`SubagentStart`、`SubagentStop`、`Stop`、`Interrupt`。

钩子有**信任哈希机制**（`trusted_hash`）：内容一变就失效，防止"改一行钩子脚本就静默获得执行权"。生产环境里 `PreToolUse` 是做审计与二次拦截的最佳位置。

### 5.8 `skills` / `plugin` / `memories`

- **Skills**：`SKILL.md`（YAML frontmatter: `name` / `description`），放在 `~/.codex/skills/` 或项目 `.codex/skills/`。它是"给模型的操作手册"，按需加载，不占常驻上下文。
- **Plugin**：把 skills + MCP servers + 配置打包分发（有 marketplace、安装、校验、归档签名验证）。适合你把"内部运维助手"做成一个可分发的插件。
- **Memories**：跨会话的长期记忆读写（`memories/read` / `memories/write`），有版本与引用机制。

---

## 6. 配置体系（config.toml 详解）

位置：`$CODEX_HOME/config.toml`，`CODEX_HOME` 默认 `~/.codex`（Windows：`C:\Users\<you>\.codex`）。

### 6.1 最小可用骨架

```toml
# ---- 模型 ----
model = "gpt-5.1-codex-max"          # 具体可用值以 `codex debug models` 为准
model_reasoning_effort = "medium"     # minimal|low|medium|high|xhigh...
model_provider = "openai"             # 指向 [model_providers.*]

# ---- 安全基线 ----
approval_policy = "on-request"        # untrusted|on-request|on-failure|granular|never
sandbox_mode = "workspace-write"      # read-only|workspace-write|danger-full-access

[sandbox_workspace_write]
network_access = true                 # ★ 默认 false；要访问内网服务必须开
writable_roots = ["D:/work/extra"]

# ---- 指令注入 ----
project_doc_max_bytes = 32768         # AGENTS.md 读取上限
```

### 6.2 接入你自己的 MCP server（stdio，最常用）

```toml
[mcp_servers.ops]
command = "python"
args = ["-m", "my_ops_mcp", "--profile", "staging"]
cwd = "D:/work/ops-mcp"
env = { OPS_BASE_URL = "http://127.0.0.1:8080" }   # 非敏感值直接写
env_vars = ["OPS_TOKEN"]                            # ★ 敏感值从父进程环境透传，不落盘
startup_timeout_sec = 20
tool_timeout_sec = 60
required = true
default_tools_approval_mode = "prompt"   # auto|prompt|writes|approve

# 单工具精细化：只读放开，写操作强制审批，危险操作直接不暴露
[mcp_servers.ops.tools.query_metrics]
approval_mode = "approve"
output_token_limit = 4000

[mcp_servers.ops.tools.apply_config]
approval_mode = "prompt"
```

> `enabled_tools = [...]` 白名单比 `disabled_tools` 黑名单更安全——**默认拒绝**永远优于默认放行。

### 6.3 HTTP 型 MCP server

```toml
[mcp_servers.ops_http]
url = "https://ops.internal.example.com/mcp"
bearer_token_env_var = "OPS_MCP_TOKEN"
http_headers = { X-Tenant = "acme" }
```

OAuth 型则先 `codex mcp login ops_http`，凭证进 keyring / 凭证库。

### 6.4 用 profile 隔离环境（强烈建议）

`~/.codex/staging.config.toml`：

```toml
approval_policy = "on-request"
sandbox_mode = "workspace-write"

[mcp_servers.ops]
command = "python"
args = ["-m", "my_ops_mcp", "--profile", "staging"]
```

`~/.codex/prod.config.toml`：

```toml
approval_policy = "untrusted"       # 生产：任何命令都要批
sandbox_mode = "read-only"          # 生产：只读

[mcp_servers.ops]
command = "python"
args = ["-m", "my_ops_mcp", "--profile", "prod"]
default_tools_approval_mode = "prompt"

[mcp_servers.ops.tools.device_stop]
approval_mode = "prompt"
```

调用：`codex -p prod "查一下 3 号设备的当前状态"`。

### 6.5 自定义模型网关（私有化部署）

```toml
[model_providers.corp]
name = "Corp Gateway"
base_url = "https://llm.corp.example.com/v1"
env_key = "CORP_LLM_API_KEY"
wire_api = "responses"              # 目前仅支持 responses
```

约束：网关必须提供 `/v1/responses` 语义（流式 SSE、`response.completed`、`function_call` 项）。只有 Chat Completions 的网关需前置 `responses-api-proxy` 或自研适配层。

### 6.6 本地模型

`codex --oss --local-provider ollama -m qwen2.5-coder:32b`。本地模型适合"数据不出内网"的探查类任务，但复杂多步工具编排成功率明显低于前沿模型，**生产写操作不要交给小模型**。

---

## 7. 安全模型：审批 / 沙箱 / 执行策略 / 信任

Codex 的安全是**四层叠加**，任何一层都不能单独当作安全边界：

```
① 审批策略 (approval_policy)      —— 什么时候问人
② 沙箱     (sandbox_mode)         —— 问了也批了，能碰什么
③ 执行策略 (execpolicy)           —— 声明式硬白名单
④ 信任     (project trust / hook trust / requirements)
```

### 7.1 审批策略取值

| 值 | 行为 | 适用 |
|---|---|---|
| `untrusted` | 除策略显式允许外，一律要批 | 生产、陌生仓库 |
| `on-request`（默认） | 模型自己判断何时请示 | 日常开发 |
| `on-failure` | 别名，映射到 `on-request` | 兼容旧配置 |
| `granular` | 逐类开关（沙箱升级、规则触发、skill 脚本、MCP elicitation 等） | 精细化治理 |
| `never` | 从不请示，失败直接回给模型 | **仅限外部已隔离环境** |

### 7.2 沙箱模式取值

| 值 | 文件 | 网络 | 说明 |
|---|---|---|---|
| `read-only`（默认） | 只读 | 默认禁 | 探查、审计 |
| `workspace-write` | 工作区可写 + `writable_roots` | 默认禁，`network_access=true` 开 | 日常开发 |
| `danger-full-access` | 全盘 | 开 | **必须**有外部隔离（容器/VM） |

平台实现：macOS Seatbelt、Linux Landlock+seccomp、Windows 专用沙箱服务。

### 7.3 关于 MCP 工具的一个关键事实

**MCP 工具调用不在 Codex 的 shell 沙箱里执行。** Codex 只是启动/连接 MCP server 并转发 `tools/call`；真正的动作发生在 **MCP server 进程**中，其权限 = 该进程的权限。

推论：

- 你把"重启设备"做成 MCP 工具，`sandbox_mode = "read-only"` **不会**阻止它执行。
- 因此 **MCP server 内部必须自己做鉴权、白名单、幂等、审计**。这是本指南最重要的一条。
- 审批层（`approval_mode = "prompt"`）仍然生效，是拦在工具调用之前的唯一人工闸门。

### 7.4 项目信任（Project Trust）

首次在某个目录运行，Codex 会要求确认信任该项目。未信任时：

- 项目级 `.codex/config.toml` 被加载但**禁用**
- 项目内 MCP server 不会被启动（防止仓库里塞一个恶意 MCP 配置）

`--trust` 可在非交互场景显式信任（持久化）。**CI 里要显式处理，否则你的项目级配置静默失效**。

### 7.5 企业强约束：requirements.toml

系统层 `/etc/codex/requirements.toml`（Windows `%ProgramData%\OpenAI\Codex\requirements.toml`）可下发不可被用户覆盖的策略：允许的模型/provider、MCP 白名单、审批下限、`allow_managed_hooks_only` 等。多租户/合规场景应该用它而不是"发一份 config.toml 让大家自己遵守"。

---

## 8. 集成路径选型：四条路怎么选

| 路径 | 入口 | 你能控制什么 | 适合 |
|---|---|---|---|
| **A. MCP 工具化** | `[mcp_servers.*]` | 给 Codex 增加业务能力 | ★ 让 Codex 操作你的系统（**首选**） |
| **B. app-server** | `codex app-server` + JSON-RPC | 完整会话控制、流式事件、审批回调、运行时改配置 | 把 Codex 嵌进自有产品/平台 |
| **C. exec / SDK** | `codex exec` / `@openai/codex-sdk` | 一次性任务、结构化输出、批量 | CI、定时巡检、报表 |
| **D. 插件/技能** | `.codex/skills/`、plugin | 打包"方法论 + 工具 + 配置" | 团队内分发标准运维助手 |

**组合拳（推荐给"操控自有系统"这个诉求）**：

```
A（MCP 提供能力） + D（Skills 提供操作手册） + C 或 B（驱动方式）
```

具体地：

- 能力层：一个（或按域拆成几个）MCP server，暴露 `query_*` / `get_*` / `set_*` / `device_*`
- 知识层：`.codex/skills/ops-runbook/SKILL.md` 告诉模型"先查再用、变更前 diff、变更后验证"
- 约束层：`config.toml` 的 approval mode + `execpolicy` + server 内部白名单
- 驱动层：人在场用 TUI，无人值守用 `exec --json`，产品化用 `app-server`

---

## 9. 实战：让 Codex 操控你的系统

### 9.1 需求 → 工具设计

你的四类诉求，映射成工具时要遵守"**一个工具一件事、动词清晰、幂等优先**"：

| 诉求 | 工具（示例名） | 类型 | 审批模式 | 关键设计点 |
|---|---|---|---|---|
| 查询数据 | `query_metrics`、`query_events`、`query_devices` | 只读 | `approve`（免打扰） | 强制 `limit`/时间窗；禁止任意 SQL 直传；返回结构化 + 摘要 |
| 查询设置 | `get_config`、`list_settings`、`explain_setting` | 只读 | `approve` | 必须返回"默认值 vs 当前值 vs 生效来源"，否则模型会瞎猜 |
| 修改配置 | `preview_config_change`、`apply_config`、`rollback_config` | 写 | `prompt` | **干跑 + diff + 版本号 + 回滚**；带 `expected_version` 做乐观锁 |
| 启停设备 | `device_start`、`device_stop`、`device_status` | 写（危险） | `prompt` 或 `approve`+策略 | 白名单设备 ID；幂等；异步任务返回 `operation_id`；限流；审计 |

**反面教材**（务必避免）：

- `run_shell(command)` —— 等于把整个系统交给模型，审批弹窗也救不了你
- `execute_sql(sql)` —— 注入与误删风险；应改为受限的语义化查询
- `set_config(key, value)` 不带校验 —— 模型幻觉一个 key 就把系统配崩

### 9.2 推荐架构

```
                    ┌─────────────────────────────────────┐
   人 / 你的系统 ───►│  Codex（core 引擎）                  │
                    │  ├─ AGENTS.md / SKILL.md 操作规约     │
                    │  ├─ approval 门（写操作必须人工确认）  │
                    │  └─ MCP client                      │
                    └──────────────┬──────────────────────┘
                                   │ tools/call (stdio 或 HTTPS)
                    ┌──────────────▼──────────────────────┐
                    │  你的 MCP Server（★ 权限与审计都在这里）│
                    │  ├─ 输入校验 / 设备白名单 / 参数边界     │
                    │  ├─ 身份透传（谁在操作，租户是谁）       │
                    │  ├─ 幂等键 + 乐观锁 + 限流             │
                    │  ├─ 审计日志（who/what/before/after）  │
                    │  └─ 下游适配：REST / gRPC / MQ / SSH   │
                    └──────────────┬──────────────────────┘
                                   ▼
                        你的真实系统（API / DB / 设备网关）
```

**核心原则：模型是"提出意图的人"，MCP server 是"有权限的执行者"。** 所有强制约束都在 server 端，模型说什么都不能突破。

### 9.3 手把手：40 分钟跑通

#### Step 1 · 确认 Codex 可用

```bash
codex --version
codex doctor                 # 诊断安装/配置/鉴权/运行时
codex login                  # 或设置 OPENAI_API_KEY
codex exec "用一句话说明当前目录是什么项目"   # 冒烟测试
```

#### Step 2 · 写一个最小 MCP server

仓库里给了可直接跑的示例：`codex-integration/examples/mcp_server_ops.py`（依赖 `pip install mcp`）。
它暴露 4 个工具，正好对应你的四类诉求：

```
query_devices(filter)          -> 只读：设备列表/状态
get_config(key)                -> 只读：配置项（含默认值/当前值/来源）
preview_config_change(key, v)  -> 只读：干跑，返回 diff
apply_config(key, v, expected_version) -> 写：乐观锁 + 审计
device_start(device_id) / device_stop(device_id) -> 写：幂等 + operation_id
```

本地自测：

```bash
python codex-integration/examples/mcp_server_ops.py --selftest
```

#### Step 3 · 注册到 Codex

```bash
codex mcp add ops -- python D:/work/codex-integration/examples/mcp_server_ops.py --profile staging
codex mcp list
codex mcp get ops --json
```

或直接编辑 `~/.codex/config.toml`（等同效果，推荐用文件管理以便评审）：

```toml
[mcp_servers.ops]
command = "python"
args = ["D:/work/codex-integration/examples/mcp_server_ops.py", "--profile", "staging"]
tool_timeout_sec = 60
required = true

[mcp_servers.ops.tools.query_devices]
approval_mode = "approve"
[mcp_servers.ops.tools.get_config]
approval_mode = "approve"
[mcp_servers.ops.tools.preview_config_change]
approval_mode = "approve"
[mcp_servers.ops.tools.apply_config]
approval_mode = "prompt"
[mcp_servers.ops.tools.device_start]
approval_mode = "prompt"
[mcp_servers.ops.tools.device_stop]
approval_mode = "prompt"
```

#### Step 4 · 给模型一份操作手册

在项目根放 `AGENTS.md`（模板见 `codex-integration/examples/AGENTS.md`）。这是**投入产出比最高的一步**：它决定了模型会不会"先查后改""改前给 diff""危险操作先确认"。

```bash
codex exec "列出 ops 工具，说明各自用途与风险等级"   # 验证工具注入成功
```

#### Step 5 · 逐级验证

```bash
# 只读链路
codex exec "用 ops 工具查询所有处于 running 的设备，用表格输出"

# 干跑链路
codex exec "把 max_workers 从 8 改成 16，只给我 diff，不要应用"

# 写链路（TUI 里做，能看审批弹窗）
codex
> 把 staging 的 max_workers 改成 16，确认无风险后应用，然后读回验证
```

#### Step 6 · 收口

- 把 `preview_*` 类工具默认放行、`apply_*` / `device_*` 强制 `prompt`
- 用 `enabled_tools` 白名单，杜绝"未来新增的工具意外暴露"
- 加 `hooks`（`PreToolUse`）做审计埋点，或直接依赖 server 端审计
- 生产环境用独立 profile：`sandbox_mode = "read-only"` + 只开必要的写工具

### 9.4 MCP server 的 12 条实现要求（生产级）

1. **不要暴露通用 shell/SQL**，只暴露语义化动作
2. **每个写工具都要幂等键**（`idempotency_key` 或业务键），重试不产生副作用
3. **配置类写操作必须带版本号**（`expected_version`），冲突就失败而不是覆盖
4. **干跑与执行分离**（`preview_*` / `apply_*`），并让预览返回真实 diff
5. **设备启停返回 `operation_id`**，状态查询单独一个工具，避免模型阻塞等待
6. **设备 ID 走白名单/正则校验**，拒绝 `../`、通配、批量通配
7. **限流 + 熔断**：单会话每分钟最大写操作数；连续失败自动熔断
8. **审计必写**：who（会话/线程 ID + 终端用户）、what（工具+参数，脱敏）、before/after、结果、耗时
9. **错误信息要"可纠正"**：不要返回 `500`，返回"参数 X 越界（允许 1..64）"
10. **输出要省 token**：默认 `limit=20`，长列表给摘要 + 分页游标，必要时用 `output_token_limit` 兜底
11. **工具描述写清"何时该用/不该用"**，这是提升模型选对工具最便宜的优化
12. **只读工具标注只读**（MCP tool annotations），配合 `writes` 审批模式可自动区分读写

### 9.5 用 Skills 固化运维套路

`.codex/skills/ops-runbook/SKILL.md`：

```markdown
---
name: ops-runbook
description: 设备与配置变更的标准流程。任何 apply_config / device_stop 操作前必须使用。
---

# 运维 Runbook

## 变更前
1. 调用 `query_devices` 确认目标设备在线且非生产（profile=prod 时直接拒绝并说明原因）
2. 调用 `get_config` 读取当前值，记录「当前值 / 默认值 / 来源」
3. 调用 `preview_config_change` 拿到 diff，用代码块展示给用户

## 变更
4. 只有在用户明确回复「确认」后才调用 `apply_config`
5. 携带 `expected_version`；冲突则重新读取并重做预览

## 变更后
6. 调用 `get_config` 读回验证
7. 输出：变更摘要 / diff / 验证结果 / 回滚命令
```

Skill 的价值：**把"人是怎么做事的"变成模型每次都遵守的流程**，比在 AGENTS.md 里写一大段散文更稳（按需加载，不占常驻上下文）。

---

## 10. 实战：把 Codex 嵌进自有系统（app-server）

`codex app-server` 是一个 **JSON-RPC 2.0 服务**，是官方 IDE 插件/桌面端使用的同一条通道。

### 10.1 启动

```bash
codex app-server                            # stdio（默认）
codex app-server --listen ws://127.0.0.1:8080   # WebSocket
codex app-server --listen unix:///tmp/codex.sock
```

协议定义在 `codex-rs/app-server-protocol/src/protocol/common.rs`，方法名是 `namespace/action` 风格，**v2 是当前主线**。

### 10.2 核心方法速查（节选）

| 分类 | 方法 |
|---|---|
| 握手 | `initialize`、`server/diagnostics` |
| 线程 | `thread/start`、`thread/resume`、`thread/fork`、`thread/list`、`thread/read`、`thread/archive`、`thread/delete`、`thread/name/set` |
| 轮次 | `turn/start`、`turn/steer`、`turn/interrupt`、`turn/settings/update` |
| 配置 | `config/read`、`config/value/write`、`config/batchWrite`、`configRequirements/read` |
| 模型 | `model/list`、`modelProvider/list`、`modelProvider/config/write`、`modelProvider/default/set` |
| MCP | `mcpServerStatus/list`、`mcpServer/tool/call`、`mcpServer/oauth/login`、`config/mcpServer/reload` |
| 审批/交互 | `item/commandExecution/requestApproval`、`item/fileChange/requestApproval`、`item/tool/requestUserInput`、`item/permissions/requestApproval` |
| 文件 | `fs/readFile`、`fs/writeFile`、`fs/readDirectory`、`fs/watch` |
| 其他 | `skills/list`、`hooks/list`、`review/start`、`command/exec`、`process/spawn` |

**注意方向**：`item/*/requestApproval` 与 `item/tool/requestUserInput` 是 **server → client 的请求**（要你的前端回一个 result）。这是把审批弹窗做进你自家 UI 的关键。

### 10.3 最小可用会话（伪代码，Python 完整版见 `examples/app_server_client.py`）

```jsonc
// 1) 握手
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{
   "clientInfo":{"name":"my-console","title":"My Ops Console","version":"0.1.0"},
   "capabilities":{"experimentalApi":true}
}}
// 2) 起线程（可在此锁定 sandbox / approval / 工作目录）
{"jsonrpc":"2.0","id":2,"method":"thread/start","params":{
   "cwd":"D:/work/ops-mcp",
   "sandbox":"read-only",
   "approvalPolicy":"on-request",
   "config":{"mcp_servers":{"ops":{"enabled":true}}}
}}
// ← thread/started 返回 threadId
// 3) 发一轮
{"jsonrpc":"2.0","id":3,"method":"turn/start","params":{
   "threadId":"<id>",
   "input":[{"type":"text","text":"查询所有 running 设备并汇总"}]
}}
```

之后持续消费通知：`turn/started`、`item/started`、`item/completed`、`turn/completed`，以及需要你回应的 `item/commandExecution/requestApproval`。

### 10.4 运行时改配置（比改文件安全）

不需要重启、不用手写 TOML：

- `config/read`：读有效配置（`includeLayers: true` 能看到每一层的来源，排查"为什么我的配置没生效"神器）
- `config/value/write`：写单个键，支持 `merge_strategy` 与 `expected_version`
- `config/batchWrite`：原子批量写，`reload_user_config: true` 可**热加载**到已加载的线程（会话静态项如模型/推理档位不热更）
- `mcpServerStatus/list` + `config/mcpServer/reload`：看 MCP 状态、改完配置重连

这就是"让 Codex 查设置/改配置"的**第二种实现方式**——不写 MCP 工具，直接用协议改 Codex 自己的配置。二者别混：改 **Codex 的**配置用 RPC，改 **你的系统的**配置用 MCP 工具。

---

## 11. 实战：脚本化与非交互调用（codex exec / SDK）

### 11.1 `codex exec` 关键参数

```bash
codex exec "巡检所有设备，输出异常项" \
  --json \                          # stdout 输出 JSONL 事件流
  -C D:/work/ops \                  # 工作目录
  --sandbox read-only \             # 沙箱
  --skip-git-repo-check \           # 非 git 目录也能跑
  -o result.md \                    # 最后一条消息写入文件
  --output-schema schema.json       # ★ 强制结构化输出
```

其它有用的：`--ephemeral`（不落盘会话）、`--ignore-user-config`（不读用户配置，纯受控）、`--ignore-rules`、`--add-dir`、`--trust`、`--approve-for-me`（自动审查式放行）、`--dangerously-bypass-approvals-and-sandbox`（**仅限外部已隔离**）。

子命令：`codex exec resume <id|--last>`、`codex exec fork <id>`、`codex exec review`。

### 11.2 JSONL 事件流

```jsonc
{"type":"thread.started","thread_id":"..."}
{"type":"turn.started"}
{"type":"item.started","item":{"type":"mcp_tool_call", ...}}
{"type":"item.completed","item":{"type":"agent_message","text":"..."}}
{"type":"turn.completed","usage":{"input_tokens":1234,"output_tokens":567,...}}
```

`item` 类型涵盖：`agent_message`、`reasoning`、`command_execution`、`file_change`、`mcp_tool_call`、`web_search`、`todo_list`、`error`。**这就是天然的审计流**，直接落库即可。

### 11.3 结构化输出（做系统集成最实用）

`schema.json`：

```json
{
  "type": "object",
  "properties": {
    "healthy": { "type": "boolean" },
    "abnormal": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "device_id": { "type": "string" },
          "reason": { "type": "string" },
          "severity": { "type": "string", "enum": ["low","medium","high"] }
        },
        "required": ["device_id","reason","severity"],
        "additionalProperties": false
      }
    }
  },
  "required": ["healthy","abnormal"],
  "additionalProperties": false
}
```

```bash
codex exec "巡检设备" --output-schema schema.json --json | jq -r 'select(.type=="item.completed") | .item.text' | jq .
```

**建议**：凡是"给程序消费"的输出，一律用 `--output-schema`，别让下游解析自然语言。

### 11.4 SDK

```ts
import { Codex } from "@openai/codex-sdk";

const codex = new Codex({
  config: {
    mcp_servers: { ops: { command: "python", args: ["mcp_server_ops.py"] } },
  },
});

const thread = codex.startThread({
  workingDirectory: "D:/work/ops",
  sandboxMode: "read-only",
  approvalPolicy: "on-request",
});

const turn = await thread.run("查询所有 running 设备");
console.log(turn.finalResponse, turn.usage);
```

- `runStreamed()` 返回事件异步迭代器，适合边跑边推给前端
- `resumeThread(id)` 续接历史线程（会话持久化在 `~/.codex/sessions`）
- SDK 本质是**包装 `codex exec` 子进程**，不是常驻服务；要低延迟、多并发的产品化形态，用 app-server

---

## 12. 踩坑清单与生产化建议

### 12.1 高频坑

| 现象 | 原因 | 处理 |
|---|---|---|
| 项目里的 `.codex/config.toml` 不生效 | 项目未信任，项目层被禁用 | 首次交互确认信任，或 `--trust` |
| MCP server 起不来但没报错 | `required=false` 时启动失败被降级 | 设 `required = true` + 调大 `startup_timeout_sec` |
| 工具明明配了却调不到 | 名字是 `mcp__<server>__<tool>`；或 `enabled_tools` 白名单漏了 | `mcpServerStatus/list` 核对 |
| 访问内网服务超时 | `workspace-write` 默认禁网 | `[sandbox_workspace_write] network_access = true`（注意：**只对 shell 沙箱有效，MCP 不受此限**） |
| 无头环境卡住 | 审批请求没人应答 | 用 `approval_policy="never"` + 只读工具，或接 app-server 自行应答审批 |
| 工具一多模型就"失忆" | 工具 schema 吃掉上下文 | 开 `tool_search` 按需发现；给工具写短描述；`output_token_limit` |
| Windows 上沙箱报错 | Windows 沙箱需初始化 | `codex sandbox` / `windowsSandbox/setupStart`，或改用容器 |
| 自定义网关报 schema 错 | 网关只有 Chat Completions | 必须实现 Responses API；加 `responses-api-proxy` |
| 配置改了不生效 | 层级被更高优先级覆盖 | `config/read --includeLayers` 看来源 |

### 12.2 生产化建议

1. **能力最小化**：只暴露必要的工具；`enabled_tools` 白名单，宁少不多。
2. **写操作强制人工**：`approval_mode="prompt"`，配合 app-server 把审批接到你自己的 OA/IM。
3. **生产环境只读**：生产排查用 `sandbox_mode="read-only"` + 只读工具；写操作走独立的 staging 流程。
4. **审计双层**：MCP server 端记业务审计（who/what/before/after），`exec --json` 或 app-server 事件流记 Agent 审计（决策链）。
5. **凭证不进提示词**：token 走 `env` / `env_vars` / keyring，绝不写进 AGENTS.md 或配置明文。
6. **版本锁定**：`config.toml`、MCP server 代码、Skill 都进 Git；用 `expected_version` 防并发改坏。
7. **先小范围灰度**：先给 SRE 用只读场景，稳定后再开写工具。
8. **观测**：开 `otel` 接你的 tracing；会话 rollout 可回放复盘。
9. **合约化工具**：工具输入输出 schema 视为对外 API，改字段要版本化（`v1_*` / `v2_*` 并存一段）。
10. **别把 Codex 当"安全执行器"**：它的沙箱是给"跑代码"设计的，你的**业务权限**必须在业务侧实现。

---

## 13. 附录：crate 索引与命令速查

### 13.1 你最可能改到的 crate

| crate | 作用 | 何时需要改 |
|---|---|---|
| `core` | 引擎 | 改上下文/工具路由/循环逻辑 |
| `protocol` | Op/EventMsg | 加自定义事件 |
| `app-server` | JSON-RPC 服务 | 加自定义 RPC、改审批流 |
| `app-server-protocol` | 协议定义（v1/v2） | 加方法/字段（需同步 TS 导出） |
| `tools` | 工具抽象 | 加内置工具、改 schema 处理 |
| `codex-mcp` | MCP 客户端 | 改连接/鉴权/工具目录 |
| `config` | 配置 | 加配置项、改合并规则 |
| `exec` | 非交互 | 改 JSONL 事件、加参数 |
| `tui` | 终端 UI | 改交互体验 |
| `execpolicy` / `execpolicy-rules` | 策略 | 加策略语法 |
| `sandboxing` / `linux-sandbox` / `windows-sandbox-rs` | 沙箱 | 定制隔离 |
| `skills` / `hooks` | 技能与钩子 | 定制注入与拦截 |
| `cli` | 子命令装配 | 加命令 |

### 13.2 命令速查

```bash
# 基础
codex                                   # 交互 TUI
codex "帮我看下这个报错"                  # 带初始提示进 TUI
codex exec "..."                        # 非交互
codex resume --last                     # 续上一次会话
codex fork <id>                         # 分叉会话
codex apply                             # 应用最近一次 diff 到工作区

# 认证
codex login / codex logout / codex login status

# MCP 管理
codex mcp list [--json]
codex mcp get <name> [--json]
codex mcp add <name> -- <cmd> [args...]      # stdio
codex mcp add <name> --url <https://...>     # streamable HTTP
codex mcp remove <name>
codex mcp login <name> / codex mcp logout <name>

# 服务与诊断
codex app-server [--listen ws://127.0.0.1:8080]
codex doctor                            # 安装/配置/鉴权/运行时体检
codex features                          # 特性开关
codex debug models                      # 看可用模型目录
codex sandbox <cmd>                     # 在 Codex 沙箱里跑命令（调试沙箱用）
codex plugin                            # 插件管理
codex execpolicy check                  # 校验执行策略规则
```

### 13.3 交付物清单

本指南配套的可运行示例（同目录）：

```
codex-integration/
├── README.md                       # 本文件
└── examples/
    ├── mcp_server_ops.py           # 可直接运行的最小 MCP server（查数据/查配置/改配置/启停设备）
    ├── config.toml                 # 完整配置样例（含审批精细化与环境隔离）
    ├── AGENTS.md                   # 操作规约模板
    ├── ops.rules                   # execpolicy 规则样例
    └── app_server_client.py        # app-server JSON-RPC 客户端（含审批回调）
```

---

## 一句话总结

Codex 的价值不在"会写代码"，而在**它是一套可编程、可约束、可审计的 Agent 运行时**。
把它接入自有系统的正确姿势是：**能力 MCP 化 → 约束 server 侧 → 流程 Skill 化 → 驱动协议化（app-server / exec）**。
模型负责判断"该做什么"，你的服务负责决定"能做什么、做完记什么账"。
