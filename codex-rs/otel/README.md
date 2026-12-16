# codex-otel

`codex-otel` 是 Codex 的 OpenTelemetry 集成 crate。它提供：

- 日志/trace/metric 导出器的 provider 接线（`codex_otel::OtelProvider` 和 `codex_otel::provider`）。
- 通过 `codex_otel::SessionTelemetry` 发出会话级业务事件。
- 通过 `codex_otel::metrics` 提供底层指标 API。
- 通过 `codex_otel::trace_context` 及 crate 根重新导出提供 trace 上下文辅助函数。

## 追踪与日志

从 `OtelSettings` 创建 OTEL provider。provider 还会配置指标（启用时），然后将其层附加到你的 `tracing_subscriber` registry：

```rust
use codex_http_client::{HttpClientFactory, OutboundProxyPolicy};
use codex_otel::OtelExporter;
use codex_otel::OtelHttpProtocol;
use codex_otel::OtelSettings;
use codex_otel::OtelProvider;
use tracing_subscriber::prelude::*;

let settings = OtelSettings {
    headers_helper: None,
    http_client_factory: HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault),
    environment: "dev".to_string(),
    service_name: "codex-cli".to_string(),
    service_version: env!("CARGO_PKG_VERSION").to_string(),
    exporter: OtelExporter::OtlpHttp {
        endpoint: "https://otlp.example.com".to_string(),
        headers: std::collections::HashMap::new(),
        protocol: OtelHttpProtocol::Binary,
        tls: None,
    },
    trace_exporter: OtelExporter::OtlpHttp {
        endpoint: "https://otlp.example.com".to_string(),
        headers: std::collections::HashMap::new(),
        protocol: OtelHttpProtocol::Binary,
        tls: None,
    },
    metrics_exporter: OtelExporter::None,
    runtime_metrics: false,
    span_attributes: std::collections::HashMap::new(),
    tracestate: std::collections::BTreeMap::new(),
};

if let Some(provider) = OtelProvider::try_new(&settings)? {
    let registry = tracing_subscriber::registry()
        .with(provider.logger_layer())
        .with(provider.tracing_layer());
    registry.init();
}
```

配置的 span 属性和 W3C tracestate 成员字段会应用到导出的 trace span 以及传播的 trace 上下文：

```toml
[otel.span_attributes]
"example.trace_attr" = "enabled"

[otel.tracestate.example]
alpha = "one"
beta = "two"
```

配置的 tracestate 成员及其编码值必须是合法的 W3C tracestate。每个嵌套表在该成员内编码为以分号分隔的 `key:value` 字段。如果传播的 trace 上下文中已存在该命名成员，Codex 会更新配置字段并保留该成员中的其他字段。此配置形态不支持设置不透明的 tracestate 成员值。无效的 trace 元数据条目会在配置加载时忽略，并作为启动警告报告。

## SessionTelemetry（事件）

`SessionTelemetry` 为 tracing 事件添加一致的元数据，并帮助记录 Codex 特有的会话事件。丰富的会话/业务事件应通过 `SessionTelemetry` 发送；子系统拥有的审计事件可以留在所属子系统。

```rust
use codex_otel::SessionTelemetry;

let manager = SessionTelemetry::new(
    conversation_id,
    model,
    slug,
    account_id,
    account_email,
    auth_mode,
    originator,
    log_user_prompts,
    terminal_type,
    session_source,
);

manager.user_prompt(&prompt_items);
```

### Skill 调用日志

`codex.skill_invocation` 记录显式 skill 注入和检测到的隐式使用，包括通过 skills 工具进行的读取。它包含 `skill.name`、`skill.invocation_type`（`explicit` 或 `implicit`）、`conversation.id`、`turn.id`、模型和客户端元数据，以及可用的 `skill.scope`、`skill.plugin_id`、`user.id` 和 `user.account_id`。用户 ID 标识已认证的 ChatGPT 用户；账户 ID 标识工作区。缺失的身份字段会被省略，包括 API 密钥认证时的用户 ID。

该事件排除 skill 内容、描述、资源路径、电子邮箱地址、提示词、工具参数和工具输出。它报告检测到的使用，而非任务成功完成。基于 shell 的隐式检测是尽力而为的，并在一个轮次内按 skill 去重；显式注入和之后的隐式访问是不同事件。Skill 工具读取保留其现有调用行为。

Skill 事件使用现有的 OTEL 日志导出器，当 `otel.exporter` 指向 OTLP HTTP 或 gRPC 目标时自动包含。默认的 `otel.exporter = "none"` 不导出任何日志。无需额外配置或 skill 事件选择加入；该目标也会收到其他现有日志事件。

```toml
[otel]
exporter = { otlp-http = { endpoint = "https://collector.example.com/v1/logs", protocol = "json" } }
```

### Agent 响应日志

配合 OTLP HTTP 或 gRPC 日志导出器设置 `otel.log_agent_responses = true`，以便为显式标记为 `final_answer` 的已完成助手消息发出 `codex.agent_response`。默认值为 false，独立于 `otel.log_user_prompt`；禁用响应日志时不发出事件。包含主 agent 和派生的任务 agent。排除内部/评审/压缩/记忆 agent、commentary、未打标签消息、流式增量、工具生成的异步消息以及历史回放。计划会被保留，导出副本中会移除记忆引用标记，而不改变存储的答案。

选择启用会将可能敏感的响应文本（包括未出现在主答案中的子 agent 工作）导出到你的日志目标。文本只发送到日志，在字符边界处限制为 65,536 UTF-8 字节，不附带截断提示。`response_length` 是移除引用后的原始字节数，`response_truncated` 表示是否因上限移除了文本。该仅日志目标被排除在 trace 导出、本地状态日志和反馈日志缓冲区之外。

事件包含标准会话属性、`agent.type`（`main` 或 `subagent`）、`turn.id` 和 `item.id`。`conversation.id` 标识发出事件的线程。可用的血缘信息包括 `parent.conversation.id`、`parent.turn.id`、`root.turn.id` 和 `initiating.agent.path`。父会话是结构上的所有者；父轮次是触发器，可能属于另一个 agent。它们不保证成对匹配，也不是受支持的 Compliance API join。即使轮次随后失败，完成也会被记录。重复的条目完成会在一个轮次内被抑制；投递保持现有的尽力而为导出器行为，不提供 exactly-once 保证。

`AgentResponseLogger` 负责过滤、文本准备和逐轮去重。Core 提供已完成的原始条目和步骤归属，并将 logger 保留在现有的 turn 扩展数据中；它不负责响应日志策略。

### Guardian 评估日志

配合 OTLP HTTP 或 gRPC 日志导出器设置 `otel.log_guardian_assessments = true`，以便在同步 Guardian 评审完成后发出 `codex.guardian_assessment`。默认值为 false。事件包含被评审的会话、轮次、评审和目标条目 ID、状态、风险级别、用户授权以及理由。`outcome` 对于已完成的模型评估为 `allow` 或 `deny`，对于评审错误、超时和取消（包括失败关闭的拒绝）则缺失。低风险批准可能包含评审者的一般性回退说明。

理由可能包含敏感内容。导出副本在字符边界处限制为 65,536 UTF-8 字节；`rationale_length` 记录原始字节数，`rationale_truncated` 表示是否截断。该仅日志目标被排除在 trace 导出、本地状态日志和反馈日志缓冲区之外。这不会向主模型的对话添加内容，也不会授予其日志读取权限。缓存的 V2 批准不会创建同步评估，因此不包括在内。投递使用现有的尽力而为 OTLP 导出器。

## 指标（OTLP 或内存）

模式：

- OTLP：通过 OpenTelemetry OTLP 导出器（HTTP 或 gRPC）导出指标。
- 内存：通过 `opentelemetry_sdk::metrics::InMemoryMetricExporter` 记录，用于测试/断言；调用 `shutdown()` 以刷新。

配置的 OTLP 指标导出器（HTTP 或 gRPC）默认使用 delta 时序性。对于需要 cumulative 指标的后端，请设置 `OTEL_EXPORTER_OTLP_METRICS_TEMPORALITY_PREFERENCE=cumulative`。值 `delta`、`cumulative` 和 `lowmemory` 不区分大小写；未设置、空或无法识别的值保留 delta 默认值。此设置不会改变内置 Statsig 导出器或按需运行时快照。

`codex-otel` 还提供 `OtelExporter::Statsig`，它是使用 Codex 内部默认值将 OTLP/HTTP JSON 指标导出到 Statsig 的简写。

Statsig 摄取（OTLP/HTTP JSON）示例：

```rust
use codex_otel::config::{OtelExporter, OtelHttpProtocol};

let metrics = MetricsClient::new(MetricsConfig::otlp(
    "dev",
    "codex-cli",
    env!("CARGO_PKG_VERSION"),
    OtelExporter::OtlpHttp {
        endpoint: "https://api.statsig.com/otlp".to_string(),
        headers: std::collections::HashMap::from([(
            "statsig-api-key".to_string(),
            std::env::var("STATSIG_SERVER_SDK_SECRET")?,
        )]),
        protocol: OtelHttpProtocol::Json,
        tls: None,
    },
))?;

metrics.counter("codex.session_started", 1, &[("source", "tui")])?;
metrics.histogram("codex.request_latency", 83, &[("route", "chat")])?;
```

内存模式（测试）：

```rust
let exporter = InMemoryMetricExporter::default();
let metrics = MetricsClient::new(MetricsConfig::in_memory(
    "test",
    "codex-cli",
    env!("CARGO_PKG_VERSION"),
    exporter.clone(),
))?;
metrics.counter("codex.turns", 1, &[("model", "gpt-5.1")])?;
metrics.shutdown()?; // 刷新内存导出器
```

## WebSocket 续传

`codex.websocket.continuation` 统计 `response.create` 发送尝试，包括失败的发送。它携带现有会话标签以及 `mode`（`incremental`/`full`）、`phase`（`warmup`/`generation`）和 `reason`：

| 原因                  | 含义                                                                                         |
| --------------------- | -------------------------------------------------------------------------------------------- |
| `incremental`         | 发送上一个 response ID 和新输入。                                                            |
| `no_previous_request` | 来自全新客户端的首次请求。                                                                   |
| `restored_history`    | 加载恢复或 fork 的历史后的首次请求。                                                         |
| `connection_closed`   | 观察到上一个 socket 关闭后发送完整输入。                                                      |
| `other`               | 因其他原因发送完整输入，例如输入/设置变更或响应状态不可用。                                   |

每 socket 的后端指标将重连后的重发标记为 `initial`；此客户端指标会跨重连失败和轮次边界保留首次重置原因。包括预热（`generate=false`），它可能在增量生成之前发送完整输入。关闭可能是有意的；恢复的历史包括手动恢复/fork。这衡量的是客户端发送尝试，而不是断开率或引擎缓存复用。

## Trace 上下文

Trace 传播辅助函数与会话事件发射器保持分离：

```rust
use codex_otel::current_span_w3c_trace_context;
use codex_otel::set_parent_from_w3c_trace_context;
```

## 关闭

- `OtelProvider::shutdown()` 停止 OTEL 导出器。
- `SessionTelemetry::shutdown_metrics()` 刷新并关闭指标 provider。

两者都是可选的，因为 drop 会执行尽力而为的关闭，但显式调用它们可获得确定性的刷新（如果没能在限定时间内完成刷新，则返回关闭错误）。
