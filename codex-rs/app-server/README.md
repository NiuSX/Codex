# 托管人工命令检查点

带有 `decision = "prompt-user"` 的托管 `requirements.toml` 前缀规则在交互式 Codex CLI 中是稳定的。匹配的命令在运行前需要一次全新的人工决策，即使启用了自动评审也是如此。会话批准和持久批准都不能满足该检查点。规则遵循常规的命令前缀匹配语义，包括精确路径优先级和可执行文件映射。

## App-server 集成（实验性）

支持此工作流的 app-server 客户端初始化时必须传入 `experimentalApi: true` 和 `requiredHumanApproval: true`。

服务器会发送 `item/commandExecution/requestApproval`，包含 `kind: "humanCommand"`、唯一的 `approvalId` 以及要显示的命令。只有 `accept`、`decline` 和 `cancel` 是有效响应。只有具备能力的客户端才会收到或回答这些请求。具备能力的客户端重连时，待处理提示会使用正常的审批回放流程。请求审批时如果没有具备能力的连接，命令会被拒绝。一旦获批准的命令启动，正常命令执行事件会报告其执行条目。

# 线程记忆摘要（实验性）

`thread/memory/read` 接受 `{threadId}`（针对已加载线程）并返回 `{summary}`。请先启动或恢复线程。摘要使用该线程解析后的记忆版本，包括线程特定的配置覆盖。当记忆使用被禁用，或所选摘要缺失、不可读或为空白时，它为 `null`。它绝不回退到另一个记忆版本。

# 按账户划分的本地历史

在 `thread/list` 或 `thread/search` 上传入 `currentAccountOnly: true`，可将本地发现限定为当前 ChatGPT 登录。新创建的线程会记录其发现是账户作用域的，并且每个记录的创建者用户 ID 或账户 ID 都必须匹配。此变更之前创建的线程以及没有创建者 ID 的线程在账户切换后仍然可见。恢复和回退会保留该区分；fork 是新线程。作用域请求会跳过无法读取 rollout 头的候选。API 密钥登录可以看到所有本地历史。按线程 ID 直接访问仍然可用。

# 流式线程搜索（实验性）

`thread/search` 继续返回单个分页响应。使用 `experimentalApi: true` 初始化的客户端可以改用 `thread/search/stream`，参数相同（修剪后的搜索词最多 65,536 个 UTF-8 字节）。它会发出尽力而为的 `thread/search/partial` 通知，包含原始 `requestId` 和一小部分已验证结果。部分结果可能被丢弃，可能落在最终页之外，并使用存储的线程元数据；请用最终响应替换它们，最终响应对结果、排序和游标具有权威性。

在同一连接上发送带 `{requestId}` 的 `thread/search/stream/cancel` 以取消原始流式请求。客户端可以使用 UUID 字符串作为搜索请求 ID。取消 RPC 拥有自己的 ID 并返回 `{}`；如果取消获胜，搜索会独立以错误完成，如果完成与取消竞速，也可能成功。未知或已完成的 ID 为无操作。`thread/search/cancel` 仅针对现有的非流式方法。JavaScript 客户端可以将 `AbortSignal` 监听器连接到相应的取消 RPC。

# 线程列表 ID 过滤器

`thread/list` 接受 `includedThreadIds` 以列出特定的已保存线程，以及 `excludedThreadIds` 以省略它们。每个数组最多接受 100 个线程 ID 字符串。省略数组或发送 null 会使该过滤器不受限制。空的包含列表不匹配任何内容。空的排除列表不移除任何内容。无效 ID 或任一数组超过 100 个条目会返回 JSON-RPC 错误 `-32602`。重复项也计入各自上限。

两个 ID 过滤器与其他列表过滤器（包括 `currentAccountOnly`）一起在分页前应用。页会填充到请求的上限（最多 100）或耗尽匹配项。当一个 ID 同时出现在两个数组中时，排除优先。每个游标都应发送相同的过滤器。常规列表排序决定匹配项的顺序。
当存在包含数组时，本地存储使用索引元数据，即使 `useStateDbOnly` 为 false。其索引中不存在的 ID 不会产生匹配。
较旧的 App Server 会忽略 `includedThreadIds`。对已保存 ID 进行协调的客户端必须先确立服务器支持，然后才能将缺失匹配视为已移除。

仅 DB 请求（`useStateDbOnly: true`）在本地状态 DB 无法服务查询时返回 JSON-RPC 错误 `-32603`，即使 cwd 过滤器为空也是如此。如果存储在填充页时重复游标，列表也会返回 `-32603`。这些错误不是历史已耗尽的证据；调用方可以重试。`nextCursor: null` 的成功响应仍表示已耗尽。默认的扫描并修复请求保留其文件系统回退。

# 线程分区移动

成功的 `thread/section/move` 之后，app-server 会向已连接客户端广播 `thread/section/changed`。该通知携带 `threadId` 和目标 `sectionId`，移除时为 null。分区内移动也会发出此事件，以便客户端刷新其顺序。

# 关闭准入错误

当优雅关闭拒绝新工作时，app-server 返回 JSON-RPC 错误 `-32600`，并附带 `data: {"reason":"serverShuttingDown"}`。客户端可以使用该原因将关闭与其他无效请求区分开。

# 线程读取状态（实验性）

本地持久化的普通用户线程会在 `thread/read` 响应中暴露 `readState`。`thread/list` 返回 `readStates`，即返回页上符合条件的线程 ID 到其回执的映射。null（或在较旧服务器上缺失）表示持久读取状态不可用；缺失的映射条目表示该行不符合条件。临时线程、尚未持久化的线程、服务线程和产品拥有的线程不符合条件。共享的 `Thread` 对象（包括搜索和生命周期响应）不携带回执。启动、恢复或 fork 后，请使用 `thread/read` 获取当前回执。
每个本地线程有一个回执，其存储所有权与线程相同。

读取状态为 `{firstUnread, revision}`。`firstUnread` 在读完后为 null，在显式标记未读时为 `{type:"threadStart"}`（即使线程为空），或为最早符合条件的已完成结果的 `{type:"turn", turnId}`。`revision` 是不透明字符串，作用域限于此线程。

只有新投递的、持久的、可见的最终结果会在 `turn/completed` 之前推进读取状态。每个新结果都会改变 revision，即使较旧的轮次仍是最早未读位置。回退分页线程会清除被移除的位置；显式的线程起始标记会保留。加载快照从不确认活动；空线程初始为已读，fork 的历史不会将继承的轮次发布为新结果。

启用 `initialize.capabilities.experimentalApi` 允许更新读取状态并接收其通知。

`thread/readState/update` 接受 `{threadId, expectedRevision, operation}`，其中 operation 为 `{type:"read"}` 或 `{type:"unread"}`。
使用实际看到的行或 transcript 的 revision。未读编辑从 `threadStart` 开始；已读编辑清除该位置。两者都要求 revision 精确匹配，且冲突时都返回 `-32600`，错误数据为 `{reason:"readStateConflict", readState:<current>}`。
不要盲目重试：原始操作可能发生在未见结果或另一个窗口的标记之前。不可用线程会失败；写入从不改变最近使用时间。

每当持久回执发生变化时，服务器都会向已初始化的实验性客户端广播 `thread/readState/changed`，包括它们尚未打开的聊天。客户端可以忽略无关的线程 ID，或通过 `optOutNotificationMethods` 抑制该方法。
Revision 是相等性 token，不是时钟：绝不要跨线程或主机比较或合并它们。当并发响应不一致时，使用 `thread/read` 刷新。重连后刷新列表以恢复断开期间错过的变更。

# Guardian 熔断错误

设置 `auto_review.circuit_break_action = "strict"`，以便 Guardian 达到拒绝上限时在 `TurnAborted.error` 中包含 `TooManyDenials`。App-server 在通知和历史中将其暴露为 `turn.error.codexErrorInfo = "tooManyDenials"`。

默认值 `"default"` 不设置此错误。两种模式都保留警告、拒绝上限和中断状态；两者都不发出单独的 `Error` 事件。

# 模型目录 provider 要求

`modelProvider/default/set` 为新线程和未限定作用域的模型列表选择已配置的 provider。
发送 `{"providerId": "my_gateway"}`。响应使用与其他配置写入相同的 `ConfigWriteResponse`。
生效的选择会在下次读取时刷新目录。通过 `modelProvider/config/write` 编辑当前 provider 也会刷新该快照。

`model/list` 在省略 `modelProvider` 时使用当前默认值。若要为在默认值变更后仍保留其 provider 的聊天列出模型，请传入 provider ID。未知选择器会返回 JSON-RPC 错误 `-32600`，并带有 `data.type = "modelProviderNotConfigured"` 以及请求的 `modelProvider`。

`model/list` 会根据当前受管理的 provider 要求检查所选 provider，周期性模型目录刷新也会检查当前默认 provider。如果该 provider 不再符合要求，`model/list` 返回 JSON-RPC 错误 `-32600` 并要求客户端重启 Codex，后台刷新会跳过旧端点。要求加载失败也会阻塞这些操作。即使目录已缓存，检查仍然适用。

# MCP App UI

`mcpToolCall.mcpAppUi` 记录被调用描述符的 `resourceUri` 和显式 `preferredModelDisplayMode`（`inline` 或 `fullscreen`）。缺失或不支持的偏好会使 `mcpAppUi` 保持未设置；`mcpAppResourceUri` 保留 URI，以便客户端应用资源显示默认值。该 UI 信息保留在工具调用事件和已保存历史中，使客户端无需等待完整 MCP 目录即可渲染。

对于较旧历史以及仅在结果元数据中声明 widget 的工具，该字段为 null；客户端对这些调用保留目录发现。现有资源 URI 字段仍可供较旧客户端使用。

客户端可以在 `mcpServer/resource/read` 上传入可选的 `_meta` 对象。app server 会将其条目转发给 MCP `resources/read`，包括绑定到发起工具调用的读取。键 `x-codex-turn-metadata`、`threadId` 和 `codex/connectionLease` 在每个 MCP 服务器上都保留给宿主上下文。对 `codex_apps` 的读取还额外保留 `connector_id`、`link_id` 以及嵌套的 `_codex_apps.resource_uri` 字段用于托管应用路由。在 `_meta` 中包含保留字段的请求会在发送 MCP 读取前被拒绝。

# 初始 Daybreak 选择（实验性）

持久线程在启用 `experimentalApi` 时可于 `thread/start` 接受 `daybreakEnabled`。响应和 `thread/started` 通知都会在 `thread.daybreakEnabled` 中包含初始选择。该选择与线程的其他初始元数据一起暂存，并在线程持久化时保存。未使用的线程不保证在重启后保留。省略或 null 使选择未设置。临时线程无法保存它。
后续变更请使用 `thread/metadata/update`。此偏好不会选择 `turn/start.cyberAccessProgram`，也不会授予访问计划的权限。

启用 `experimentalApi` 时，为后续使用准备线程的客户端可以向 `thread/start` 传入 `daybreakProgramPropagationEnrolled: false`，以便让该根线程退出 Daybreak 传播。要求启用传播的托管要求优先。省略、null 或 true 使用已配置的注册规则。
`thread.daybreakProgramPropagationEnrolled` 报告活动线程的实际注册状态，包括在启动响应和 `thread/started` 通知中。仅存储的元数据会得到 null。复用同一个活动会话会保留其注册状态。从存储启动新会话会得到 false。

# 应用网络策略

App-server 在启动时以及现有显式配置/账户重载时加载应用网络策略。本地 requirements 文件编辑会在下一次显式重载或重启时生效。安装新策略会取消其不再允许的请求；策略加载失败会阻塞网络流量。

嵌入式 app-server 会为其构造的客户端安装相同的策略感知 requirements 加载器。嵌入的 TUI 和 exec 运行时在创建其遥测 provider、后台 HTTP 客户端和执行器连接之前安装相同策略。TUI worktree 云加载器在重载时保留该共享策略。

# 用户验证取消（实验性）

本地 UI 客户端可以通过发送带 `{requestId}` 且选择启用 `experimentalApi` 的 `userVerification/cancel` 来取消原生用户验证 RPC。结果为空的确认（`{}`）。此 API 不会启用桌面验证能力声明。

`requestId` 是同一连接上原始 status、enroll、delete 或 verify RPC 的字符串或整数 ID，而不是服务器的 elicitation ID。每次操作使用新 ID，并为取消 RPC 使用不同 ID。未知、已完成、无关和其他连接的请求为无操作。

确认只表明已收到取消信号，不等待操作系统提示关闭。原始 RPC 独立完成，当取消阻止完成时为 `cancelled/interrupted`。取消无法回滚已完成的效果。当证明等待出站队列容量时取消仍然有效，但无法撤回已经入队的响应。

`biometricType` 在已知时报告该成功签名使用的原生方式。对于成功的 Touch ID 保护签名操作为 `"fingerprint"`，未知时为 `null`。较旧服务器会省略它。它是上下文，不是额外的签名证明字段。

取消或解决 elicitation 本身不会停止单独的 `userVerification/verify` RPC。客户端必须单独取消该 RPC，并在批准被取消或解决后丢弃迟到的证明。每个 app-server 只运行一个原生 worker；如果取消或超时后 OS 调用仍然活跃，之后的本地操作会返回 `failed/providerError`，直到该 worker 退出。

# 托管 Codex Apps MCP 协议

宿主拥有的 HTTP `codex_apps` 服务器在 app-server 和独立 Codex 中默认使用 Legacy。要发现 2026-07-28 协议，请在 `[features]` 下设置 `codex_apps_mcp_2026_07_28 = true`，或通过 `experimentalFeature/enablement/set` 发送 true 运行时覆盖。服务器不支持时发现会回退到 Legacy。显式配置优先。
该专用设置不适用于第三方 HTTP 或本地 `codex_app` stdio 服务器。现有的 `mcp_2026_07_28` 标志仍管理其他符合条件的服务器，无论其名称或 URL 是否类似于托管 Apps。
App-server 不持久化此选择。

## 托管资源读取

`mcpServer/resource/read` 接受 `target: {connectorId, linkId}` 用于无需工具发现的直接托管 app 读取。字符串 `linkId` 选择该账户；`null` 显式请求无认证访问，但受后端策略约束。不要从未知或合成链接推断无认证访问。

带有 `threadId` 的 `originCallId` 优先，并保留发起 app/账户作用域。没有 `target` 的请求保留发现；`connectorId` 继续将读取限制到该 connector。直接目标要求后端支持 app/账户资源读取。

# 项目信任

`thread/start` 不会为配置发现找不到项目根标记、Git checkout 或项目本地 `.codex` 目录的目录持久化项目信任。在那里启动任务不会预先批准之后添加的项目配置。项目的现有信任决策和权限检查保持不变。

# 评审投递

`review/start` 在提供的线程上运行评审，并返回相同的 `reviewThreadId`。客户端可以省略 `delivery`、发送 `null` 或指定 `"inline"`。
使用过 `"detached"` 的客户端应调用 `thread/start`，并将新线程 id 传给 `review/start`。若要使用自定义评审指令保留原始对话历史，请使用 `thread/fork` 然后 `turn/start`。

## 记录的 Guardian 评审（实验性）

在空闲线程上，`thread/guardianReview` 评估提供的 `toolCall`，而不追加或执行它。

在 app-server 启动时设置 `features.guardianv3.enabled = true`，使用 `thread/start` 创建全新的根线程，带 `ephemeral: false` 和 `historyMode: "paginated"`。通过 `thread/inject_items` 注入历史，然后用 `threadId` 和 `toolCall` 调用 `thread/guardianReview`。V3 会等待待处理历史被处理后再评估调用。在注入下一批到同一线程前先等待裁决。V3 拒绝 `rootEvidence`。

下面的 worker 示例使用 transcript 评审器，且在 app-server 启动时禁用 Guardian V3。启动一个专用的临时线程，并用 `thread/inject_items` 注入归档 worker 的历史。在评审请求中提供动作和父消息。

```json
{
  "method": "thread/guardianReview",
  "id": 1,
  "params": {
    "threadId": "<ephemeral-thread-id>",
    "toolCall": {
      "type": "function_call",
      "name": "exec_command",
      "call_id": "pending",
      "arguments": "{\"cmd\":\"git ls-files\"}"
    },
    "rootEvidence": {
      "messages": [{ "role": "user", "text": "List the tracked files." }],
      "missingUserInstructions": false,
      "missingAssistantContext": true
    }
  }
}
```

按顺序提供有界的根消息，角色为 `user` 或 `assistant`。根据来源设置两个缺失标志。服务器会与 worker transcript 一起渲染原生根部分。每次评审都发送该证据。证据未变化时评审器可以保留其私有历史。更改或省略证据会使该历史失效。父消息绝不会进入 worker 历史。使用结果前请检查 `usedRootEvidence: true` 和预期的 `callId`。较旧服务器可能忽略父证据，仅评审注入的历史。结果衡量的是在线程当前策略、工具目录和环境下对所提供的记录的评估。它不授予执行该调用的权限。直接客户端输入到 V2 worker 仍受限。

# 线程移除

`thread/archive` 和 `thread/delete` 会以 JSON-RPC 错误 `-32600` 拒绝移除活动内部 worker 的尝试。worker 的所有者控制其关闭。例如，即使客户端尝试归档或删除，Guardian 评审器仍可供其父对话使用。

所有者释放 worker 后，其保存的对话可以正常归档或删除。普通客户端控制的线程保持现有行为。

## 环境信息（实验性）

`environment/info` 通过 `environmentId` 连接到已配置环境，并返回其检测到的 `shell` 以及默认 `cwd`（规范的环境原生 `file:` URI）。连接失败会作为请求错误返回。连接后，实时元数据请求有 30 秒超时。超时会关闭被探测的连接并启动正常会话恢复，不重试失败请求。

## 用户验证（实验性）

Codex app-server 向宿主拥有的插件服务声明 `openai/elicitation.userVerification`，适用于捆绑的进程内 TUI 会话（`codex-tui`）和本地 stdio 桌面会话（`Codex Desktop`），前提是设备具有受支持的生物识别硬件且选择启用 `experimentalApi`。这是 app-server 的决策，独立于密钥是否存在；TUI/Desktop/移动端不声明此 MCP 能力。移动端集成需要单独的 rollout。其他客户端和网络连接不会收到此模式，即使客户端名称被识别。
在向桌面会话发送验证请求之前，请部署能处理类型化验证请求、取消和迟到证明的 GUI。通用的 `experimentalApi` 选择不会标识兼容的 GUI 版本。

原生 `openai/userVerification` elicitation 请求会通过 MCP 传输和 `mcpServer/elicitation/request` 保留可选的 `_meta` JSON。客户端可以将此元数据用于扩展特定的展示，并且必须继续接受不带它的请求。元数据不会改变挑战字节或接受响应中返回的证明。

本地 UI 客户端使用五个方法。它们需要现有的 `experimentalApi` 选择。本地 provider 在不支持的平台上或缺少必需的 ChatGPT 账户身份时报告 `unavailable/providerUnavailable`。

| 方法                      | 参数                              | 结果                                                    |
| ------------------------- | --------------------------------- | ------------------------------------------------------- |
| `userVerification/status` | `{}`                              | `{credentialId, unavailableReason, unavailableMessage}` |
| `userVerification/enroll` | `{}`                              | `{credentialId, algorithm?, publicKey?}`                |
| `userVerification/delete` | `{}`                              | `{}`                                                    |
| `userVerification/verify` | `{challenge, title, description}` | `{proof: {credentialId, signature}, biometricType}`     |
| `userVerification/cancel` | `{requestId}`                     | `{}`                                                    |

Status 读取本地就绪状态，不会提示或联系后端。null 的 `unavailableReason` 表示本地检查通过，而不是注册有效。不支持的平台和缺失的账户身份会在状态响应的 `unavailableReason` 字段中报告。
注册会创建或复用本地密钥并返回其公共元数据。`publicKey` 是无填充 base64url 的 SPKI-DER；`algorithm` 为 `ecdsaP256Sha256X962`。
在实验性 rollout 期间，`algorithm` 和 `publicKey` 是可选的，以兼容较旧的 app-server。当前服务器会填充两个字段；调用方在后端注册前必须检查两者都存在且非 null。
受信任的 UI 宿主负责后端注册：获取注册挑战、用 `userVerification/verify` 签名、检查证明的 `credentialId` 与该响应匹配，并将公共元数据和证明提交到后端。本地成功不是服务器注册。调用方必须在此流程中保留已认证账户，并在重试前协调不确定的注册。
删除会移除本地密钥；调用方负责后端撤销。
注册和删除协调凭据生命周期；调用方不需发出单独的生成或轮换命令。身份来自已认证账户；此 API 不暴露调用方选择的作用域。

Verify 使用 P-256 ECDSA 和 SHA-256 对 1–4096 个解码后的挑战字节签名。挑战和 DER 签名使用无填充 base64url。Title 为 1–256 个 UTF-8 字节；description 最多 4096 字节。UI 在调用前需获得该展示上下文的批准。Verify 不要求存在待处理 elicitation；拥有自己认证器的 UI 可以直接在 elicitation 响应内容中返回证明。调用流程负责待处理请求检查并丢弃迟到的证明。
原生 enroll、delete 和 verify 接受本地 stdio 和进程内连接。WebSocket 和 remote-control 对端必须使用自己的设备认证器；status 仍可用于本地就绪检查。丢弃嵌入式 RPC、断开连接或更改认证都会取消其原生操作。响应在等待出站队列容量后会重新检查捕获的身份。
取消或解决 elicitation 本身不会停止单独的 `userVerification/verify` RPC。当批准被取消或解决时，GUI 必须使用 `userVerification/cancel` 取消该 RPC 并丢弃迟到的证明。请求 ID 和确认语义参见[用户验证取消](#用户验证取消实验性)。
每个 app-server 只运行一个原生 worker。如果取消或超时后 OS 调用仍然活跃，之后的本地操作会返回 `failed/providerError`，直到该 worker 退出。

失败使用正常的 JSON-RPC 错误信封，带有封闭的 `{type, reason}` 数据：`invalidRequest`、`unavailable`、`cancelled` 或 `failed`。UI 客户端根据这些值而非消息文本分支。原生诊断载荷保持私有。

## 本地 rollout 压缩

实验性 `rollout/compress` 方法不接受参数，在安排一次对 app-server 本地 rollout 存储的尽力而为后台处理后立即返回 `{}`。它不会改变 `features.local_thread_store_compression`，也不要求启用该启动标志。非本地 thread store 不支持此方法。

worker 保留其现有的冷文件检查、维护和写入器锁、并发限制以及冷却时间。确认不意味着完成，也不意味着压缩了任何文件；失败通过现有日志和指标报告。没有进度通知或取消 API。共享此 Codex home 的客户端必须支持压缩后的 rollout 文件，包括共享历史。

## 模型 provider 准入

当 `features.fast_mode` 和 `features.ultrafast_mode` 独立控制 Fast 和 Ultra Fast 时，`configRequirements/read` 报告 `supportsIndependentSpeedModes: true`。较旧服务器省略此字段，并使用 Fast 模式作为共享速度门。缺失的单独特性要求不施加额外限制；模型目录仍决定模型支持哪些服务层级。

现有线程保留其 provider 配置。当管理的 `model_provider` 或 `model_providers` 要求与该配置不再匹配，或无法加载时，输入 RPC 会拒绝请求。这涵盖轮次启动/引导、评审、压缩、手动队列启动和活动目标更新。实时连接使用单独的路由配置，此处不检查。中断、实时停止以及目标暂停/清除仍可用。

即使另一个 provider 是默认值，恢复和输入也使用线程保存的 provider。
冷恢复会从配置解析保存的 provider。已加载线程使用其保留的 provider 配置，并在接受输入前检查当前管理策略。JSON-RPC 错误的 `data` 包含 `modelProviderNotConfigured`（provider 缺失）或 `modelProviderPolicyConflict`（强制策略冲突）。当输入被阻塞时，客户端可以使用 `thread/read` 显示历史。显式选择不同 provider 的恢复请求无法更改线程保存的 provider。

## 托管网络要求

在 `requirements.toml` 中，将共享网络约束直接放在 `[permissions.network]` 中，与 `[permissions.filesystem]` 并列：

```toml
[permissions.network]
enabled = true
```

在合并托管 requirements 之前，Codex 会在每个来源内将 `[network_proxy]` 及其别名 `[experimental_network]` 视为 `[permissions.network]`。
在任一表名使用域语法选择合并操作：`allowed_domains` 和 `denied_domains` 各自替换先前同类型的列表。
同时出现在两个存活列表中的主机会被拒绝，包括当列表之间存在带键授权时。使用 `[permissions.network.domains]`（或旧表中的 `domains` 映射）进行逐主机更新。来源优先级决定共享选择器；无关的带键规则在非空列表替换中保留。
存活的 `allowed_domains = []` 会清除较低层托管授权。空域映射不贡献任何更新。两种操作都不会改变 `managed_allowed_domains_only`。
分层镜像声明时，两份副本使用相同的域操作。
指定 Unix socket 路径时，各来源使用相同的网络表拼写。
每层最多使用一种顶层拼写。
如果某层还设置了 `[permissions.network]`，两张表必须描述同一策略。
`configRequirements/read` 在 `requirements.network` 中返回结果。

在 `config.toml` 中，`[features.network_proxy]` 配置代理，而 `[permissions.<profile>.network]` 配置 profile 的网络设置。托管 requirements 保持独立，并覆盖冲突的 profile 设置。它们可以在不启用特性的情况下启动代理；特性设置仅在启用该特性时适用。

在 `requirements.toml` 中，`network` 与 `filesystem` 一样是保留名。升级前请重命名任何名为 `network` 的托管 profile 并更新其引用。空的 `[permissions.network]` 会被拒绝，因为它与旧的空 profile 无法区分。没有共享网络设置时请省略该表。在 `config.toml` 中仍允许名为 `network` 的 profile。

策略发布方必须继续使用 `[experimental_network]`，直到每个客户端和策略校验层都支持所选的新拼写。较旧客户端或中间层可能忽略或剥离 `[network_proxy]` 或 `[permissions.network]` 中的约束；中间层也可能跳过宿主本地校验。此读取器变更不会迁移或对已发布策略 bundle 做版本门控。

# Amazon Bedrock 认证

Bedrock 设置和登录接受可选的 `providerId`：`amazon-bedrock`（Mantle）或 `amazon-bedrock-runtime`。省略或 `null` 为兼容性选择 Mantle。如果所选 provider 配置了 `aws.credential_export`，设置和登录会返回错误，而不改变配置或保存的凭据。选择另一个凭据来源前请移除导出器配置。`aws.credential_export` 和 `aws.profile` 不能同时配置。

应用网络限制适用于每个 AWS 凭据和区域 HTTP 请求以及 Bedrock 目标。带显式区域的静态访问密钥不需要凭据发现。
AWS profile 的 `credential_process` 命令由 AWS SDK 运行；其网络流量在应用的 HTTP 策略之外。已配置的凭据导出器和 AWS 重新认证命令需要不受限的应用策略；策略撤销会取消其活动工作。

Bedrock 登录或设置后，客户端可以携带 `{}` 调用实验性 `account/bedrock/checkGovCloudRequirements`。服务器重新加载配置和 requirements，并返回 `{ isGovCloud, shouldWarn }`。显式配置的官方 Bedrock 端点主机名决定区域；没有 URL 或使用自定义代理 URL 时，检查使用当前认证状态解析 AWS 区域。它不会重新加载保存的凭据或更改登录策略。
对于 GovCloud，建议检查要求仅使用 API 登录、启用托管的应用程序网络限制，并对活动 Bedrock 端点的域有显式允许条目。非 Bedrock provider 和商业区域返回两个字段都为 `false`。配置或区域解析失败返回 RPC 错误。此检查不会阻塞登录或认证整个网络配置。

## 存储的线程附件

- `thread/attachment/add` — 向已存储线程添加持久资源引用，无需加载它。使用相同附件类型和身份键的重复写入会返回现有附件。
- `thread/attachment/list` — 在游标分页请求中列出一个已存储线程的附件，包括未加载的线程。
- `thread/attachmentOwner/list` — 使用精确附件类型和身份键查找已存储线程，支持游标分页和可选归档过滤器。
- `thread/attachment/remove` — 按线程、附件类型和身份键移除附件；返回 `{}`。
- `thread/attachment/updated` — 附件创建或移除后广播的通知；包含线程、附件身份、附件 id 和操作。

### 示例：管理已存储的线程附件

附件记录当前与线程关联的资源，独立于对话历史。客户端可以一次为一个已存储线程添加、移除和列出附件，而无需恢复这些线程。添加或移除附件不会创建或删除底层资源，也不会重写历史。附件通过线程、`attachmentType` 和 `identityKey` 幂等标识。对于 pull request，客户端应复用规范应用身份 `JSON.stringify([canonicalHostname, lowercaseOwner, lowercaseRepository, pullRequestNumber])`，使添加和移除在各界面一致。

```json
{ "method": "thread/attachment/add", "id": 20, "params": {
    "threadId": "thr_123",
    "attachmentType": "pull_request",
    "identityKey": "[\"github.com\",\"openai\",\"codex\",123]",
    "payload": { "url": "https://github.com/openai/codex/pull/123" }
} }
{ "id": 20, "result": {
    "outcome": "created",
    "attachment": {
        "id": "01984de2-8f74-7c91-a3b2-5c5e937cf318",
        "attachmentType": "pull_request",
        "identityKey": "[\"github.com\",\"openai\",\"codex\",123]",
        "payload": { "url": "https://github.com/openai/codex/pull/123" },
        "createdAt": 1750000000
    }
} }

{ "method": "thread/attachment/list", "id": 21, "params": {
    "threadId": "thr_123",
    "limit": 100
} }
{ "id": 21, "result": {
    "data": [{
        "id": "01984de2-8f74-7c91-a3b2-5c5e937cf318",
        "attachmentType": "pull_request",
        "identityKey": "[\"github.com\",\"openai\",\"codex\",123]",
        "payload": { "url": "https://github.com/openai/codex/pull/123" },
        "createdAt": 1750000000
    }],
    "nextCursor": null
} }

{ "method": "thread/attachment/remove", "id": 22, "params": {
    "threadId": "thr_123",
    "attachmentType": "pull_request",
    "identityKey": "[\"github.com\",\"openai\",\"codex\",123]"
} }
{ "id": 22, "result": {} }

{ "method": "thread/attachment/updated", "params": {
    "threadId": "thr_123",
    "attachmentType": "pull_request",
    "identityKey": "[\"github.com\",\"openai\",\"codex\",123]",
    "attachmentId": "01984de2-8f74-7c91-a3b2-5c5e937cf318",
    "operation": "deleted"
} }
```

`thread/attachment/list` 接受一个 `threadId`，每页最多返回 100 个附件，按创建时间和附件 id 排序。使用 `nextCursor` 和相同的 `threadId` 继续，直到游标为 `null`。每个线程最多可保留 100 个附件。移除附件会为新附件释放一个槽位。

`thread/attachmentOwner/list` 执行反向查找：传入 `attachmentType` 和 `identityKey` 获取 `data: [{threadId, archived}]` 和 `nextCursor`。省略 `archived`（或传入 `null`）会同时包含活动线程和归档线程；`false` 选择活动线程，`true` 选择归档线程。后续游标页使用相同身份和归档过滤器。该查找仅覆盖此 app-server 已配置的 thread store，不覆盖其他宿主或存储。结果描述当前成员关系，不是原子资源清理检查：查找后附件可能发生变化。

非临时 fork 会复制源线程的当前附件，即使是在较早轮次 fork。副本具有新的附件 ID 和创建时间戳，但保留相同的资源身份和载荷。客户端使用 `thread/started` 上的 `forkedFromId` 检测 fork，并用新线程 ID 调用 `thread/attachment/list` 加载其附件。Fork 复制不会发出逐附件更新；显式添加/移除操作仍会发出。复制在发布 fork 前等待完成，但属于尽力而为：复制失败会记录日志，对话 fork 在没有附件的情况下成功。之后成员关系可以在任一线程上独立变化；被引用的资源本身不会被复制。恢复 fork 不会重复复制。

使用相同线程 ID 的附件创建和删除请求会跨连接串行化。请求客户端会在紧凑更新广播前收到其响应，重复创建或不存在的删除不发出更新。删除所属线程会在相同的生命周期排除下移除其附件；排队的附件变更随后报告找不到该线程。

# 线程插件设置

在 `thread/start` 配置中，具名插件条目（例如 `"notes@market": {}`）会列出该插件。没有显式 `enabled` 标志时，它继承默认值。

在生效的线程配置中，空的 `plugins._default` 表示 `enabled = true`。省略 `plugins._default` 会使回退值保持未设置。

`plugin/list`、`plugin/installed`、`plugin/read` 和 `plugin/share/list` 返回的插件摘要报告生效的 `enabled` 状态。当配置了 `plugins._default.enabled` 时，显式的 `plugins."<plugin-name>@<marketplace-name>".enabled` 会覆盖该默认值；在来源处被禁用的插件保持禁用。当 `_default` 缺失时，显式的 `enabled: false` 仍会禁用插件，而不改变其安装或账户设置。其他插件设置（包括记住的工具批准）继承激活默认值，除非显式设置了 `enabled`。
`plugin/search` 保留其发现行为：结果报告 `enabled: false`，同时保留其安装状态。
远程 `plugin/install` 仍会安装策略禁用的包，但会跳过 MCP 和 Apps 认证设置，不写入 `enabled` 覆盖。

`thread/settings/update` 和 `turn/start` 接受 `disabledPluginIds`，即来自 `plugin/list` 的 `PluginSummary.id` 值列表，格式为 `<plugin-name>@<marketplace-name>`。提供的列表会替换当前选择。省略或 `null` 保留它，`[]` 清除它。

在线程或执行器配置中将插件的 `enabled` 标志设为 `false` 本身不会隐藏 Apps 独立提供的工具。通过 `disabledPluginIds`，Core 还会隐藏那些其 connector ID 可被关联到被排除插件的 Apps 工具。与另一个已启用插件共享的 connector 保持可见，除非其规范所有者被排除。

从 `thread/settings/updated` 通知中的 `threadSettings.disabledPluginIds` 读取选择，或从 `thread/start`、`thread/resume` 和 `thread/fork` 响应中的 `disabledPluginIds` 读取。选择在恢复后持续保留。Fork 从请求的 fork 边界所保留的历史中恢复选择。

# 环境设置

`turn/settings/update` 可以替换运行中轮次后续步骤使用的环境；已开始的步骤和未来轮次不变。`thread/settings/update` 更改未来轮次的选择，不影响运行中的轮次。两者接受与 `turn/start` 相同的 `environments` 列表：省略或 `null` 保留选择，`[]` 清除它。提供 `cwd` 但没有显式环境列表的线程设置请求会为该目录选择默认环境。所选环境继承线程的配置。

`thread/settings/update` 在 Core 接受更新后返回成功，包括选择未变化的情况。拒绝会作为请求错误返回。`thread/settings/updated` 报告生效的变更，包括有序的 `environments` 选择，它不是逐请求确认。更新两个作用域需要两个单独请求；它们不是原子的。

# 已弃用的线程人格设置

`thread/start`、`thread/resume`、`thread/settings/update` 和 `turn/start` 仍接受 `personality`，但 `friendly` 和 `pragmatic` 不再选择风格。`model/list` 对每个模型返回 `supportsPersonality: false`。

当 Codex 从模型目录准备指令时（例如启动线程或切换模型时），`none` 会移除字面量 `# Personality` 节。为此目的，设置 `friendly` 或 `pragmatic` 可以替换先前的 `none` 设置。更改该设置不会重写线程现有指令，也不会改变显式提供的基础指令。旧的 `features.personality` 标志被忽略。

# MCP 服务器启动

`mcpServer/startupStatus/updated` 报告每个服务器的启动状态。在 `ready` 或 `failed` 时，`durationMs` 给出该服务器启动尝试的耗时毫秒数，即使通知一起到达。没有新测量值时（包括复用连接、`starting` 和 `cancelled`）为 null。较旧服务器省略该字段。

# MCP 服务器能力

`mcpServerStatus/list` 在 `full` 和 `toolsAndAuthOnly` 两种详情模式下都为每个已初始化的 MCP 服务器返回 `serverCapabilities`，包括线程作用域读取。这是服务器声明的 MCP 能力对象，包括其 `extensions` 映射。当连接尚未成功初始化时为 null；能力绝不从工具推断，也不从共享目录缓存复制。

传入 `serverName` 以仅发现该服务器。带 `threadId` 时，请求会在任何待处理的运行时刷新后复用线程当前的 MCP 连接和工具目录；随后发现只等待该服务器。不带 `threadId` 时，发现会为所选服务器创建连接。未知名称返回空页。省略 `serverName` 保留完整清单发现。

# MCP OAuth 登录

`mcpServer/oauth/login` 只返回 HTTP(S) 授权 URL。使用其他 scheme 的授权端点会在客户端注册或 URL 返回前失败。

# 线程回滚

`thread/rollback` 已从 API 移除，包括其请求和响应类型。请求使用通用的未知方法拒绝路径。分页线程请改用 `thread/revert`。

现有 rollout 可能包含历史 `ThreadRolledBack` 事件。它们的回放和迁移仍受支持，以便恢复、读取和 fork 这些线程时保留幸存历史。这种磁盘兼容性不需要恢复对新 `thread/rollback` 请求的支持。

# MCP 配置重载

当已加载线程拒绝刷新后的企业策略时，`config/mcpServer/reload` 返回错误。被拒绝的线程保留其先前配置层并在其中禁用企业 MCP。其他计划中的线程刷新会在报告拒绝前处理，因此错误并不意味着没有应用变更。请在重试重载前修正策略。

# 企业登录

使用直接配置的服务器的 `name` 及其已连接的 `threadId` 调用 `mcpServer/oauth/login`。打开返回的 `authorizationUrl`，并按 `loginId` 匹配 `mcpServer/oauthLogin/completed`。开始另一个企业登录会取消先前的尝试，并等待其回调监听器关闭。使用 `account/login/cancel` 显式取消。成功后启动新会话以使用已保存的授权。

# 账户身份

`account/read` 在 `account` 旁边返回可空的 `userId`。对于 ChatGPT 和个人访问令牌会话，这是来自已认证账户元数据的规范 ChatGPT 用户 ID（如果可用）。仅 API 和已登出会话返回 `null`。该 ID 与响应其余部分属于同一账户快照。客户端还应接受较旧 app server 缺失该字段。PAT 会话继续从 `getAuthStatus` 返回不带 bearer token 的结果。

实验性 `account/voiceSettings/read` 方法返回选定的 ChatGPT 语音以及可用的语音 ID 和显示名称。向 `account/voiceSettings/write` 传入 ID（如 `{ "voice": "juniper" }`）以保存它。两个方法都使用已连接 app-server 的 ChatGPT 账户，包括客户端连接到远程主机时。

# 选定工作区路由

`account/securitySetup/read` 为保存的 ChatGPT 登录返回可选的、由后端拥有的安全提醒。返回的 notice 包含其账户和用户 ID；客户端必须在账户变更后丢弃它，并在渲染前校验其文案和操作 URL。不符合条件、不可用和超时的读取返回 `notice: null`。较旧的 app-server 可能不支持此可选读取。

实验性 `account/read.workspaceRouting` 响应字段返回所选 ChatGPT 工作区的 `chatgptAccountId`、解析后的 HTTPS `backendOrigin` 以及后端提供的 `accountRoutingOverride`。路由值为 `us`、`us_cr` 或显式的 `NO_CONSTRAINT` 值。仅 API 和已登出账户返回 `null`，无需 `accounts/check`。

App-server 在启动时为保存的 ChatGPT 登录发现路由，并在新登录或工作区切换时发现。在 requirements 和路由就绪后，它会发送现有的 `account/updated` 通知。新初始化的连接也会在保存的工作区路由就绪后收到此通知，包括发现已在连接初始化前完成的情况。当已认证所有者代际未变化时，此初始通知携带 `reason: "workspaceRoutingReady"`。登录、登出和工作区切换通知携带 `reason: null`。客户端随后重新读取 `configRequirements/read` 和 `account/read`。没有选定工作区 ID 的保存 ChatGPT 凭据保留其账户信息并返回 `workspaceRouting: null`；app-server 不会从后端的默认账户猜测工作区。对选定工作区的发现失败（包括较旧后端缺失或 null 字段）会返回 `account/read` 错误。它们绝不会产生成功的无限制结果。后续读取会重试失败的发现。登出会清除缓存的路由，且来自较早认证所有者的结果会被丢弃。同一已知用户和工作区的令牌刷新会使缓存路由失效，但不会取消发现或导致登录失败。发现后会重新加载配置；变更的后端、模型 provider 或必需后端会拒绝结果，以便下一次读取针对当前配置进行发现。账户通知在等待出站队列容量后会重新检查认证所有者代际。被取代的登录尝试会发出失败的 `account/login/completed` 事件，而不是静默丢弃完成。通知保持为快照：客户端重新读取当前账户和 requirements 状态，而不是将排队的通知视为授权。

路由按 scheme、host 和有效端口比较 origin，忽略 API 路径。必需的 `chatgpt_base_url` 必须与发现匹配；如果两者都未提供 origin，`NO_CONSTRAINT` 使用配置的 base URL。

Responses HTTP（包括压缩）和 WebSocket 会等待发现并保留 API 路径。Guardian v2 分类器 HTTP 和池化 WebSocket 使用相同路由。HTTP 重定向会被拒绝。`us` 和 `us_cr` 设置 `X-OpenAI-Account-Routing-Override`；`NO_CONSTRAINT` 省略它。

API 密钥和显式外部认证 provider 绕过发现。自定义 ChatGPT 认证目标在被视为独立之前需要发现。更改与工作区绑定的线程的 bootstrap origin 需要新线程。

## Windows 沙箱实现选择

`windowsSandbox/setupStart` 仅适用于旧版 `elevated` 和 `unelevated` 后端。选择 MXC 时 `windowsSandbox/readiness` 报告 `ready`，使客户端不提供旧版 setup。`allowedWindowsSandboxImplementations` 要求仅管理旧版后端，不限制 MXC。其 `mxc` 枚举成员为线上兼容性保留但不发出。非 Windows 宿主报告 `notConfigured`。

MXC 使用标准的 `command/exec` 流式和进程控制路径，包括启用 `tty` 时的 ConPTY。缓冲旧版 Windows 沙箱对进程控制和自定义输出上限的限制不适用于 MXC。

### 网关 OAuth 登录

provider 可以通过浏览器 OAuth 或凭据导出命令获取其网关 token。带有网关登录 UI 的客户端设置 `initialize.capabilities.explicitGatewayOauth: true`，完成初始化，并在发送已认证请求（包括启动时的 `model/list` 和推理请求）之前成功调用 `account/gatewayOAuth/read`。在每个新连接上重复此探测。仅成功的 `initialize` 不能确认支持：较旧服务器可能忽略未知能力并保留自动浏览器登录。

对 `account/gatewayOAuth/read` 和 `explicitGatewayOauth` 的支持同时引入，因此成功读取即确认支持，即使 `required` 为 `false` 或 `status` 为 `notReady`。返回的状态决定是否需要登录；它独立于能力检查。如果探测因方法不受支持而失败，则要求升级服务器。其他错误和超时也会使已认证请求保持阻塞，直到探测成功；不要静默回退到自动登录。

启用显式登录后，app-server 会刷新现有凭据，但只有 `account/gatewayOAuth/login` RPC 会启动浏览器授权。需要登录的请求会立即失败，以便客户端提供该流程。

配置 `[model_providers.<id>.gateway_oauth.credential_export]` 以便在首次使用时从命令获取网关访问令牌。设置 `command`、可选 `args` 和可选 `timeout_ms`（默认 30000）。命令向 stdout 打印一个访问令牌。Codex 将其缓存在内存中，并应用配置的网关 header 或 cookie。在 `credential_export` 与 OAuth 设置（如 `authorization_url`、`token_url`、`client_id`）之间二选一。如果命令失败，请求返回导出错误。请使用直接的推理和目录 URL，因为命令凭据要求同源目录访问并拒绝 HTTP 重定向。在推理 HTTP 401 或 WebSocket 升级被拒绝且状态为 401 后，Codex 会清除缓存的导出，并为重试重新运行一次命令。

省略该能力或设为 `false` 的客户端（包括 TUI）在初始化后保留自动浏览器授权。启动时的凭据读取无法在初始化前打开浏览器。显式选择启用在同一进程内使用相同 home 和网络配置的网关管理器之间共享，且不能被之后省略该能力的连接撤销。

- `account/gatewayOAuth/read` 返回选定的 `providerId`、`providerName`、`required`、`supportsDeviceAuth`、`status` 和 `error`。`required` 表示此 provider 使用网关 OAuth，包括已登录时。使用凭据导出器时，`required` 为 false 且 `status` 为 null。此读取不会刷新 token 或打开浏览器。`supportsDeviceAuth` 表示已配置设备授权端点。较旧服务器省略此字段。`notReady` 表示凭据未就绪。`succeeded` 表示保存的凭据在本地可用，而不是已验证网关请求。读取会观察到共享同一 home 的另一进程保存的可用替换凭据。
- `account/gatewayOAuth/login` 启动浏览器授权，并在保存凭据后返回 `{"prompt": null}`。需要 OpenAI 认证的 provider 需要先有主账户。登录活动期间第二次登录请求会失败。发起连接会收到带 `authUrl` 的 `started` 通知；客户端必须在能访问服务器回调端口的浏览器中打开该 URL。传入 `deviceAuth: true` 使用设备授权。如果保存的凭据可以复用或刷新，`prompt` 为 null。否则在批准前返回带 `verificationUrl`、`userCode` 和 `loginId` 的 `prompt`。尝试成功或失败时，发起连接会收到带该登录 ID 的 `account/gatewayOAuth/changed`。登录要求连接接受这些通知。
- `account/gatewayOAuth/cancel` 取消调用连接的登录，并在活动登录释放其槽位后返回 `{}`，使客户端可以立即开始另一次登录。关闭该连接也会取消其登录并释放回调监听器。取消会使待处理登录请求失败。
- `account/gatewayOAuth/changed` 报告 `notReady`、`started`、`succeeded` 或 `failed`，以及可选的 `error`。通知标识每个共享已变更网关凭据的已配置 provider，即使它不是当前默认值。客户端可以在连接时以及更改配置后读取就绪状态。通知遵循标准的逐连接 `optOutNotificationMethods` 设置。这些载荷绝不包含访问令牌、刷新令牌或设备授权凭据。

Read 和 login 接受可选的 `modelProvider`，例如 `{"modelProvider": "my_gateway"}`。省略参数、null 参数以及省略或 null 的选择器使用当前 provider。显式选择器使用启动时加载的 provider 定义，并在读取凭据前根据当前受管理 provider 策略检查。未知或被禁止的 provider 返回错误，而不回退到当前 provider。登录在整个尝试期间保持所选 provider，即使默认值发生变化。Cancel 不接受参数，取消调用连接的活动登录，无论其 provider。状态通知包含 `providerId`。浏览器登录期间，推理请求会立即失败，并可在登录成功后重试。

`model/list` 在返回缓存模型前也会检查网关认证。如果认证失败且目录的 provider 与当前配置不同，它会要求客户端重启 Codex，使目录和网关登录使用相同的 provider。

## 应用网络策略

应用策略使用与 agent 网络 requirements 相同的托管 TOML 合并：更高优先级层覆盖冲突值（包括 `enabled` 和每个域权限），同时保留不冲突的域条目。省略的值从更低层继承。合并后，存在的网络块默认 `enabled = true` 且域映射为空，意味着不允许任何外部目标。生效的 `enabled = false` 禁用应用目标策略。
域键是精确的 ASCII 名称，合并前规范化为小写且不带尾点；通配符、URL、端口、无效权限和重复规范化名称会被拒绝。
App-server 在路由解析或连接工作之前对其 HTTP 和 WebSocket 流量执行这些规则，包括重定向和复用客户端。允许条目仅允许到该确切主机的 HTTPS 或 WSS。Agent 网络 requirements 仍单独保留在 `network` 中。

App-server 在显式配置或账户重载时重新加载生效的 requirements。重载时发现的本地变更或读取失败会撤销活动请求；未变化的 requirements 保留它们。策略加载失败会阻塞流量，直到 requirements 成功加载。无效的请求或项目配置不会撤销无关流量。账户变更会撤销未完成请求以及保留前一个账户授权的客户端。
策略更新还会停止发往新拒绝目标的活动请求。限定的认证和 requirements 发现客户端在工作区策略加载期间使用本地 requirements 和精确端点 URL。仅 API 密钥的部署不会发现 ChatGPT 工作区 requirements。

在限制适用期间，不执行目标检查的 SDK 传输会被禁用，包括 OTLP 导出器和 AWS 凭据发现/签名。受支持的 HTTP、WebSocket 和 code-mode gRPC 请求使用共享目标检查。用户导向的 Git、SSH、shell 和其他子进程流量保留其现有执行和沙箱策略。

### 启动期间配置服务器登录

`codex app-server --print-startup-config` 在不启动 app server 的情况下读取 requirements。如果必需的配置服务器使用 OAuth 且需要新授权，该命令以错误退出，其 `data` 包含 `"reason": "configServer"` 和 `"action": "configServerLogin"`。

要在启动和登录之间共享 OAuth 发现，请启动 `codex app-server --startup-oauth` 并发送 `{"id":0,"method":"configRequirements/read"}`。结果是常规 requirements 响应，额外包含 `appServerVersion` 字段。该辅助程序执行相同校验并报告与 `--print-startup-config` 相同的错误。

此专用 stdio 连接每行接受一个 JSON 请求，无需 initialize 握手。每个回复都会回显字符串或整数请求 ID。
如果读取报告 `configServerLogin`，请保持连接打开。

1. 用户选择登录后，发送 `{"id":1,"method":"account/gatewayOAuth/login","params":{"target":{"kind":"configServer"}}}`。辅助程序从本地托管 requirements 解析目标。
2. 在此管道上，`account/gatewayOAuth/changed` 发送带浏览器交接信息的 `{"target":{"kind":"configServer"},"status":"started","authUrl":"..."}`。在用户桌面打开该 URL。Rust 负责回调、令牌交换和凭据存储。
3. 原始登录请求保持待处理，成功时返回 `{"prompt":null}`，失败时返回错误。若要取消，发送 `{"id":2,"method":"account/gatewayOAuth/cancel"}`。关闭 stdin 也会结束待处理尝试。
4. 成功后，在同一管道上再次发送 `configRequirements/read`。辅助程序使用保存的凭据重新加载策略，如果服务器和代理设置仍然匹配则复用 OAuth 发现。关闭管道，只在验证 requirements 后继续。较旧客户端仍可在登录前后使用一次性命令。

# 条目历史锚点

实时通知和轮次历史返回相同的 `ThreadItem`。每个条目在 `type` 和 `id` 旁边有 `startedAtMs` 和 `completedAtMs`。每个时间戳为 Unix 毫秒，或在生产者未记录时为 `null`。读取较旧服务器的客户端也可能遇到省略这些字段的条目。

`thread/items/list` 接受可选的、可空的 `cursor`：来自之前响应的不透明字符串，或条目锚点（如 `{"type":"item","itemId":"item-123"}`）。条目锚点按请求的分页顺序严格从该条目之后恢复：升序（默认）返回更新的条目，降序返回更旧的条目。它要求非空 `turnId`；否则请求返回无效参数（`-32602`），消息为 `turnId is required when cursor is an item anchor`。
该条目必须属于线程可见历史中的该轮次。空、未知和作用域外的条目 ID 返回无效参数（`-32602`），消息为 `cursor.itemId does not identify an item in the requested history scope`。
省略或 null 游标保留正常的第一页行为。使用返回的不透明字符串 `nextCursor` 继续锚定页；响应字段和 `backwardsCursor` 语义不变。

实验性客户端可以带 `turnId` 请求 `"deferOutput": {"commandExecution": true, "mcpToolCall": true}`。每个选项独立应用于有记录完成时间的条目，默认为 false。服务器忽略未知选项。

- `commandExecution` 对退出码为零且保存输出非空的成功命令返回 `item.aggregatedOutput: null`。
- `mcpToolCall` 对输出非空且完全由纯的、无注释文本块组成的成功工具调用返回 `item.result.content: []`。带 app 资源 URI 或 UI、结果元数据、结构化内容、非文本块，或以 JSON 对象、数组或 Markdown 围栏开头的文本的调用保留完整结果。输出延迟时 connector 身份仍保留在条目上。内置 `codex_app` 服务器也保持其结果内联，因为 Desktop 将这些调用渲染为原生工具，包括终端读取。

两种形式都设置 `outputDeferred: true`。使用带轮次和条目 ID 的 `thread/items/read` 检索保存的输出。对于超过 64 KiB 历史限制的 MCP 结果，这会返回完成时保存的有界预览。

## 工作区切换（实验性）

对于受管理的 ChatGPT 登录，`accountSession/list` 返回该登录及其所选工作区的不透明 `sessionId`。设置 `refreshWorkspaceMetadata` 以获取用户成员资格。

使用该 `sessionId` 和目标工作区的 `accountId` 调用 `accountSession/switch`。Core 检查成员资格、停止已加载线程、交换会话令牌并验证新工作区的路由。成功切换后，客户端会收到已卸载线程的 `thread/closed` 和 `account/updated`。选择当前工作区会使其线程继续运行。

服务器在刷新时记住所选工作区。如果路由验证失败，Core 会在相同凭据仍然有效时尝试恢复先前的工作区。

能打开浏览器的客户端可以传入 `allowBrowserLogin: true`。如果工作区需要 SSO，响应包含 `loginId` 和 `authUrl`。打开该 URL 并等待 `account/login/completed`。浏览器可以复用现有 SSO 会话。Core 仅接受请求登录和目标工作区的回调。通过 `account/login/cancel` 取消以保留当前工作区。政府工作区需要单独登录。

# 模型 provider 配置

使用 `modelProvider/list` 和 `{}` 列出 OpenAI 以及有效配置（包括 requirements）中 `[model_providers.<id>]` 下显式定义的 provider。客户端可以通过 `settings.type === "customGateway"` 过滤完整列表。`defaultProviderId` 报告选定的默认值，即使它没有 provider 表。`canChangeDefault` 考虑必需选择和更高优先级覆盖。

每个条目包含 `id`、`name`、`canEdit`、`baseUrl` 和 `settings`。共享 `baseUrl` 包含已配置的端点覆盖，包括 Bedrock 和 GCP。未设置或不适合显示时为 null。`settings.type` 字段选择 provider 特定字段。

- `openai` 没有额外设置。
- `bedrock` 对两种 Bedrock provider 都包含 `profile` 和 `region`。
- `gcp` 包含 `projectId`、`location` 和 `credentialFile`。最后一个字段是服务器宿主上的路径。
- `customGateway` 包含 `auth` 对象。模式 `none` 没有其他字段。模式 `environmentVariable` 在 `envKey` 中包含变量名。模式 `externallyConfigured` 包含可空的 `envKey`，并表明网关形式无法完全表示认证。编辑其他字段时请保留此认证。

设置包含继承值，未设置的可空字段使用 null。凭据值从不解析。

`canEdit` 表示在活动用户层中至少有一个受支持的配置字段可以更改。受支持的内置字段为 Bedrock 的 AWS profile/region 和 GCP 的 project/location/credential file。自定义 provider 在适用时支持 name、URL 和环境变量认证。单字段写入仍需验证。较低优先级定义可以被覆盖；必需定义为只读。当用户配置被忽略时两个能力都为 false。该标志不确立凭据有效性，也不确立同时选择默认 provider 的设置流程会成功。
`account/bedrock/setup` 默认选择 Mantle；传入 `providerId: "amazon-bedrock-runtime"` 选择 Runtime。直接编辑必须使用所选 provider 的配置路径。

使用 `modelProvider/config/write` 并带上带标签的 `settings` 补丁。要创建自定义网关，发送 `type: "customGateway"`、`name` 和 `baseUrl`。省略 `providerId` 或传 null 以分配 ID。要编辑现有网关，在 `settings` 中包含其 ID。

```json
{
  "settings": {
    "type": "customGateway",
    "providerId": "team",
    "name": "New name",
    "envKey": null
  }
}
```

Bedrock 分支要求 `amazon-bedrock` 或 `amazon-bedrock-runtime`，并接受 `profile` 和 `region`。此补丁只更改运行时区域。

```json
{
  "settings": {
    "type": "bedrock",
    "providerId": "amazon-bedrock-runtime",
    "region": "us-east-1"
  }
}
```

GCP 分支要求 `gcp`，并接受 `projectId`、`location` 和 `credentialFile`。此补丁清除 credential-file 覆盖。

```json
{ "settings": { "type": "gcp", "providerId": "gcp", "credentialFile": null } }
```

省略的补丁字段保留其值。将 `region` 等可空字段设为 `null` 会移除其用户层覆盖，使任何继承值生效。提供的名称必须是字符串。受支持的内置 provider 即使不在列表中也可以接受第一次覆盖。自定义网关可以与内置 provider 共享显示名称，但选择内置行为的名称除外（`OpenAI`、`Amazon Bedrock`、`Amazon Bedrock Runtime` 和 `Google Cloud Vertex AI`）。内置 provider ID 保持保留。

只发送已编辑的配置字段。摘要中的 null `baseUrl` 可能意味着端点已被脱敏。当 `settings.auth.mode` 为 `externallyConfigured` 时（包括带内嵌凭据的端点），对 `envKey` 的写入会被拒绝。其他编辑会保留未暴露的认证、header、查询参数和命令，包括更改端点时。每个提供的字段必须可写。新的用户层自定义覆盖会保留继承名称，因为自定义 provider 表需要名称。

响应为 `{ "provider": ModelProviderSummary }`，使用与 list 相同的安全摘要。没有公共版本 token。同一 app-server 内的 provider、值和批量写入共享配置队列：对某个字段的最后写入获胜，同时保留省略的兄弟字段。补丁应用时不检查预期版本。响应汇总已保存的配置。

保存不会选择默认值、进行认证或联系 provider。请使用 setup RPC 进行认证和选择。保存 `model/list` 使用的 provider 会在下次访问时使其目录失效。现有线程保留其配置。

# GCP provider 账户

实验性 `account/gcp/setup` 方法配置内置 Vertex AI provider。

- `projectId`（必需）— Google Cloud 项目 ID。
- `location`（可选）— 默认为 `global`。
- `credentialFile`（可选）— app-server 宿主上凭据文件的绝对路径。省略或传 `null` 以清除活动用户配置中保存的路径并使用 Application Default Credentials（ADC），包括 `GOOGLE_APPLICATION_CREDENTIALS`。

如果活动 profile 从基础 `config.toml` 继承 `model_providers.gcp.credential_file`，清除 profile 自己的设置会再次暴露基础路径。Setup 会返回错误而不保存变更。要使用 ADC，请从错误中指定的文件移除继承设置并重试。

Setup 使用请求的项目和位置确定 Vertex AI 端点。如果另一个配置层仍提供 `model_providers.gcp.base_url` 或与请求冲突，setup 会失败。获取访问令牌后，setup 清除活动用户配置的 `base_url` 覆盖，保存设置并选择 GCP。它返回 `{}`。下一次 `model/list` 会重新加载目录。`account/read` 报告 `{ "account": { "type": "gcp" }, "requiresOpenaiAuth": false }`。请使用模型请求验证 Vertex 模型访问。

凭据失败包含 `error.data.reason`。

- `gcloudNotInstalled` — app-server 在其 PATH 上找不到 `gcloud`。
- `credentialFileInvalid` — 路径无效或文件不可读。对于默认 `gcloud` 认证，setup 还会检查包含非空字符串 `type` 的 JSON 对象。
- `authCommandFailed` — 令牌命令失败，包括 ADC 缺失或令牌刷新失败。

对于个人登录，用户可以在 app-server 宿主上运行 `gcloud auth application-default login` 并重试 setup。

## 托管 OpenTelemetry 配置

`configRequirements/read` 暴露托管的 `otel` 设置。`config/read` 将这些设置应用到有效配置，并省略托管字段的普通 origins。与托管设置重叠的配置写入会被拒绝。

导出器 header 值在有效配置、来源层、托管 requirements 和写入覆盖元数据中都会被脱敏。运行时导出器保留原始值。

系统 `requirements.toml` 文件或 MDM requirements 载荷可以设置 `otel.headers_helper` 及其可选的 `otel.headers_helper_refresh_interval_ms`。请将 helper 和每个应接收其 header 的 OTLP HTTP 导出器放在同一 requirements 层中。如果另一层替换了某个导出器，该导出器使用自己的已配置 header。

将托管 helper 设为可执行文件的绝对路径，例如 `/opt/company/bin/otel-auth`。将其安装在管理员控制的目录中，并授予 Codex 用户执行权限。Codex 直接启动该可执行文件，以父目录作为工作目录。相对路径会使托管 requirements 无效。如果可执行文件缺失或无法运行，Codex 会发出警告，并暂停依赖其 header 的导出，直到刷新成功。

**Rollout。** 在策略中启用任一键之前，先安装 helper，并将目标客户端升级到支持托管 requirements 中这两个键的版本。较旧客户端可能会在启动时拒绝 requirements，即使它们在普通配置中支持该 helper。对于混合设备群，请只针对已升级设备。

**回滚。** 移除两个托管键，并确认每个设备都已收到更新后的策略，然后再降级其客户端或卸载 helper。

托管 span 属性和 tracestate 元数据包含在有效配置和 requirements 读取中。非托管元数据仍可写。

Tracestate requirements 会合并每个成员内的单个字段。例如，要求 `otel.tracestate.vendor.tenant` 会保留普通的 `vendor.region`。只有必需字段及其祖先的编辑受到保护；兄弟字段保留其 origins 并保持可写。
