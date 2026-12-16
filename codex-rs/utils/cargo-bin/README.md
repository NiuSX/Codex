# codex-utils-cargo-bin 的 runfiles 策略

我们禁用基于目录的 runfiles 策略，并在所有平台上依赖 manifest 策略。这避免了 Windows 路径长度问题，并让所有平台上的本地和远程构建行为保持一致。Bazel 会设置 `RUNFILES_MANIFEST_FILE`，`codex-utils-cargo-bin` 辅助函数使用 `runfiles` crate 通过该 manifest 解析 runfiles。

函数行为：

- `cargo_bin`：读取 `CARGO_BIN_EXE_*` 环境变量（由 Cargo 或 Bazel 设置），当 `RUNFILES_MANIFEST_FILE` 存在时通过 runfiles manifest 解析它们。不在 runfiles 下时，它只接受来自 `CARGO_BIN_EXE_*` 的绝对路径，否则返回错误。
- `find_resource!`：测试用它相对于调用包定位 fixture。Bazel 使用 `codex_bazel` 编译此辅助函数，选择 runfiles 查找，而不嵌入构建 worker 的 Cargo 源码目录。缺少 runfile 会产生错误。Cargo 构建在 runfiles 不可用时保留相对于 `CARGO_MANIFEST_DIR` 的回退。
- `resolve_cargo_runfile`：为 Cargo 构建保留源码目录查找；Bazel 构建会返回“不支持的操作”错误。这也防止 `repo_root` 回退到构建 worker 的源码目录。

背景资料：

- https://bazel.build/docs/runfiles
- https://bazel.build/docs/runfiles#runfiles-manifest
