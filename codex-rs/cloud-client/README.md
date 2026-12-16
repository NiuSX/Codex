# Codex 云客户端

基于 HTTP/2 原生 ThreadService gRPC 的可复用 Rust 客户端，不依赖 TUI、常规 app-server 或私有 monorepo。本切片支持 `Resume` 和实时 `Attach`。它不使用 HTTP `/grpc` JSON 网关。

调用方提供受信任的原生 gRPC 源（scheme/host/port，无路径）、ChatGPT bearer token、选定的账户 ID 以及配置好的 `HttpClientFactory`。除直连回环 HTTP 且使用不受限、非托管 factory 的情况外，必须使用 HTTPS。此例外会绕过代理以将明文凭据保留在本地。对于 HTTPS，共享 HTTP 客户端提供代理、自定义 CA 和网络策略处理；重定向会被拒绝。Tonic 提供 gRPC 帧格式、protobuf 编码、消息大小限制（64 MiB）以及状态/trailer 处理。在加载凭据之前绑定 factory 策略；在登录/账户变更时重建。

`ResumeRequest.wait = false` 确认的是准入而非就绪。本 crate 从不重试请求：超时或断开连接可能使工作已经处于准入状态。`Attach` 不提供历史快照或重放保证。丢弃它只会断开连接，不会停止线程或回应审批。流在首次错误后结束。Resume 和 Attach 建立连接的本地截止时间为 150 秒；实时流没有空闲截止时间。建立连接时不会发送会让健康流过期的 gRPC deadline。

`Event::Transcript` 解码选定的文本、命令输出、补丁和轮次更新。它会验证线程 ID 并暴露已解码字段。轮次更新包括开始时间、完成时间以及（服务器提供时的）持续时间。其他通知和服务器请求保持为不透明的 protobuf 载荷，保留未知字段。它们不是 ProtoJSON 或 app-server JSON-RPC。原生状态码、消息和二进制详情可显式获取；凭据、事件和错误诊断信息会脱敏。条目生命周期更新报告受支持的消息、命令和文件变更摘要。Agent 消息摘要即使文本为空也会保留结构化问题。不支持的条目类型保持不透明。审批回复和重连属于后续切片。

`wire.rs` 中的最小信封和 `ResumeRequest` 映射 ThreadService 字段编号；构建本 crate 不需要 monorepo 检出或 protobuf 编译器。

通过环境提供 `CODEX_CLOUD_ACCESS_TOKEN` 和 `CODEX_CLOUD_ACCOUNT_ID`，然后在 `codex-rs` 下运行此独立消费者：

```sh
cargo run -p codex-cloud-client --example attach -- "$CODEX_CLOUD_GRPC_ENDPOINT" "$CODEX_CLOUD_THREAD_ID"
```

使用现有已授权的线程和原生 gRPC 源。不假定任何生产 URL。公共原生入口是 rollout 假设，未被 fixture 测试证明。此变更不会向 registry 发布包。

历史读取使用原生 `ListTurns`（存储的轮次元数据）和 `ListItems`（单个轮次或整个线程）。调用返回单页，包含前进/后退不透明游标，保留服务器顺序并保留原始响应和行。使用相同账户、线程和过滤条件复用游标。保持排序顺序使用 `next_cursor`，反向使用 `backwards_cursor`。调用从不自动分页或重试。具有未知变体或命令来源的条目仍保留在页中，但没有类型化摘要。

历史页和 Attach 没有共享修订或重放游标。页不是原子性的历史/实时边界，时间戳也不是事件偏移量。不要将缓冲的增量追加到获取的快照上：快照可能已包含该文本。完整条目快照可以替换匹配的账户/主机/线程/轮次/条目身份；它们不得创建重复的 transcript 行。断开连接、未类型化的恢复通知和不确定的重叠需要重新加载权威历史。本 crate 暴露读取原语；在声称无损恢复或实时/历史协调之前，仍需协调的重同步/显示状态机。

`add_user_message` 使用线程现有配置提交有序的文本和图片部分。使用 `UserMessageInput::Text` 或 `UserMessageInput::Image`，配合 `ImageReference::Url`（仅内联 data URL）或 `ImageReference::FileId` 以及可选的 `ImageDetail`。支持纯图片输入；本地路径必须由调用方在提交前转换。URL 前缀不区分大小写，且必须包含非空数据；HTTP 图片 URL 会在本地被拒绝，因为后端会忽略它们。File ID 必须非空白。包含图片的请求有 3.75 MiB 的编码信封上限，在 CCA 的 4 MiB 转发限制下预留 256 KiB。纯文本保留 64 MiB 的编码消息限制。文本部分通过 `UserMessageTextElement` 携带可选的 UTF-8 字节范围；空范围列表保留纯文本线上编码。用户消息摘要为文本和图片回显都保留有序内容和客户端 ID。

显式选择 `StartIfIdle`、`Steer` 或 `Queue`；准入结果区分 started、steered、duplicate 和 queued。为每个逻辑输入持久化一个唯一的客户端消息 ID，并在协调不确定的提交时保持不变。成功意味着准入，而非完成。`interrupt_turn` 针对单个线程/轮次，不会停止线程或删除排队输入。重复准入仅在提供时暴露原始轮次 ID。其线上轮次状态由后端合成，并不描述当前生命周期状态；应重新加载历史或观察 Attach，而不是把回执当作活跃轮次。

`MutationError::InvalidRequest` 表示本地校验在发送前拒绝了请求。`OutcomeUnknown` 保留源错误：即使是服务器错误也可能发生在准入之后，因此仅凭状态码无法证明被拒绝。格式错误的成功响应和不匹配的响应 ID 同样是不确定的。不会自动重试；丢弃挂起的调用不会撤销远程工作。在决定另一次尝试是否安全之前，请先与服务器状态协调。其他输入类型、配置覆盖和自动化结果协调尚未实现。

attach 示例接受两个可选的附加参数，用于在 attach 后显式发送一条消息：持久化的客户端消息 ID 和文本。它使用 `StartIfIdle`，在准入期间排空事件，并且只打印脱敏后的事件类别：

```sh
cargo run -p codex-cloud-client --example attach -- "$CODEX_CLOUD_GRPC_ENDPOINT" "$CODEX_CLOUD_THREAD_ID" "$CODEX_CLOUD_MESSAGE_ID" 'Explain this project'
```

`prewarm_default_thread` 在默认托管云环境中准备一个普通编程线程，可选择模型/provider。它返回原生的线程身份和已解析设置，无需单独的激活 RPC。服务在准入第一条用户消息时使线程可被发现。服务拥有执行器选择和路径；调用方不提供本地 cwd、工作区根、自定义配置或 Aeon 模式。此 API 不请求临时线程。Prewarm 只发送一次；超时、断开连接或格式错误的响应可能留下一个已准备好的线程，而调用方没有收到其身份。不会自动重试或清理。
