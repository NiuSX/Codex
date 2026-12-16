# codex-process-hardening

本 crate 提供 `pre_main_hardening()`，它设计为在 `main()` 之前调用（通过 `#[ctor::ctor]`），用于执行多种进程加固步骤，例如：

- 禁用 core dump
- 在 Linux 和 macOS 上禁止 ptrace attach
- 移除危险的环境变量，例如 `LD_PRELOAD` 和 `DYLD_*`
