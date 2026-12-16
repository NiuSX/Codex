# Rollout Trace

> **隐私：** Rollout tracing 不是遥测。Codex **不会**上传或报告这些 trace；只有在设置 `CODEX_ROLLOUT_TRACE_ROOT` 时才会写入本地 bundle。这些本地 bundle 可能包含提示词、响应、工具输入/输出、终端输出和路径，因此请将其视为敏感数据。

Rollout tracing 是一条可选启用的诊断路径，用于理解 Codex 会话期间发生了什么。它将原始运行时证据记录到磁盘上的本地 bundle 中，然后将该 bundle 回放到语义图中，供调试器或 UI 检查。

**仅限同二进制回放。** 记录 bundle 的确切 Codex 可执行文件必须负责归约它。发行版或 schema 版本匹配并不能使不同的二进制文件兼容。原始事件日志和载荷格式是临时的实现细节，可能随写入器和归约器变化。

查看器和其他消费方读取 `state.json`，即归约后的 trace API。它们可以使用 `manifest.json` 进行 bundle 发现和身份识别，例如按 `root_thread_id` 选择 trace。归约状态中的载荷引用让消费方能够检查原始证据。`state.json` schema 的每次变更都会递增 `REDUCED_TRACE_SCHEMA_VERSION`。请考虑对现有消费方的影响。允许破坏性变更。

核心设计选择是：**先观察，后解释**。

热路径中的 Codex 代码不会在会话运行时尝试构建最终图。它写入有序的原始事件和载荷引用。离线归约器随后决定哪些事件成为模型可见对话、哪些事件属于运行时工作，以及信息如何在各线程、工具、代码单元和终端会话之间流动。

## 它带来什么

当普通 transcript 不足以解释问题时，rollout trace 使失败可调试。它们保留足够的证据来回答诸如：

- 哪个模型请求产生了该工具调用？
- 该输出来自模型可见 transcript、code-mode 运行时值、终端操作还是 agent 通知？
- 哪个 code-mode `exec` 单元发出了嵌套工具调用？
- 哪个终端操作创建或复用了正在运行的进程？
- 哪个 multi-agent v2 工具调用派生、发送消息给、接收自或关闭了子线程？

归约后的 `state.json` 有意不只是 transcript。它是一个由模型可见对话以及解释 Codex 如何到达此处的运行时对象组成的图。

## 系统形态

```mermaid
flowchart TD
    subgraph Runtime["codex-core 运行时"]
        Protocol["protocol 生命周期\n线程开始/结束、轮次开始/结束"]
        Inference["推理 + 压缩\n请求、响应、检查点"]
        Tools["工具分发\n直接模型工具 + code-mode 嵌套工具"]
        CodeMode["code-mode 运行时\nexec 单元、yield、等待、终止"]
        Terminal["终端运行时\nexec_command / write_stdin 操作"]
        Agents["multi_agent_v2\n派生、任务投递、结果、关闭"]
    end

    Context["ThreadTraceContext\n支持空操作的根/子生产者"]
    Writer["TraceWriter\n分配 seq 并先写载荷后写事件"]

    subgraph Bundle["trace bundle"]
        Manifest["manifest.json\ntrace_id, rollout_id, root_thread_id"]
        Events["trace.jsonl\n有序原始事件主干"]
        Payloads["payloads/*.zst\n大型原始证据"]
    end

    Reducer["replay_bundle\n确定性离线归约器"]

    subgraph State["state.json"]
        Threads["threads + turns"]
        Conversation["conversation_items\n模型看到的内容"]
        RuntimeObjects["inference_calls, tool_calls,\ncode_cells, terminals, compactions"]
        Edges["interaction_edges\n派生、任务、结果、关闭"]
        RawRefs["raw_payload 引用"]
    end

    Protocol --> Context
    Inference --> Context
    Tools --> Context
    CodeMode --> Context
    Terminal --> Context
    Agents --> Context

    Context --> Writer
    Writer --> Manifest
    Writer --> Payloads
    Writer --> Events

    Manifest --> Reducer
    Events --> Reducer
    Payloads --> Reducer

    Reducer --> Threads
    Reducer --> Conversation
    Reducer --> RuntimeObjects
    Reducer --> Edges
    Reducer --> RawRefs
```

线程上下文刻意保持小巧并支持空操作。根会话从 `CODEX_ROLLOUT_TRACE_ROOT` 启动一个上下文；新派生的子线程从父上下文派生自己的上下文，使整个 rollout 树共享一个写入器。禁用的上下文接受相同调用但不记录任何内容。

启用 tracing 时，线程只有在其记录器成功初始化后才能启动或恢复。之后的写入失败会停止记录。部分 bundle 仍可用于回放。归约后的 `recording_status` 在关闭记录到达前为 `unclosed`。随后根据引用的捕获情况变为 `complete` 或 `closed_with_partial_payloads`。

## Bundle 布局

trace bundle 包含：

- `manifest.json`：trace 身份和 bundle 元数据。
- `trace.jsonl`：按写入器分配的 `seq` 排序的仅追加原始事件。
- `payloads/*.zst`：原始请求、响应、工具输入/结果、运行时事件、终端输出、压缩数据和协议快照。
- `state.json`：供消费方使用的归约 trace，由 `codex debug trace-reduce` 写入。

Schema v3 在 `state.json` 的 `raw_payloads` 下索引编号的 Zstandard 分片。准备好的提示词共享精确的输入条目。在工具结果和工具运行时事件中，写入器可以共享任何 JSON 编码至少为 64 KiB 的字符串值（包括引号和转义）。每次出现都保留自己的父记录。在同一个 bundle 内，相同的编码值复用一个子引用。写入器在应用捕获限制之前对完整值做哈希。

例如，两个结果可能在不相关的键下携带同一个大字符串：

```text
result A: {"preview": <large string>, "source": "raw_payload:7"}
result B: {"attachments": [<same large string>]}

A 的字面片段   {"preview":  |  , "source": "raw_payload:7"}
A 的部分                         [child #7]
B 的字面片段   {"attachments": [  |  ]}
B 的部分                            [child #7]
```

只有记录器有序 `parts` 中的条目才是引用。读取器将每个子项的字节插入相邻片段之间。当到达没有 parts 的记录时，它原样返回其字节。字面量 `"raw_payload:7"` 即使在 bundle 中确实指向某个子项时也会保留。

`PayloadReader::read` 重建原始字节（包括空白和转义），或报告不完整的捕获。归约器还可以读取仍然存在的 JSON，并附带单独的缺失槽位映射。这保留了字面量 `null` 与被记录器省略的值之间的区别。被截断的记录包含原始长度和保留长度，可以用 `read_prefix` 检查。

在 `config.toml` 中配置捕获限制。两个值都以字节为单位。

```toml
[rollout_trace]
max_payload_bytes = 67108864  # 默认值：每个新响应体或分离值 64 MiB
max_bytes = 268435456         # 默认值：每个 bundle 256 MiB
```

bundle 预算涵盖 manifest、事件日志、布局和压缩载荷。会为携带显式省略标记的后续事件预留空间。如果连一个事件都放不下，日志会在前一个完整事件处结束。可选的归约状态缓存单独生成。请使用记录它的二进制文件来归约 bundle。

对于推理调用，`raw_request_payload_id` 解析为出站 HTTP 响应体或 WebSocket 消息，包括其 `previous_response_id` 和增量 `input`。`prepared_prompt_payload_id` 解析为 Core 在格式化前的输入，包括基础指令及其来源、有序历史、工具和输出设置。对于源自未记录 WebSocket 预热的续传，起始事件还会链接完整格式化输入，使归约器能够解析缺失的历史。

每个 bundle 一个 worker 按提交顺序记录事件。对于推理起始，传输层共享其编码后的请求，Core 共享准备好的提示词。worker 序列化提示词、压缩两个响应体，并在发布起始事件前写入它们。远程压缩使用同一 worker 为模型、指令、输入历史和并行工具调用设置创建快照。最多可以有八个任务等待该 worker。使用 `TraceWriter::flush` 读取实时快照。关闭时会等待 worker 完成已接受的任务、封存分片并写入关闭标记。记录失败会阻止写入该标记。

写入器为分离的内容值保留一个活动分片，为所有其他记录保留另一个。在值和其父布局之间交替，可以让两个压缩窗口保持打开。每个分片是一个 Zstandard 帧（级别 3，8 MiB 窗口，启用校验和）。每条记录包含小端 16 位 ID 长度、小端 64 位保留体长度、UTF-8 ID，然后是保留的字节。写入器在发布记录引用前先刷新该记录。每个流在下一条记录解压后可能超过 8 MiB 之前轮换。超大记录独占一个分片。接近 bundle 字节上限时，记录可以作为单独压缩的帧被接纳。可以在两个当前帧都打开时归约实时 bundle。写入器在发布 `RecordingCompleted` 前封存两者。

`trace_id` 标识此诊断产物。`rollout_id` 标识被观察的 Codex rollout/会话。将两者分开使我们能够推理存储的 trace，而不会将其与产品级会话身份混淆。

运行记录时可执行文件来归约其 bundle：

```bash
codex debug trace-reduce <trace-bundle>
```

默认会写入 `<trace-bundle>/state.json`。在记录二进制内部，`codex_rollout_trace::replay_bundle` 会在内存中返回相同的归约图。

## 原始证据 vs 归约图

```mermaid
flowchart LR
    Model["模型可见载荷\n请求和响应输出条目"]
    Runtime["运行时观察\n工具分发、终端输出、code-mode JSON"]
    RawPayloads["payloads/*.zst\n精确证据"]
    Reducer["归约器"]
    Conversation["ConversationItem\n模型看到的内容"]
    ToolCall["ToolCall\n运行时工具边界"]
    CodeCell["CodeCell\n模型编写的 exec 单元"]
    TerminalOperation["TerminalOperation\n命令/写入/轮询"]
    InteractionEdge["InteractionEdge\n信息流"]

    Model --> RawPayloads
    Runtime --> RawPayloads
    RawPayloads --> Reducer

    Reducer --> Conversation
    Reducer --> ToolCall
    Reducer --> CodeCell
    Reducer --> TerminalOperation
    Reducer --> InteractionEdge

    CodeCell --> ToolCall
    ToolCall --> TerminalOperation
    ToolCall --> InteractionEdge
    Conversation --> InteractionEdge
```

这种区分正是模型同时拥有原始载荷引用和语义对象的原因。例如，code-mode 嵌套工具调用在 JavaScript 运行时边界具有 JSON 输入和输出，但模型可见 transcript 只包含外围的 `exec` 自定义工具调用及其最终输出。

归约器将这些事实分开保留：

- `ConversationItem` 记录出现在面向模型的请求/响应中的内容。
- `ToolCall`、`CodeCell`、`TerminalOperation`、`InferenceCall` 和 `Compaction` 记录运行时/调试边界。
- `InteractionEdge` 记录对象之间的信息流，例如 `spawn_agent` 工具调用将任务投递到子线程。
- `RawPayloadRef` 在查看器需要超出归约图内联存储的更多细节时指回精确证据。

## Multi-Agent v2

Multi-agent v2 子线程共享根 trace 写入器。这意味着一个根 bundle 会归约为一个包含父线程、子线程及其之间边的图。

```mermaid
flowchart LR
    RootTool["根 ToolCall\nspawn_agent / followup_task / send_message"]
    ChildInput["子 ConversationItem\n注入的任务/消息"]
    ChildThread["子 AgentThread"]
    ChildResult["子助手 ConversationItem\n结果消息"]
    RootNotice["根 ConversationItem\n子 agent 通知"]
    CloseTool["根 ToolCall\nclose_agent"]
    TargetThread["目标 AgentThread"]

    RootTool -- "spawn/task 边" --> ChildInput
    ChildInput --> ChildThread
    ChildThread --> ChildResult
    ChildResult -- "agent_result 边" --> RootNotice
    CloseTool -- "close_agent 边" --> TargetThread
```

顶层独立线程仍会获得独立 bundle。派生子线程则不同：它们是同一 rollout 树的一部分，因此属于同一个原始事件日志、载荷目录和归约后的 `state.json`。

## 归约器不变量

在原始证据应自洽的地方，归约器是严格的：

- 原始事件按 `seq` 顺序回放；
- 载荷记录必须在事件引用它们之前可读；
- 归约对象 ID 在一次回放内保持稳定；
- 运行时事件可能排队，直到观察到模型可见来源或投递目标；
- 模型可见对话从面向模型的载荷推导，而不是从运行时便利输出推导；
- 运行时载荷是证据，不能证明模型看到了相同字节。

这些不变量使归约图保持小巧，同时保留一条回到原始证据的路径，以便调试器需要解释某个对象或边为何存在时使用。
