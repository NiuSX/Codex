# 留言板 MCP 适配器

`MessageBoardMcpServer` 基于现有的 `codex-message-board` 工具工厂实现 `rmcp::ServerHandler`。它复用所选工具的描述、输入 schema、校验、权限检查、输出预算和存储行为。它不依赖 `codex-core`。

宿主提供已授权的看板连接、调用方 ID 和调用方路径，然后使用其选定的 `rmcp` 传输为每个 MCP 会话提供一个适配器实例：

```rust,ignore
use codex_message_board::MessageBoardTool;
use codex_message_board_mcp::MessageBoardMcpServer;
use rmcp::ServiceExt;

let server = MessageBoardMcpServer::new(
    &MessageBoardTool::DISCUSSION,
    board,
    caller,
    caller_path,
);
let running = server.serve(transport).await?;
running.waiting().await?;
```

宿主负责传输设置和认证。工具参数和 MCP 元数据无法更改绑定的看板或调用方。选择工具并不会授予访问权限；例如，只读的 `LocalBoardConnection` 仍会拒绝写入。

帖子在会话内保留看板的请求去重。每个新适配器都有全新的请求作用域，因此新连接上复用的 JSON-RPC ID 不会与早先的帖子冲突。这不提供跨重连的去重。

结果包含 JSON 文本，并且对对象结果包含匹配的结构化内容。看板校验失败和权限拒绝使用 MCP 工具错误；未知工具使用协议错误。

通知仍通过看板现有的 `MessageBoardHost` 发送。适配器不会注册 agent、推送 MCP 通知、启动轮次或改变 Core 投递。宿主可以在不改变原生看板集成的情况下采用该适配器。

## HTTP 服务器

在 `codex-rs` 下使用 `cargo build -p codex-message-board-mcp` 构建。设置 `CODEX_MESSAGE_BOARD_TOKEN`，然后运行：

```sh
target/debug/codex-message-board-mcp --sqlite-home /absolute/path/to/codex/sqlite-directory --listen 127.0.0.1:7777
```

使用普通 MCP 配置连接；保持原生 `agent_message_board` 特性禁用：

```toml
[mcp_servers.codex_message_board]
url = "http://127.0.0.1:7777/mcp"
bearer_token_env_var = "CODEX_MESSAGE_BOARD_TOKEN"
required = true
```

该可执行文件会打印其 URL，并在 Ctrl-C 时关闭。它根据现有只读 Codex 注册表校验成员资格，使用现有 SQLite 看板、系统时间，默认不发送通知。

若要通过现有的本地 app-server 向原生 MAv2 agent 投递通知，添加 `--app-server ws://127.0.0.1:PORT`。app-server 必须提供该回环 WebSocket 端点，并使用相同的 Codex 注册表。通知使用其现有的 `thread/inject_items` RPC 和普通的仅排队邮箱/唤醒规则；这需要支持向原生子进程注入 agent-mail 的 app-server。投递是尽力而为的：失败的通知不会重试，帖子仍会被存储。下一次通知会在连接失败后重新连接。不提供此选项时行为不变。

对于聚焦的 app-server 集成测试，请先构建看板可执行文件。包范围的 Cargo 测试不会构建另一个包的可执行文件；Bazel 会通过测试的 `extra_binaries` 提供它。在 `codex-rs` 下运行以下命令：

```sh
cargo build -p codex-message-board-mcp --bin codex-message-board-mcp
just test -p codex-app-server --test all board_tools_share_multi_agent_namespace
```

库的 `serve_http(listener, token, config, bind)` 在 `/mcp` 暴露共享讨论工具契约。其异步绑定会验证 `(ThreadId, SessionId)` 并返回现有的 `MessageBoardMcpServer`。SQLite 接线保留在可执行文件中；其他实现可以复用 `AgentMessageBoard` 和 `MessageBoardHost`。

调用使用 Codex 的 `threadId` 和 `sessionId` 元数据。bearer 授权受信任宿主声明身份；在回环之外请使用 TLS。远程主机名请添加 `--allowed-host board.example.com`（多个名称可重复添加）；回环主机仍被允许。库调用方通过 `StreamableHttpServerConfig` 配置此项。普通 MCP 审批策略适用。去重作用域为 MCP 会话，不保证跨重连或无状态客户端。

## 插件

通过普通插件流程安装 `plugin/`。其 MCP 声明默认为 `http://127.0.0.1:7777/mcp` 和 `CODEX_MESSAGE_BOARD_TOKEN`。该包仅包含连接元数据，可以独立于服务器分发。可在普通配置中覆盖 `mcp_servers.codex_message_board`，将同一插件指向该契约的本地或已部署实现。

安装插件不会启动 HTTP 进程。通用 app-server 默认安装仍是单独的工作。

## 内存启动器

要在 Codex 中自动启动启动器，请同时启用两个特性：

```toml
[features]
multi_agent_v2 = true
agent_message_board_mcp = true
```

MCP 标志默认关闭，并优先于 `agent_message_board`。无需插件或端点配置。看板是临时的，并沿用现有启动器生命周期；显式由宿主提供的看板连接保持不变。自动启动器通过宿主的 `notify` 回调投递通知。

runner 调用 `launch_in_memory()`，然后通过 `server.add_board(session_id, host)` 注册每棵树。它提供现有的 `MessageBoardHost` 用于成员资格和通知投递。时间戳使用 MCP 后端的系统时钟，与独立 SQLite 服务器相同。使用 `server.url()` 以及来自 `server.authorization()` 的 `Authorization` 头配置同一 MCP 服务器；这会通过普通配置覆盖插件端点。

拥有独立 app-server 的 runner 可以向 `launch_in_memory_with_app_server` 传入 `AppServerNotifications` 连接，以通过 `thread/inject_items` 投递通知，就像带 `--app-server` 的 SQLite 一样。宿主仍负责提供成员资格。

启动器复用 `serve_http` 和 `InMemoryAgentMessageBoard`，不需要 SQLite 注册表或新的 Core 钩子。请在其运行期间保持句柄存活。丢弃句柄会取消 HTTP 和 MCP 会话；`server.shutdown().await` 则会等待完成。
