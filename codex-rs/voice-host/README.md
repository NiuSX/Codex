# 私有语音辅助进程基础

`codex-voice-host` 为拟议的内置语音进程建立继承管道的生命周期，并负责 WebRTC 协商和按需启用的本地设备。它不会在 TUI 中启用语音。现有 CLI 保持不变。

帧格式为大端 u32 长度，后跟最多 128 KiB 的 JSON。SDP 限制为 64 KiB，并在诊断信息中脱敏。父进程在收到 `ready` 之前发送带协议版本 `1` 和辅助进程确切 `buildCommit` 的 `hello`。然后发送 `close` 并在进程退出前收到 `closed`。在 `ready` 之后，父进程可以发送一次 `initializeRuntime`。`runtimeReady` 表示物理包中的 GStreamer 库和七个显式插件已初始化；它不表示音频会话已启动。缺少或无效的运行时文件会导致辅助进程直接退出，不返回就绪响应，也不输出原始原生诊断信息。如果初始化失败或超过截止时间，客户端会终止辅助进程。未知字段、不兼容构建、无效顺序和超大帧都会失败关闭，且不回显输入。即使主 worker 无法推进，EOF 也会导致退出。

在 `ready` 之后，`startTransport` 收集 `offer`；`applyAnswer` 仅在有序的 `oai-events` 通道打开时返回 `transportReady`。这可以在未进行原生音频初始化的情况下运行，并不确立音频就绪状态。协商有截止时间；`close` 在确认退出前拆除对端。UDP 和 TCP 对端测试使用真实 socket，不需要后端或音频设备。

在原生初始化和传输协商之后，`openDevices` 打开默认麦克风和扬声器，初始为静音和抑制状态。`setAudioControls` 会使旧的排队音频失效。设备错误或队列溢出会终止辅助进程。启动回调在 worker 服务开始之前只发送静音，不收集参考数据。取消静音后，采集会等待下一个回调的设备时间戳，并拒绝在此之前采集的缓冲区，包括跨越该截止点的缓冲区。这可能会丢弃语音起始部分；它依赖后端的时间戳估计，并不能确立精确的物理静音边界。在 Linux 上，两条流的目标是 48 kHz 下 80 ms，其他采样率下 50 ms。其他平台目标为 10 ms。两者都保持在设备支持范围内以及 8,192 帧的队列预算内。未知或不兼容的范围会被拒绝；不会回退到无界默认值。后端可能交付比请求更小的回调，因此采集和渲染参考数据会在回调之间将样本打包进完整的 256 帧队列槽位，且不进行分配。每个块保留其最旧样本时间戳。部分块会在代际变化或被拒绝的采集回调时丢弃，包括静音以及无效或倒退的采集时间戳。打包后保留的样本少于 256 个（48 kHz 下 5.33 ms；8 kHz 下 32 ms）；交付还需等待下一个回调。扬声器渲染保持即时。选定的回调必须为打包和 5 ms 服务间隔留出余量，确保采集在 1 秒时变为陈旧。队列的样本容量必须覆盖超过该服务间隔。处理延迟仍可能导致队列溢出。在设备打开之前，worker 阻塞在命令上而不是轮询。`devicesOpened` 仅确认设备已打开。采集现在使用 Rubato 重采样、Sonora 回声/噪声/增益处理，并在发送 RTP 前进行 20 ms Opus 编码。静音会重置保留的采集历史，并拒绝延迟的取消静音前缓冲区。接收/解码流水线和 TUI 连接仍属于后续阶段。

采集编码器使用 `opus 0.4.0` 及其内置的 `opusic-sys` 构建，需要 CMake 和 C 编译器。这与运行时的解码器 Opus 副本相互独立；最终的符号绑定和打包验证必须覆盖两个副本。

Cargo Linux 构建需要 pkg-config 可发现的 ALSA 开发输入（例如 Debian/Ubuntu 上的 `libasound2-dev`）。Bazel 通过 `alsa-sys` 使用声明的 `alsa_lib` 源码目标；macOS 使用 CoreAudio，Windows 使用 WASAPI。CPAL 及其原生链接输入仅属于辅助进程。要产出可发布的 Linux 发行版，仍需准备好的 ALSA SDK/运行时/配置闭包；源码构建成功并不等同于此打包证明。

Bazel 会使用 `STABLE_GIT_COMMIT` 为二进制打戳。Cargo 构建器必须提供相同的变量；未打戳的源码构建会通过 `--build-commit` 报告 `dev`，且不属于可分发构建身份。客户端/控制 crate 没有原生音频依赖。`VoiceHost` 只解析物理包中的 `codex-resources/voice/bin/codex-voice-host[.exe]`，过滤子进程环境，并通过 `codex-utils-pty` 负责进程清理。其运行时必须保持存活以回收被丢弃的辅助进程；显式 `close` 会等待进程退出。

对于私有可行性产物，`third_party/voice/assemble_package.py` 会将现有已验证包复制到新的输出目录并添加辅助进程。需提供 `--package`、`--helper`、`--voice-target`、`--build-commit`、`--output` 以及 `--runtime <prepared-runtime>`。Linux MUSL 应用需要同架构的 GNU 辅助程序；其他目标必须匹配。包版本必须以 `+<build-commit>` 结尾。manifest 记录声明的构建来源和文件哈希，而非认证或二进制架构证明。所需的运行时包括平台准备器选定的库以及辅助进程旁边的 `runtime.json`。组装器检查目标、固定的源码 manifest、插件列表、相对路径和文件哈希，然后再次检查复制后的哈希。它在 macOS 上保留 `lib/` 和 `plugins/`，在 Linux 上保留 `lib/` 和 `lib/gstreamer-1.0/`，在 Windows 上保留共享的 `bin/`。未列出的文件不会被复制。包 manifest 记录每个包含的运行时文件以及未改动的运行时凭据。

仅组装辅助进程已不再受支持：原生绑定要求在辅助进程进入 `main` 之前（包括生命周期调用）就具备共享库。

此流程接受开发运行时凭据，而非经过认证的发布。它不会重复原生加载器检查，也不会确立对构建输入的信任。辅助进程只打开物理打包路径。父进程将 GStreamer 搜索路径固定为空，禁用注册表更新/fork，并将其注册表指向操作系统空设备。Windows 加载仅使用 DLL 所在目录和 System32。原生库会一直保持加载直到辅助进程退出，即使只完成部分初始化，因为 GStreamer 会注册进程全局回调。小型私有 C ABI 引导层不会向父进程暴露原生指针，也不会将原生库链接进普通 Codex。现有的 `libloading` 依赖提供操作系统加载能力。媒体/隐私控制、完整媒体绑定层和实际音频证明仍属于集成阶段；打包生命周期调用需要准备好的运行时。

默认忽略的 `packaged_runtime` 集成测试使用为宿主平台准备的真实库。在 `codex-rs` 下运行 `CODEX_TEST_VOICE_RUNTIME=/absolute/prepared/runtime just test -p codex-voice-host --test packaged_runtime --run-ignored all`。它会用真实辅助进程复制并重定位运行时，检查客户端初始化和关闭，并拒绝重复初始化。这需要单独准备原生输入；普通 CI 不会运行该被忽略的测试。它测试辅助进程加载，而非麦克风、扬声器、后端或发布行为。
