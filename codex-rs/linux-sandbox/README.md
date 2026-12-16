# codex-linux-sandbox

本 crate 负责产出：

- 随 Node.js 版 Codex CLI 分发的 Linux 独立可执行文件 `codex-linux-sandbox`
- 一个 lib crate，将可执行文件的业务逻辑暴露为 `run_main()`，以便
  - `codex-exec` CLI 可以检查其 arg0 是否为 `codex-linux-sandbox`，若是则按 `codex-linux-sandbox` 执行
  - `codex` 多功能 CLI 也应如此

辅助程序使用 bubblewrap 进行文件系统和命名空间隔离，使用 seccomp 进行系统调用过滤。`src/seccomp.rs` 安装 `PR_SET_NO_NEW_PRIVS` 和 seccomp 过滤器；它还保留旧版 Landlock 文件系统实现。`src/linux_run_main.rs` 通过 `LinuxSandboxCommand` 协调这些阶段。端到端覆盖位于 `tests/suite/sandbox.rs` 及其他 suite 模块。

### 透明 TCP

```sh
codex sandbox --transparent-tcp --permission-profile db -- psql -h pg.example
```

Rust 沙箱辅助程序包含 TCP 栈。Codex 会自动启动它。Linux 宿主需要 PATH 上的发行版 `bwrap`、用户和网络命名空间、IPv6，以及对 `/dev/net/tun` 的读写权限。原生数据库端口请使用完整的托管 SOCKS5 模式。透明 TCP 默认使用 PID 隔离，在专用环境中还支持 exec-server 的 `--linux-sandbox-pid-namespace=inherit`。代理配置、执行器级捕获和 HTTP CONNECT 路由请参见 [exec-server 配置](../exec-server/README.md#transparent-tcp)。

私有 DNS stub 将最多 8,192 个名称映射到 `198.18.0.0/15` 和 `fdc0:de00::/96` 中的稳定地址。中继将原始名称和端口发送给归属代理；字面地址（包括 hosts 文件条目）按 IP 检查。未知合成地址会被拒绝。回环流量保持本地。每个桥允许 128 个并发连接。当 TCP 栈满时，客户端会重试其初始 SYN。中继通过两个端点和私有命名空间 TCP 表中的 inode 标识每个原生 socket。关闭该 socket 会取消其挂起的审批连接，即使其他客户端使用同一目标。只关闭写端的客户端仍可接收回复。通用 UDP、QUIC、ICMP、旧版 Landlock 和 procfs 回退不在该模式范围内。

使用 PID 隔离时，中继运行在命名空间的 PID 1 进程中。它退出时，内核会终止 PID 命名空间中剩余的进程。使用 PID 继承时，supervisor 将中继和命令作为独立的子进程运行。清理取决于哪个进程先退出。

- 如果中继先退出，supervisor 会向命令的进程组和命令本身发送 `SIGKILL`。离开该组的后代可能继续存活。
- 如果 supervisor 先退出，中继和命令会收到父进程死亡 `SIGKILL`。后台后代即使留在命令的进程组中也可能存活。这是 inherited-PID 模式下启动器死亡时的既有局限。

关闭透明 TCP 时，只要可用，Codex 优先使用 PATH 上位于当前工作目录之外的第一个 `bwrap`。如果存在 `bwrap` 但版本过旧不支持 `--argv0`，辅助程序继续使用系统 bubblewrap，并在内部 re-exec 时切换到无 `--argv0` 兼容路径。如果缺少 `bwrap`，辅助程序回退到 Codex 随附的 `codex-resources/bwrap` 二进制。Codex 还会在缺少 `bwrap` 时发出启动警告，让用户知道正在回退到随附辅助程序。当 bubblewrap 无法创建用户命名空间时，Codex 会通过同一启动警告路径提示。WSL2 遵循正常的 Linux bubblewrap 路径。WSL1 不支持 bubblewrap 沙箱化，因为无法创建所需的用户命名空间，因此 Codex 会拒绝会进入 bubblewrap 路径的沙箱化 shell 命令。

**当前行为**

- 仍支持旧版 `sandbox_mode` 配置，并在沙箱执行前转换为 `PermissionProfile`。
- Bubblewrap 是默认文件系统沙箱。
- 如果 PATH 上位于当前工作目录之外的 `bwrap` 存在，辅助程序会使用它。
- 如果存在 `bwrap` 但版本过旧不支持 `--argv0`，辅助程序会在内部 re-exec 时使用无 `--argv0` 兼容路径。
- 如果缺少 `bwrap`，辅助程序回退到随附的 `codex-resources/bwrap` 路径。
- 如果缺少 `bwrap`，Codex 还会发出启动警告，而不是由沙箱辅助程序直接打印。
- 如果 bubblewrap 无法创建用户命名空间，Codex 会发出启动警告，而不是等到运行时沙箱失败。
- WSL2 使用正常的 Linux bubblewrap 路径。
- WSL1 不支持 bubblewrap 沙箱化；在调用 `bwrap` 前，Codex 会拒绝需要 bubblewrap 路径的沙箱化 shell 命令。
- 受文件系统限制的执行需要 bubblewrap。这些策略会拒绝旧版 Landlock 选项，因为它无法隔离 app-server 的 Unix socket。升级时请禁用 `features.use_legacy_landlock`。
- Bubblewrap 保留 `PermissionProfile` 中嵌套的只读和拒绝文件系统规则。
- 托管代理路由需要 bubblewrap 的网络命名空间，即使设置了 `features.use_legacy_landlock` 也是如此。
- 当 bubblewrap 处于活动状态时，辅助程序在建立文件系统视图后在进程内应用 `PR_SET_NO_NEW_PRIVS` 和 seccomp 过滤器。受限网络策略会阻止网络系统调用；文件系统受限但网络不受限的策略仍会阻止 `AF_VSOCK` socket。所有过滤模式都会阻止 `io_uring`，以防止绕过 socket 族限制。
- 当 bubblewrap 处于活动状态时，文件系统默认通过 `--ro-bind / /` 只读。
- 当 bubblewrap 处于活动状态时，可写根通过 `--bind <root> <root>` 分层叠加。
- 当 bubblewrap 处于活动状态时，可写根下的受保护子路径（例如 `.git`、解析后的 `gitdir:` 以及 `.codex`）会通过 `--ro-bind` 重新应用为只读。
- 当 bubblewrap 处于活动状态时，重叠的拆分策略条目按路径特异性顺序应用，使更窄的可写子路径可以重新开放更宽的只读或拒绝父路径，同时更窄的拒绝子路径仍然优先。例如，`/repo = write`、`/repo/a = none`、`/repo/a/b = write` 会保持 `/repo` 可写、拒绝 `/repo/a`，并重新开放 `/repo/a/b` 为可写。
- 当 bubblewrap 处于活动状态时，不可读 glob 条目会在启动沙箱前展开，匹配文件会在 bubblewrap 中被屏蔽：

  ```text
  优先：  rg --files --hidden --no-ignore --glob <pattern> -- <search-root>
  回退：  未安装 rg 时使用内部 globset walker
  失败：  其他任何 rg 失败都会中止沙箱构建
  ```

  用户可以按权限 profile 限制扫描深度：

  ```toml
  [permissions.workspace.filesystem]
  glob_scan_max_depth = 2

  [permissions.workspace.filesystem.":workspace_roots"]
  "**/*.env" = "none"
  ```

- 当 bubblewrap 处于活动状态时，可写根内路径中的符号链接和不存在的受保护路径会通过在符号链接或第一个缺失组件上挂载 `/dev/null` 来阻止。
- 当 bubblewrap 处于活动状态时，辅助程序通过 `--unshare-user` 显式隔离用户命名空间。默认还通过 `--unshare-pid` 创建 PID 命名空间。
- 当 bubblewrap 处于活动状态且网络受限但没有代理路由时，辅助程序还通过 `--unshare-net` 隔离网络命名空间。
- 在托管代理模式下，辅助程序使用 `--unshare-net` 加内部 TCP->UDS->TCP 路由桥，使工具流量仅到达配置的代理端点。
- 在托管代理模式下，桥接生效后，seccomp 允许隔离网络命名空间内的 IP socket，并阻止新的独立 `AF_UNIX` socket，除非授予 `dangerously_allow_all_unix_sockets`。Unix socket 对仍允许在相关进程之间通信。
- 当 bubblewrap 处于活动状态时，默认通过 `--proc /proc` 挂载新的 `/proc`。带 PID 隔离的透明 TCP 需要此挂载，失败则中止启动。PID 继承模式下使用现有 `/proc` 视图，并在启动命令前检查中继能否看到 socket 身份。在其他模式下，如果该挂载被拒绝，则保留继承的 `/proc` 并仍创建 PID 命名空间，保持现有回退。`--no-proc` 也保留继承的 `/proc` 且不关闭 PID 隔离。在这些情况下，沙箱内的进程 ID 可能与 `/proc` 暴露的不同。默认调用不发送新的辅助程序标志，保持与旧辅助程序兼容。
- 专用环境的受信任配置可以启动 `codex exec-server --linux-sandbox-pid-namespace=inherit`。此仅启动期设置同时适用于进程和文件系统辅助程序；仓库配置和命令环境变量不能启用它。辅助程序接收新的 `--inherit-pid-namespace` 选项，这需要更新的辅助程序；请同时部署辅助程序和启动标志。继承会一起复用调用方的 PID 命名空间和 `/proc`，省略 `--unshare-pid` 和 `--as-pid-1`。这保留了进程查找，但允许沙箱化命令向其他同 UID 进程（包括执行器）发送信号。使用 `:minimal` 时，现有 `/proc` 以只读方式绑定，保留其容器屏蔽；显式文件系统拒绝随后应用。文件系统、用户、IPC、网络、seccomp 和现有容器 `/proc` 屏蔽仍然生效。默认 `isolate` 模式保留 PID 隔离。

**说明**

- CLI 接口为 `codex sandbox`；宿主操作系统选择沙箱后端。
