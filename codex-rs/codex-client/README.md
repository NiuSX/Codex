# codex-client

构建在 `codex-http-client` 之上的更高层请求策略，不感知任何 Codex/OpenAI API。

- 提供重试工具（`RetryPolicy`、`RetryOn`、`run_with_retry`、`backoff`），供调用方接入一元调用和流式调用。
- 提供 `sse_stream` 辅助函数，将字节流转换为原始 SSE `data:` 帧，支持空闲超时并向上暴露流错误。
- 定义供更高层客户端使用的请求遥测回调。
- 临时重新导出底层 HTTP 类型，以便消费方逐步迁移到 `codex-http-client`。
