# README2：后端化改造记录

日期：2026-12-03

本文档记录将原 Codex CLI/TUI 前端移除，并改造成独立 HTTP + SSE 后端服务的变更。

---

## 1. 改造目标

- 删除 CLI、TUI、exec 等前端相关内容。
- 保留 `app-server`、`core`、`exec-server` 等后端能力。
- 新增独立后端服务 `codex-http-server`。
- 对外提供 RESTful HTTP 接口。
- 通过 SSE 提供流式事件推送。

---

## 2. 总体架构

改造后：

```text
浏览器 / Web 前端 / 其他 HTTP 客户端
        |
        | HTTP + SSE
        v
codex-http-server
        |
        | InProcessAppServerClient
        v
app-server
        |
        v
core Agent Runtime
        |
        +--> 模型 API
        +--> 工具调用
        +--> exec-server / 沙箱
```

其中：

- `codex-http-server` 负责 HTTP/SSE 协议转换。
- `app-server` 负责会话、turn、通知等控制面。
- `core` 负责 Agent 推理循环。
- `exec-server` 负责命令执行与沙箱能力。
- 不再包含 CLI/TUI/exec 前端进程。

---

## 3. 删除内容

已删除以下前端相关目录：

```text
codex-rs/cli
codex-rs/tui
codex-rs/exec
codex-rs/exec-server-cli
codex-cli
```

这些目录主要包含：

- `codex` CLI 主入口
- 终端 TUI 界面
- 非交互 `codex exec` 前端
- `exec-server-cli`
- npm 启动器和 CLI 打包脚本

同时清理了 workspace 与构建入口中的引用。

---

## 4. 修改的构建与配置文件

### `codex-rs/Cargo.toml`

- 从 workspace `members` 中移除：
  - `cli`
  - `tui`
  - `exec`
  - `exec-server-cli`
- 新增 workspace 成员：
  - `http-server`
- 移除前端 crate 的 workspace dependency。
- 新增 workspace dependency：
  - `codex-http-server = { path = "http-server" }`

### `codex-rs/BUILD.bazel`

- 移除 CLI 发布包。
- 移除 `e2e-benchmarks` 测试套件。
- 将运行时发布包中的 CLI 二进制替换为：
  - `//codex-rs/http-server:release_files`

### 其他 `BUILD.bazel`

移除了对已删除 CLI 二进制的依赖：

```text
codex-rs/app-server/BUILD.bazel
codex-rs/core/BUILD.bazel
codex-rs/rmcp-client/BUILD.bazel
codex-rs/codex-mcp/BUILD.bazel
codex-rs/ext/multi-env-copy-file/BUILD.bazel
codex-rs/exec-server/BUILD.bazel
```

### `justfile`

删除 CLI/TUI 相关命令：

```text
codex
exec
tui-with-exec-server
assemble-codex-package
app-server-test-client
bazel-codex
build-for-release
log
bench-e2e
bench-e2e-smoke
```

新增后端启动命令：

```bash
just backend
```

等价于：

```bash
cargo run -p codex-http-server
```

### `pnpm-workspace.yaml`

移除：

```yaml
- codex-cli
```

---

## 5. 新增后端服务

新增目录：

```text
codex-rs/http-server/
  Cargo.toml
  BUILD.bazel
  src/main.rs
```

### 启动方式

```bash
cd codex-rs
cargo run -p codex-http-server -- --bind 127.0.0.1:8787
```

或：

```bash
just backend
```

### 启动参数

```text
--bind <addr>       监听地址，默认 127.0.0.1:8787
--codex-home <path> 指定 CODEX_HOME
--cwd <path>        新会话默认工作目录
--model <model>     默认模型
```

### 环境变量

```text
CODEX_HTTP_BIND
CODEX_HOME
```

---

## 6. HTTP API

### 健康检查

```http
GET /healthz
```

响应：

```json
{
  "status": "ok"
}
```

---

### 创建会话

```http
POST /v1/threads
Content-Type: application/json
```

请求体：

```json
{
  "model": "gpt-5.1-codex",
  "cwd": "E:/workspace/project",
  "ephemeral": false,
  "approvalPolicy": "never"
}
```

响应：

```http
201 Created
Location: /v1/threads/{thread_id}
```

---

### 查询会话

```http
GET /v1/threads/{thread_id}
```

可选参数：

```text
include_turns=true
```

示例：

```http
GET /v1/threads/{thread_id}?include_turns=true
```

---

### 删除会话

```http
DELETE /v1/threads/{thread_id}
```

响应：

```http
204 No Content
```

---

### 发送用户消息

```http
POST /v1/threads/{thread_id}/turns
Content-Type: application/json
```

最简单的文本输入：

```json
{
  "input": "帮我分析这个项目的启动流程"
}
```

也支持结构化输入：

```json
{
  "input": [
    {
      "type": "text",
      "text": "帮我分析这个项目的启动流程"
    }
  ]
}
```

也兼容：

```json
{
  "text": "帮我分析这个项目的启动流程"
}
```

响应：

```http
202 Accepted
Location: /v1/threads/{thread_id}/events
```

响应体：

```json
{
  "threadId": "thread_xxx",
  "turnId": "turn_xxx",
  "turn": {},
  "eventsUrl": "/v1/threads/thread_xxx/events"
}
```

---

### 中断 turn

```http
POST /v1/threads/{thread_id}/turns/{turn_id}/interrupt
```

响应：

```http
204 No Content
```

---

## 7. SSE 接口

### 订阅指定会话

```http
GET /v1/threads/{thread_id}/events
Accept: text/event-stream
```

### 订阅所有会话

```http
GET /v1/events
Accept: text/event-stream
```

SSE 事件格式：

```text
event: turn/started
data: {"method":"turn/started","threadId":"thread_xxx","params":{...}}

event: item/started
data: {"method":"item/started","threadId":"thread_xxx","params":{...}}

event: item/agentMessage/delta
data: {"method":"item/agentMessage/delta","threadId":"thread_xxx","params":{"delta":"..."}}

event: turn/completed
data: {"method":"turn/completed","threadId":"thread_xxx","params":{...}}
```

说明：

- SSE 的 `event` 使用 app-server 原始 notification method。
- SSE 的 `data` 包含：
  - `method`
  - `threadId`（如果事件与线程相关）
  - `params`
- 服务端每 15 秒发送 keep-alive。
- 如果客户端消费过慢，会收到 `transport/lagged` 事件。

---

## 8. 内部实现说明

### 嵌入 app-server

`codex-http-server` 使用：

```rust
InProcessAppServerClient::start(...)
```

直接在当前进程内启动 `app-server`，不依赖外部 WebSocket 或 stdio 服务。

### HTTP 到 RPC 的映射

| HTTP API | app-server RPC |
|---|---|
| `POST /v1/threads` | `thread/start` |
| `GET /v1/threads/{id}` | `thread/read` |
| `DELETE /v1/threads/{id}` | `thread/delete` |
| `POST /v1/threads/{id}/turns` | `turn/start` |
| `POST /v1/threads/{id}/turns/{turn_id}/interrupt` | `turn/interrupt` |

### 事件分发

- `app-server` notification 写入 `tokio::sync::broadcast`。
- 每个 SSE 连接创建独立 `BroadcastStream`。
- 指定会话的 SSE 按 `threadId` 过滤。
- 全局 SSE 不过滤。

### 审批处理

当前 HTTP 服务默认：

```text
approvalPolicy = never
```

如果后端仍然发起审批或 elicitation 请求，服务会自动 reject，并返回：

```text
approval and elicitation requests are not supported by this HTTP server
```

这样可以避免 HTTP 客户端没有审批界面时卡住。

---

## 9. CORS

已加入简单 CORS 支持，方便浏览器前端直接调用：

```text
Access-Control-Allow-Origin: *
Access-Control-Allow-Methods: GET, POST, DELETE, OPTIONS
Access-Control-Allow-Headers: content-type, authorization
Access-Control-Expose-Headers: location
Access-Control-Max-Age: 86400
```

注意：生产环境建议将 `*` 改为明确的允许来源。

---

## 10. 当前限制

1. 当前服务没有鉴权机制。
   - 生产环境建议增加 API Key、OAuth 或反向代理鉴权。

2. CORS 当前使用通配符 `*`。
   - 生产环境应限制来源。

3. 审批请求暂不支持。
   - 目前自动 reject。
   - 如果需要人工审批，需要新增审批 HTTP 接口，并修改 approval policy。

4. 暂未提供会话列表接口。
   - 目前支持创建、查询、删除单个会话。

5. 暂未提供 turn 资源查询接口。
   - 当前通过 SSE 获取 turn 过程事件。

6. 历史发布/安装脚本可能仍引用旧 `codex-cli`。
   - 例如 `scripts/` 下的 npm 打包和安装脚本。
   - 本次改造未清理这些历史脚本。

---

## 11. 验证情况

已执行：

```bash
git diff --check
```

结果：通过。

当前开发环境没有安装 `cargo` / `rustup`，因此未执行实际编译。

建议在具备 Rust 工具链的环境中执行：

```bash
cd codex-rs
cargo check -p codex-http-server
cargo build -p codex-http-server
```

第一次构建会自动更新 `Cargo.lock`。如果 CI 使用 `--locked`，需要先更新并提交 `Cargo.lock`。

---

## 12. 建议的下一步

1. 增加认证与鉴权。
2. 增加 `GET /v1/threads` 会话列表接口。
3. 增加 `GET /v1/threads/{id}/turns/{turn_id}` turn 查询接口。
4. 增加审批相关 HTTP 接口。
5. 增加请求限流与并发控制。
6. 将 CORS 来源改为配置项。
7. 清理 `scripts/` 中残留的旧 CLI 打包/安装逻辑。
8. 补充 HTTP/SSE 集成测试。
