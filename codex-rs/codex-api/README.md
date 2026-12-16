# codex-api

构建在 `codex-client` 通用传输层之上的 Codex/OpenAI API 类型化客户端。

- 提供 Responses 及相关 Codex API 的请求/响应模型和请求构建器。
- 负责 provider 配置（base URL、请求头、查询参数）、认证头注入、重试调优和流空闲设置。
- 将 SSE 流解析为 `ResponseEvent`/`ResponseStream`，包括速率限制快照和特定 API 的错误映射。
- 作为 `codex-core` 消费的传输层；认证刷新和业务逻辑由更高层处理。

## 核心接口

本 crate 的公共接口有意保持小而统一：

- **Responses 端点**

  - 输入：
    - `ResponsesApiRequest` 表示请求体（`model`、`input`、`tools`、`parallel_tool_calls`、推理/文本控制）。
    - `ResponsesOptions` 表示传输/请求头相关选项（`conversation_id`、`session_source`、`extra_headers`、`compression`、`turn_state`）。
  - 输出：由 `ResponseEvent` 组成的 `ResponseStream`（两者均从 `common` 重新导出）。

- **Memory summarize 端点**
  - 输入：`MemorySummarizeInput`（重新导出为 `codex_api::MemorySummarizeInput`）：
    - `model: String`。
    - `raw_memories: Vec<RawMemory>`（为兼容线上格式序列化为 `traces`）。
      - `RawMemory` 包含 `id`、`metadata.source_path` 以及规范化后的 `items`。
    - `reasoning: Option<Reasoning>`。
  - 输出：`Vec<MemorySummarizeOutput>`。
  - `MemoriesClient::summarize_input(&MemorySummarizeInput, extra_headers)` 封装了 JSON 编码、重试和遥测接线。

所有 HTTP 细节（URL、请求头、重试/退避策略、SSE 帧格式）都封装在 `codex-api` 和 `codex-client` 中。调用方使用协议类型构造提示词/输入，并处理 `ResponseEvent` 或其他端点特定响应值的类型化流。
