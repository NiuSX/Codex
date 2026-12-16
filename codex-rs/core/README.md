# codex-core

本 crate 实现 Codex 的业务逻辑。它设计为供用 Rust 编写的各种 Codex UI 使用。

## Wine-exec 集成测试

在 x86-64 Linux 上，使用 `bazel test //codex-rs/core:core-all-wine-exec-test` 对 Windows exec server 运行共享测试套件。

本地执行面向宿主操作系统，Docker 面向 Linux，Wine exec 面向 Windows。请根据测试依赖的内容选择跳过宏：

- `skip_if_target_windows!`：Windows 目标行为。
- `skip_if_host_windows!`：Windows 宿主约束。
- `skip_if_remote!`：仅限本地的测试行为。
- `skip_if_no_remote_env!`：仅限远程的测试行为。
- `skip_if_wine_exec!`：Wine 特有的 runner 债务。

## 依赖

注意，`codex-core` 对环境中可用的某些辅助工具做了假设。当前支持矩阵如下：

### macOS

要求存在 `/usr/bin/sandbox-exec`。

使用 workspace-write 沙箱策略时，Seatbelt 配置允许在配置的可写根目录下写入，同时保持 `.git`（目录或指针文件）、解析后的 `gitdir:` 目标以及 `.codex` 为只读。

网络访问以及文件系统读写根目录由 `SandboxPolicy` 控制。Seatbelt 消费解析后的策略并强制执行。

Seatbelt 还保留了对旧版默认偏好（`user-preference-read`）的读取权限，这是 cfprefs 支持的 macOS 行为所必需的。

### Linux

要求包含 `codex-core` 的二进制在 `arg0` 为 `codex-linux-sandbox` 时执行等同于 `codex sandbox` 的行为。详见 `codex-arg0` crate。

Linux 沙箱同时接受旧版 `sandbox_mode` 配置和权限 profile。Bubblewrap 强制执行文件系统限制，并为托管代理路由提供网络命名空间。即使设置了 `features.use_legacy_landlock`，托管路由也会选择 bubblewrap。没有托管路由时，如果策略限制文件系统写入，辅助程序会拒绝旧版 Landlock。在拥有完整磁盘写入权限时，它可以在进程内应用网络限制。

Linux 沙箱辅助程序优先使用 `PATH` 中位于当前工作目录之外的第一个 `bwrap`（只要可用）。如果存在 `bwrap` 但版本过旧不支持 `--argv0`，辅助程序会继续使用系统 bubblewrap，并在内部 re-exec 时切换到无 `--argv0` 的兼容路径。如果缺少 `bwrap`，则回退到 Codex 随附的 `codex-resources/bwrap` 二进制，Codex 会通过其常规通知路径发出启动警告，而不是由沙箱辅助程序直接打印。当 bubblewrap 无法创建用户命名空间时，Codex 也会发出启动警告。WSL2 使用正常的 Linux bubblewrap 路径。WSL1 不支持 bubblewrap 沙箱化，因为无法创建所需的用户命名空间，因此 Codex 会在调用 `bwrap` 前拒绝会进入 bubblewrap 路径的沙箱化 shell 命令。

### Windows

Windows 仍支持旧版 `SandboxPolicy` / `sandbox_mode` 配置。旧版 `read-only` 和 `workspace-write` 策略意味着完整的文件系统读取权限；精确的可读根目录则由拆分文件系统策略表示。

提权 Windows 沙箱还支持：

- 旧版 `ReadOnly` 和 `WorkspaceWrite` 行为
- 拆分文件系统策略，需要精确可读根、精确可写根，或在可写根下的额外只读 carveout
- 当拆分文件系统策略请求平台默认值时，基本执行所需的后端管理系统读取根，例如 `C:\Windows`、`C:\Program Files`、`C:\Program Files (x86)` 和 `C:\ProgramData`

非提权的受限令牌后端仍支持旧版 `ReadOnly` 和 `WorkspaceWrite` 行为的完整读取 Windows 模型。它还支持范围较窄的拆分文件系统子集：完整读取的拆分策略，其可写根仍与旧版 `WorkspaceWrite` 根集合匹配，但在这些可写根下增加了额外的只读 carveout。

新的 `[permissions]` / 拆分文件系统策略在 Windows 上仅在以下情况下受支持：所选 Windows 后端可以直接强制执行，或者可以无损地往返转换为旧版 `SandboxPolicy` 模型。需要直接显式不可读 carveout（`none`）或在只读 carveout 下重新开放可写后代的策略仍会失败关闭，而不是以较弱的执行力度运行。

### 所有平台

要求包含 `codex-core` 的二进制在 `arg1` 为 `--codex-run-as-apply-patch` 时模拟虚拟 `apply_patch` CLI。详见 `codex-arg0` crate。

## 运行时认证（实验性）

运行时认证默认关闭。要在 `config.toml` 中启用：

```toml
[features.runtime_agent_instances]
enabled = true
mode = "dual_header"
```

`dual_header` 会同时发送现有的 actor 凭据和新的 agent 断言。`assertion_only` 只发送断言。后者需要后端支持；注册失败不会回退到仅凭据请求。非 OpenAI provider 和第三方 MCP 认证保持现有行为。

`requirements.toml` 中的同一张表会固定启用状态和模式。冲突的显式模式会被拒绝。旧的布尔值 `runtime_agent_instances = true` 仍然有效，并使用默认模式（`dual_header`），除非 requirements 固定了模式。只向理解这些要求的客户端版本下发类型化要求。

harness 拥有运行时及其仅存于内存的签名密钥。普通令牌刷新会复用它；不同的凭据来源或 actor 上下文需要新的运行时。选择运行时认证时，旧版 `AgentIdentity` 凭据会迁移为同一 actor 的已保存 OAuth 凭据，并移除持久化的签名密钥。如果没有匹配的 actor 凭据，则需要支持的登录方式。普通凭据加载不会执行此迁移。

云配置 bundle 和 requirements 获取保持其端点受限的引导认证，包括运行时初始化后的刷新。
