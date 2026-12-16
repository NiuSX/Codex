# codex-app-server-client

供对话式 CLI 界面共享的进程内 app-server 客户端：

- `codex-exec`
- `codex-tui`

## 目的

本 crate 统一管理进程内 `codex-app-server` 运行时的启动和生命周期，使 CLI 客户端无需重复实现：

- app-server 引导和 initialize 握手
- 内存中的请求/事件传输接线
- 围绕调用方提供的启动身份进行生命周期编排
- 优雅关闭行为

## 启动身份

调用方在启动 facade 时需显式传入 app-server 的 `SessionSource` 和 initialize 的 `client_info.name`。

这样可以让线程元数据（例如 `thread/list` 和 `thread/read` 中的）与来源运行时保持一致，而无需将 TUI/exec 特定策略固化进共享客户端层。

## 传输模型

进程内路径使用类型化通道：

- 客户端 -> 服务端：`ClientRequest` / `ClientNotification`
- 服务端 -> 客户端：`InProcessServerEvent`
  - `ServerRequest`
  - `ServerNotification`
  - `LegacyNotification`

在外部传输边界（stdio/websocket）仍使用 JSON 序列化，但进程内热路径是类型化的。

类型化请求在内部仍然通过 JSON-RPC result 信封接收 app-server 响应。这是有意为之：进程内路径旨在移除进程边界的同时保留 app-server 语义，而不是引入第二套响应契约。

## 引导行为

客户端 facade 启动的是已初始化的进程内运行时，但线程引导仍遵循正常的 app-server 流程：

- 调用方发送 `thread/start` 或 `thread/resume`
- app-server 返回即时的类型化响应
- 更丰富的会话元数据可能稍后作为 `SessionConfigured` 旧版事件到达

因此，TUI 和 exec 等界面可能需要一个短暂的引导阶段，用于协调启动响应数据与后续事件。

## 背压与关闭

- 命令队列和嵌入的运行时保持有界，默认使用 `DEFAULT_IN_PROCESS_CHANNEL_CAPACITY`。
- facade 的本地消费者事件队列无界并保留通知顺序。这样在调用方等待请求时，worker 仍可继续排空有界的运行时，避免未读通知阻塞其响应。
- `shutdown()` 执行有界的优雅关闭，超时后则中止。
