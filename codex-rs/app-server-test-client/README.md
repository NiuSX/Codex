# App Server 测试客户端

运行并访问 `codex app-server` 的快速入门。

## 快速开始

在 `<reporoot>/codex-rs` 下运行。

```bash
# 1) 构建 debug 版 codex 二进制
cargo build -p codex-cli --bin codex

# 2) 在后台启动 websocket app-server
cargo run -p codex-app-server-test-client -- \
  --codex-bin ./target/debug/codex \
  serve --listen ws://127.0.0.1:4222 --kill

# 3) 调用 app-server（默认 ws://127.0.0.1:4222）
cargo run -p codex-app-server-test-client -- model-list
```

`send-message` 和 `send-message-v2` 会以交互方式处理 `request_user_input` 服务器请求。当 Codex 提问时，选择一个编号选项（或在提供时输入 `o` 进行自由文本回答），客户端会发送响应并继续流式处理同一轮次。

## 测试 Codex 托管的 Amazon Bedrock 登录

`test-login --amazon-bedrock` 初始化实验性 app-server API，发送带 Amazon Bedrock API 密钥的 `account/login/start` 请求，并等待 `account/login/completed` 和 `account/updated` 通知。登录会替换当前主凭据并设置 `model_provider = "amazon-bedrock"`，因此测试时请使用隔离的 `CODEX_HOME`。

```bash
export CODEX_HOME="$(mktemp -d)"
printf 'cli_auth_credentials_store = "file"\n' > "$CODEX_HOME/config.toml"

cargo build -p codex-cli --bin codex
cargo run -p codex-app-server-test-client -- \
  --codex-bin ./target/debug/codex \
  test-login \
  --amazon-bedrock \
  --api-key "<BEDROCK_API_KEY>" \
  --region us-west-2
```

测试客户端会在其出站请求日志中脱敏 `apiKey`。登录后，使用相同 `CODEX_HOME` 启动新的 Codex 进程，验证它使用已持久化的托管凭据。

## 测试登出

`test-logout` 初始化 app-server，发送 `account/logout` 请求，并等待随之而来的 `account/updated` 通知。它使用当前活跃的 `CODEX_HOME`，因此测试凭据清理时请指向隔离目录。

```bash
cargo run -p codex-app-server-test-client -- \
  --codex-bin ./target/debug/codex \
  test-logout
```

## 测试插件分析

`plugin-analytics-smoke` 命令通过单个 app-server 连接演练 `plugin/installed`、插件启用/禁用配置写入以及结构化插件提及。分析事件被捕获到本地 JSONL 文件，不会发送到分析后端。模型轮次使用回环 Responses API 服务器。

所选插件必须已经安装并在远程启用，且当前 Codex profile 必须已认证。在全新的本地缓存上，命令会在已安装远程 bundle 完成同步期间重试临时轮次。

```bash
# 构建 debug 版 Codex 二进制；release 构建中分析捕获不可用。
cargo build -p codex-cli --bin codex

cargo run -p codex-app-server-test-client -- \
  --codex-bin ./target/debug/codex \
  plugin-analytics-smoke \
  --plugin-id linear@openai-curated-remote
```

使用 `--capture-file /tmp/plugin-analytics.jsonl` 选择输出路径。命令会校验一个 `codex_plugin_disabled`、`codex_plugin_enabled` 和 `codex_plugin_used` 事件，包含预期的本地和远程插件身份及能力元数据。每个事件在 `plugin_id` 中包含本地 ID，在 `remote_plugin_id` 中包含后端 ID。启用和禁用事件来自对临时配置的成功写入；命令不会修改远程启用状态。它会打印事件并保留 JSONL 文件供检查。它不会安装或卸载插件，也不会修改 profile 的持久化配置。

### 测试远程安装和卸载分析

`plugin-analytics-mutation-smoke` 是手动调用的实时烟雾测试。它会联系配置的远程插件 API，并临时更改活跃账户的已安装插件状态。它不会由 `cargo test`、`just test` 或 CI 运行。

请选择一个对活跃账户可用且当前未安装的远程插件。如果插件已经安装，命令会拒绝运行；否则它会安装插件、校验 `codex_plugin_installed`、卸载插件、校验 `codex_plugin_uninstalled`，并验证已恢复原始未安装状态。

变更事件在 `plugin_id` 中包含本地 Codex ID，在 `remote_plugin_id` 中包含后端 ID。

`--remote-plugin-id` 接受后端 ID（例如 `plugins~Plugin_...`），而不是本地 `<plugin>@<marketplace>` ID。

```bash
cargo run -p codex-app-server-test-client -- \
  --codex-bin ./target/debug/codex \
  plugin-analytics-mutation-smoke \
  --remote-plugin-id <REMOTE_PLUGIN_ID> \
  --confirm-account-mutation \
  --capture-file /tmp/plugin-mutation-analytics.jsonl
```

分析事件使用正常的队列、归约、批处理和序列化路径，但 debug 捕获目标会抑制分析网络投递。命令会打印以下最终状态之一：

- `PASS`：安装和卸载事件已验证，且插件已卸载。
- `FAIL-CLEAN`：验证失败，但已恢复原始未安装状态。
- `FAIL-LOCAL-CACHE`：后端已卸载，但本地清理报告错误。
- `FAIL-DIRTY`：清理失败，插件仍显示为已安装。
- `FAIL-UNKNOWN`：命令无法验证最终安装状态。

对于脏或不确定的结果，请使用以下命令重试清理：

```bash
cargo run -p codex-app-server-test-client -- \
  --codex-bin ./target/debug/codex \
  plugin-remote-uninstall \
  --remote-plugin-id <REMOTE_PLUGIN_ID> \
  --confirm-account-mutation
```

清理不需要分析捕获或 debug 版 Codex 二进制。当烟雾测试使用全局 `--config` 覆盖时，其打印的恢复命令会保留这些覆盖，以便清理针对同一后端和账户。

## 观察原始入站流量

初始化连接，然后打印每个入站 JSON-RPC 消息，直到使用 `Ctrl+C` 停止：

```bash
cargo run -p codex-app-server-test-client -- watch
```

## 测试线程重新加入行为

使用上述命令构建并启动 app server。app-server 日志写入 `/tmp/codex-app-server-test-client/app-server.log`

### 1) 获取线程 ID

至少创建一个线程，然后列出线程：

```bash
cargo run -p codex-app-server-test-client -- send-message-v2 "seed thread for rejoin test"
cargo run -p codex-app-server-test-client -- thread-list --limit 5
```

从 `thread-list` 输出中复制一个线程 ID。

### 2) 在轮次进行中重新加入（两个终端）

终端 A：

```bash
cargo run --bin codex-app-server-test-client -- \
  resume-message-v2 <THREAD_ID> "respond with thorough docs on the rust core"
```

终端 B（在终端 A 仍在流式输出时）：

```bash
cargo run --bin codex-app-server-test-client -- thread-resume <THREAD_ID>
```
