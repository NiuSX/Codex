# codex-exec-server

`codex-exec-server` 是为 `codex exec-server` 和独立 `codex-exec-server` 可执行文件提供支持的库，是一个通过 `codex-utils-pty` 启动和控制子进程的小型 JSON-RPC 服务器。

它提供：

- CLI 入口：`codex exec-server` 和 `codex-exec-server`
- Rust 客户端：`ExecServerClient`
- 一个包含共享请求/响应类型的小型协议模块

本 crate 拥有传输、协议以及文件系统/进程处理器。`codex-exec-server-cli` crate 在两个可执行文件之间共享启动逻辑。两者都使用 `codex-arg0` 进行隐藏的文件系统、进程和平台沙箱分发。独立可执行文件接受相同的执行器参数和 `-c` 配置覆盖，包括 `--listen stdio`。使用 `cargo build -p codex-exec-server-cli --bin codex-exec-server` 构建它。
规范包将其放在入口点旁边的 `bin/` 中，平台沙箱资源放在 `codex-resources/` 中。

## 命令元数据

启动时会在初始子进程环境中将 `metadata.threadId` 暴露为 `CODEX_THREAD_ID`，将 `metadata.toolCallId` 暴露为 `CODEX_TOOL_CALL_ID`。`exec_command` 提供发起调用的执行调用 ID，后续输入不改变它。Code-mode 使用嵌套执行调用 ID，而不是外层 cell ID。

这些保留标签会覆盖继承值、策略设置、overlay 和缓存快照。存在 metadata 时会清除省略的字段；metadata 缺失时保留仅线程上下文并取消设置调用 ID。快照捕获和校验辅助函数保留可用的线程上下文，但省略调用 ID；新捕获的快照不包含这两个 ID 导出。
调用 ID 原样复制，包括空值；包含 NUL 的 ID 会被省略。平台进程环境大小限制适用。

标签支持关联，而非授权。Shell 启动、命令及其后代可以更改或移除它们；消费方必须处理缺失或不可用的标签。这些保证需要更新后的执行器：较旧的执行器可能忽略 metadata 或恢复陈旧的快照值。

## 传输

服务器在线上使用 exec 专用的 `codex-exec-server-protocol` 消息信封。

CLI 入口支持：

- `ws://IP:PORT`（默认）
- `--remote URL --environment-id ID [--name NAME]`
- `forward --connect ws://HOST:PORT --remote URL --environment-id ID`

## 认证

直接 WebSocket 监听器支持 app-server 的可选认证标志，包括 `--ws-auth capability-token --ws-token-sha256 HEX`、token 文件和签名 bearer token；客户端在每个连接上发送 `Authorization: Bearer TOKEN`。
远程访问请使用受保护的传输或 TLS 代理；认证在连接时检查，这些标志不适用于 stdio、远程注册或转发。

App-server 客户端可以通过 `environment/add.authBearerToken` 或在 `environments.toml` URL 条目中的 `auth_bearer_token` 提供原始 token；省略则保留未认证行为。
Token 要求 `wss://` 或回环目标，在诊断中脱敏，并在重连时复用而不自动刷新。

## 远程连接

远程模式将本地 exec-server 注册到环境注册表，然后作为该环境重新连接到服务提供的 rendezvous websocket。若要在不依赖 Codex 登录的情况下提供注册凭据，请传入 `--registration-bearer-stdin`，并向执行器 stdin 写入一行以换行结尾的 bearer。Exec-server 读取一次，并要求 HTTPS 注册表 URL 或 HTTP 回环地址。对于轮换凭据，请使用 `--executor-credential-stdin`。本地配置和插件仍来自常规 Codex home。
远程通信使用 Noise relay 契约；注册表和 harness 必须支持它。
转发模式使用相同的注册和 Noise relay，但为每个已认证的 harness 流打开到目标 exec-server 的独立 WebSocket 连接。完整的消息载荷在两个方向原样传递；转发器不解析 RPC、不初始化会话，也不执行请求。
目标拥有会话 ID、进程和会话恢复。任一侧断开都会关闭其对端并重置远程流。随后现有 harness 重连流程可以恢复保留的目标会话。
转发器不回放请求或持久化执行状态，因此恢复能力受目标会话和进程输出保留的限制。
它使用标准 Codex ChatGPT 登录状态；当远程注册需要认证时，请先运行 `codex login`。在 `CODEX_ACCESS_TOKEN` 中收到 Agent Identity JWT 的容器化调用方可以通过 `--use-agent-identity-auth` 选择该认证路径；Codex 随后注册 Agent 任务，并在注册请求上发送派生的 AgentAssertion header。

另外，API 用户也可以使用 `CODEX_API_KEY`；Codex 会将其作为 bearer token 在注册请求上发送。例如：

```sh
CODEX_API_KEY="$OPENAI_API_KEY" \
codex exec-server \
  --remote ... \
  --environment-id "$ENVIRONMENT_ID"
```

AWS 托管的注册表可以针对注册请求和执行器 WebSocket 握手使用 SigV4。通过执行器参数而非 `config.toml` 设置选择传输和认证：

```sh
codex exec-server \
  --remote https://example.com \
  --environment-id "$ENVIRONMENT_ID" \
  --remote-transport direct \
  --aws-sigv4 \
  --aws-profile development \
  --aws-region us-west-2 \
  --aws-service bedrock-mantle
```

Noise 仍是默认传输。Direct 需要 `--aws-sigv4`，它与 `--use-agent-identity-auth` 冲突且不支持 Noise。AWS 选项需要 `--aws-sigv4`；Direct 转发仍不受支持。省略 `--aws-profile` 或 `--aws-region` 时使用 AWS SDK 默认凭据和区域链。签名服务默认为 `execute-api`。
Direct 模式通过 AWS 拥有的 `/cloud/environment/{environment_id}/direct/register` 端点注册 `direct_jsonrpc_v1`，并在已认证 WebSocket 上承载纯 exec-server JSON-RPC。现有 Codex Noise 注册端点保持不变。生产部署必须使用 TLS（`https`/`wss`）。

Direct 注册 URL 必须在断连和临时连接失败期间保持可复用。执行器仅在 WebSocket 握手返回 `409 Conflict` 时刷新注册。握手 `408`、`429` 和 `5xx` 响应会使用当前注册退避重试；其他 `4xx` 响应会停止执行器。签发单次使用连接 URL 的后端必须适配此契约。如果初始注册或注册刷新失败，执行器返回错误而不重试注册，与 Noise 一致。

线上帧格式：

- 本地 websocket：每条 websocket 消息一个 JSON-RPC 消息
- 直接远程 websocket：每条 websocket 消息一个 JSON-RPC 消息
- Noise 远程 websocket：承载加密载荷的二进制 protobuf relay 帧

## 远程 Relay 消息格式

在远程模式下，harness 和环境通过 rendezvous 使用 `codex.exec_server.relay.v1.RelayMessageFrame` 通信；提交的 schema 位于 `src/proto/codex.exec_server.relay.v1.proto`。relay 帧携带流身份以及端点拥有的可靠性元数据：

```text
version
stream_id
traceparent       // 被追踪请求首帧上可选的 W3C parent
tracestate        // 与 traceparent 配对的可选 W3C 供应商状态
body              // handshake | data | ack_frame | resume | reset | heartbeat
ack               // 已收到的最高连续对端段 seq
ack_bits          // ack 之后对端段 seq 的位集
seq               // 仅 data：段序列号
segment_index     // 仅 data：消息内从 0 开始的索引
segment_count     // 仅 data：消息中的段数量
payload           // handshake 字节或加密数据记录
next_seq          // 仅 resume：下一个发送方 seq
reason            // 仅 reset：重置原因
```

`stream_id` 标识环境 websocket 上的一个虚拟 harness/环境 JSON-RPC 会话。harness 生成 UUIDv4 `stream_id`；环境按 `stream_id` 解复用帧，并为每个流运行独立的 `ConnectionProcessor`。

使用段级序列号实现可靠性：

```text
seq = 0, 1, 2, 3, ...
```

使用连续段序列范围来标识并拼接分段应用消息：

```text
message_start_seq = seq - segment_index
segment_index = 0
segment_count = 1
```

`message_start_seq` 由接收方推导，不在线上发送。对于未拆分消息，`message_start_seq == seq`、`segment_index == 0` 且 `segment_count == 1`。

使用累积 `ack` 加固定大小 `ack_bits`，而不是可变 ack 范围：

```text
ack = 最高连续已接收段 seq
ack_bits 中的位 i 确认 seq = ack + 1 + i
```

在每个出站帧上冗余发送 `ack` 和 `ack_bits`。Ack 本身不再被 ack。Ack、重试、重复抑制、分段和重组是端点的责任；rendezvous 只按 `stream_id` 路由 relay 帧。

## 生命周期

每个连接遵循以下顺序：

1. 发送 `initialize`。
2. 等待 `initialize` 响应。
3. 发送 `initialized`。
4. 调用进程或文件系统 RPC。

请求默认按顺序运行。传入 `--concurrent-requests <COUNT>` 可启用并发处理。

如果服务器收到除 `initialized` 之外的任何通知，会使用请求 id `-1` 回复错误。

如果 websocket 连接关闭，服务器会终止该客户端连接剩余的所有受管理进程。

## API

### `initialize`

初始握手请求。

请求参数：

```json
{
  "clientName": "my-client"
}
```

响应：

```json
{
  "sessionId": "00000000-0000-4000-8000-000000000001",
  "environmentInfo": {
    "shell": { "name": "bash", "path": "/bin/bash" },
    "executorVersion": "1.2.3-alpha.4",
    "providerId": "sha256:fb4f62da3e84f6864dcec8ede7bc66f1c96ecaeaf55f8a786b85df994057c8ac",
    "cwd": "file:///workspace"
  }
}
```

`environmentInfo` 包含与 `environment/info` 返回相同的执行器元数据，因此客户端无需第二次请求即可使用。

`executorVersion` 是执行器的包发布版本，未知时为 `0.0.0`。

执行器在启动时使用 `codex_build_info::build_id(commit, target)` 缓存可选的 `providerId`，CI 也可以为显式构建目标调用该函数。这个不透明的兼容性键不包含包版本，也不需要 manifest。它标识标准构建配置，而不是确切的可执行文件字节。未打戳和旧版执行器可能省略它。

Rust 客户端在客户端生命周期内缓存此元数据，包括会话恢复。如果初始化时省略它，第一次元数据请求会获取并缓存 `environment/info`。

### `initialized`

客户端在成功收到 `initialize` 响应后发送的握手确认通知。

参数目前被忽略。发送任何其他通知方法都会被视为无效请求。

### `process/start`

启动一个新的受管理进程。

请求参数：

```json
{
  "processId": "proc-1",
  "argv": ["bash", "-lc", "printf 'hello\\n'"],
  "cwd": "file:///absolute/working/directory",
  "env": {
    "PATH": "/usr/bin:/bin"
  },
  "tty": true,
  "pipeStdin": false,
  "arg0": null
}
```

字段定义：

- `processId`：调用方为连接内此进程选择的稳定 id。
- `argv`：命令向量。必须非空。
- `cwd`：子进程工作目录的 `file:` URI。
- `env`：传递给子进程的环境变量。
- `tty`：为 `true` 时，启动 PTY 支持的交互式进程。
- `pipeStdin`：为 `true` 时，保持非 PTY stdin 可通过 `process/write` 写入。
- `arg0`：可选的 argv0 覆盖，转发给 `codex-utils-pty`。

响应：

```json
{
  "processId": "proc-1"
}
```

行为说明：

- 复用现有 `processId` 会被拒绝。
- PTY 支持的进程接受后续通过 `process/write` 写入。
- 非 PTY 进程拒绝写入，除非 `pipeStdin` 为 `true`。
- 输出通过 `process/output` 异步流式发送。
- 退出通过 `process/exited` 异步报告。

### `process/read`

读取受管理进程的缓冲输出和终端状态。

请求参数：

```json
{
  "processId": "proc-1",
  "afterSeq": null,
  "maxBytes": 65536,
  "waitMs": 1000
}
```

字段定义：

- `processId`：`process/start` 返回的受管理进程 id。
- `afterSeq`：可选的序列号游标；存在时只返回更新的块。
- `maxBytes`：可选的响应字节预算。
- `waitMs`：可选的长轮询超时，单位毫秒。

响应：

```json
{
  "chunks": [],
  "nextSeq": 1,
  "exited": false,
  "exitCode": null,
  "closed": false,
  "failure": null
}
```

### `process/write`

将原始字节写入运行中进程的 stdin。

请求参数：

```json
{
  "processId": "proc-1",
  "chunk": "aGVsbG8K"
}
```

`chunk` 是 base64 编码的原始字节。上例中为 `hello\n`。

响应：

```json
{
  "status": "accepted"
}
```

行为说明：

- 写入未知 `processId` 会被拒绝。
- 写入非 PTY 进程会被拒绝，除非它以 `pipeStdin` 启动。

### `process/terminate`

终止运行中的受管理进程。

请求参数：

```json
{
  "processId": "proc-1"
}
```

响应：

```json
{
  "running": true
}
```

如果进程已经未知或已移除，服务器响应：

```json
{
  "running": false
}
```

## 通知

### `process/output`

来自运行中进程的流式输出块。

参数：

```json
{
  "processId": "proc-1",
  "seq": 1,
  "stream": "stdout",
  "chunk": "aGVsbG8K"
}
```

字段：

- `processId`：进程标识符
- `seq`：逐进程输出序列号
- `stream`：`"stdout"`、`"stderr"` 或 `"pty"`
- `chunk`：base64 编码的输出字节

### `process/exited`

最终进程退出通知。

参数：

```json
{
  "processId": "proc-1",
  "seq": 2,
  "exitCode": 0,
  "sandboxDenied": false
}
```

`sandboxDenied` 让流式客户端无需发起最终 `process/read` 请求即可保留执行器侧的沙箱拒绝检测。当较旧服务器省略该字段时，客户端可通过 `process/read` 恢复它。

### `process/closed`

进程输出关闭且进程句柄已移除后发出的通知。

参数：

```json
{
  "processId": "proc-1",
  "seq": 3
}
```

## 文件系统 RPC

文件系统方法要求有效的 `file:` URI 字符串，并对无效或不可用路径返回 JSON-RPC 错误。原生绝对路径字符串会被拒绝；调用方必须在发送请求前将其转换为 `file:` URI：

- `fs/readFile`
- `fs/open`、`fs/readBlock`、`fs/writeBlock` 和 `fs/close`（文件句柄；读取还支持 `ExecutorFileSystem::read_file_stream`）
- `fs/writeFile`
- `fs/createDirectory`
- `fs/getMetadataBatch`（需要 `fsMetadataBatch`，按相同顺序为每个输入路径返回元数据或错误）
- `fs/getMetadata`
- `fs/canonicalize`
- `fs/readDirectory`
- `fs/remove`
- `fs/copy`

`fs/open.mode` 为 `read`（默认）或 `replace`（为写入而创建或截断）。可写句柄需要 `fileWriteStreaming`；`fs/writeBlock` 在显式 `offset` 处写入最多 1 MiB 的非空 base64 `chunk`。

基于路径的文件系统请求接受可选的 `sandbox` 对象。当 `sandbox` 包含 `ReadOnly` 或 `WorkspaceWrite` 策略时，操作会在从顶层 `codex` 可执行文件启动、并经共享沙箱转换路径准备的隐藏辅助进程中运行。辅助请求和响应通过 stdin/stdout 传递。

## 错误

服务器返回带有以下代码的 JSON-RPC 错误：

- `-32600`：无效请求
- `-32602`：无效参数
- `-32603`：内部错误

典型错误情况：

- 未知方法
- 格式错误的参数
- 空 `argv`
- 重复的 `processId`
- 写入未知进程
- 写入非 PTY 进程
- 沙箱拒绝的文件系统操作

## Rust 接口

本 crate 导出：

- `ExecServerClient`
- `ExecServerError`
- `ExecServerClientConnectOptions`
- `RemoteExecServerConnectArgs`
- 用于进程和文件系统 RPC 的协议请求/响应结构体
- `DEFAULT_LISTEN_URL` 和 `ExecServerListenUrlParseError`
- `ExecServerRuntimeOptions`
- 用于嵌入 websocket 服务器的 `run_main()`
- 用于嵌入远程注册模式的 `RemoteEnvironmentConfig` 和 `run_remote_environment()`

调用方必须向 `run_main()` 传入 `ExecServerRuntimeOptions` 和显式配置的 `HttpClientFactory`。顶层 `codex exec-server` 命令从 `codex` arg0 分发状态和启动标志构建运行时选项，并从有效的 Codex 配置解析其 HTTP 客户端 factory。
`RemoteEnvironmentConfig::new(...)` 同样接受远程注册模式应使用的认证 provider 和 HTTP 客户端 factory；CLI 在启动远程模式前从 Codex 认证状态构建认证 provider。

`--proxy-private-ips-via-upstream`（或 `CODEX_EXEC_SERVER_PROXY_PRIVATE_IPS_VIA_UPSTREAM=true`）允许经许可的私有 IP 目标使用继承的上游代理。如果没有有效的代理配置适用于该请求协议，路由回退到直连。这包括未设置、格式错误或不支持的代理设置。设置 `allow_upstream_proxy=false` 也会保持直连路由；回环始终保持本地。目标策略仍适用于所有路由。强制要求上游路由需要单独的失败关闭模式。选择上游代理后的连接失败会作为错误返回，不会直接重试。

### 透明 TCP

在受管理的 `requirements.toml` 中，在已经使用的网络策略表（`[permissions.network]`、`[network_proxy]` 或 `[experimental_network]`）中设置 `enabled = true` 和 `transparent_tcp = true`。请只使用一张表。必须启用受管理的 SOCKS5。

捕获默认关闭。通过配置请求时，控制器要求 Linux 执行器声明 `networkProxyTransparentTcp`。如果沙箱无法打开或配置 `/dev/net/tun`，启动会在命令运行前失败。若要在执行器启动时选择启用：

```sh
codex exec-server --linux-sandbox-transparent-tcp --tcp-upstream-proxy proxy:8088
```

执行器为不透明的 SOCKS 流量选择强制性的明文 HTTP CONNECT 下一跳。HTTP 客户端保留其现有代理配置。CONNECT 失败绝不会直接重试。
上游负责解析主机名；如果禁用本地绑定，或 IP 拒绝/审查规则要求本地解析，则拒绝命名隧道。私有 IP 字面量还需要 `--proxy-private-ips-via-upstream`；回环、链路本地以及上游自身会被拒绝。
上游必须对其拨号的地址执行策略。参见 [Linux 宿主要求](../linux-sandbox/README.md#transparent-tcp)。

## 会话示例

初始化：

```json
{"id":1,"method":"initialize","params":{"clientName":"example-client"}}
{"id":1,"result":{"sessionId":"00000000-0000-4000-8000-000000000001","environmentInfo":{"shell":{"name":"bash","path":"/bin/bash"},"cwd":"file:///tmp"}}}
{"method":"initialized","params":{}}
```

启动进程：

```json
{"id":2,"method":"process/start","params":{"processId":"proc-1","argv":["bash","-lc","printf 'ready\\n'; while IFS= read -r line; do printf 'echo:%s\\n' \"$line\"; done"],"cwd":"file:///tmp","env":{"PATH":"/usr/bin:/bin"},"tty":true,"pipeStdin":false,"arg0":null}}
{"id":2,"result":{"processId":"proc-1"}}
{"method":"process/output","params":{"processId":"proc-1","seq":1,"stream":"stdout","chunk":"cmVhZHkK"}}
```

向进程写入：

```json
{"id":3,"method":"process/write","params":{"processId":"proc-1","chunk":"aGVsbG8K"}}
{"id":3,"result":{"status":"accepted"}}
{"method":"process/output","params":{"processId":"proc-1","seq":2,"stream":"stdout","chunk":"ZWNobzpoZWxsbwo="}}
```

终止进程：

```json
{"id":4,"method":"process/terminate","params":{"processId":"proc-1"}}
{"id":4,"result":{"running":true}}
{"method":"process/exited","params":{"processId":"proc-1","seq":3,"exitCode":0,"sandboxDenied":false}}
{"method":"process/closed","params":{"processId":"proc-1","seq":4}}
```
