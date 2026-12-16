# Linux 部署视角：Windows 相关内容标记清单

> 用途：本项目最终部署在 Linux。本文把仓库里**与 Linux 运行无关**的 Windows 相关内容逐项标记出来，便于裁剪、评审和排查「这段代码到底会不会在线上生效」。
> 统计基线：当前工作区 `E:/Waterstation/Codex`（`codex-rs` 共 4689 个 `.rs` 文件、约 185 万行）。

## 0. 先看结论

| 项目 | 数量 | 结论 |
| --- | --- | --- |
| Windows 条件编译命中（`cfg(windows)` / `cfg(target_os = "windows")`） | **1036 处 / 257 个文件 / 50 个 crate** | 全部在编译期被剔除，Linux 构建产物里没有这部分代码 |
| Windows 独占 crate | **3 个（165 文件 / 约 4.1 万行）** | 可整体标记为「Linux 无关」，见 A 类 |
| 文件名含 `windows` 的文件 | 121 个 | 多为测试、快照、协议 schema，见 A/C 类 |
| Windows 专用构建补丁 | 11 个 | 仅 Windows 目标生效，见 D 类 |
| Windows 专用 CI / 打包链路 | 6 处 | 见 D 类 |

**一句话结论**：正式部署路径（`bwrap` + `linux-sandbox` + `sandboxing/src/linux.rs`）与 Windows 实现完全并行、互不依赖。真正需要「标记」的只有 **A 类（独占 crate）** 和 **D 类（构建/发布链路）**；B 类只是阅读噪音，不需要改。

### 标记图例

| 标记 | 含义 | 处置建议 |
| --- | --- | --- |
| 🔴 A | Windows 独占实现，Linux 上没有对应运行路径 | 可整包移除 / 从构建中排除 |
| 🟡 B | 共享 crate 内的 `cfg(windows)` 分支，Linux 不编译 | 保留，不必改动；评审时跳过 |
| 🟠 C | Windows 专用测试与快照 | 不参与 Linux 验证，可移除 |
| 🔵 D | 构建、打包、发布、CI 中的 Windows 链路 | 只做 Linux 发布时可裁剪 |
| ⚪ E | 文档与脚本中的 Windows 说明 | 仅更新说明，不影响运行 |

---

## 1. 🔴 A 类：Windows 独占 crate

### 1.1 三个独占 crate

| 目录 | crate | 规模 | Linux 上实际状态 | 说明 |
| --- | --- | --- | --- | --- |
| `codex-rs/windows-sandbox-rs/` | `codex-windows-sandbox` | 121 文件 / 30,498 行 | lib 编译为空壳（模块全被 `cfg(windows)` 剔除），3 个 bin 只剩 `panic!` 占位 | Windows 沙箱核心：ACL、WFP 防火墙、Job 对象、AppContainer、托管拒绝探针 |
| `codex-rs/windows-sandbox-service/` | `codex-windows-sandbox-service` | 36 文件 / 6,653 行 | `src/lib.rs` 仅 47 行，业务模块（`ipc`/`service`/`provisioning`/注册运行时）全部 `#[cfg(windows)]` | Windows 沙箱的系统服务形态：安装记录、包身份、机器策略、卸载策略 |
| `codex-rs/mxc-sandbox/` | `codex-mxc-sandbox` | 8 文件 / 2,044 行 | 仅 `policy.rs` 可移植（`cfg(any(windows, test))`），其余 `native`/`windows`/`availability` 全 Windows | 微软 MXC 后端与权限转换 |

三个 crate 的 bin 目标在非 Windows 下都有显式守卫（如 `windows-sandbox-rs/src/bin/setup_main/main.rs` 末尾的 `#[cfg(not(target_os = "windows"))] fn main() { panic!(...) }`），因此 **Linux 上能编译通过，但产物是无用的空壳二进制**。

### 1.2 依赖链（谁引用了它们）

```
app-server       ──[cfg(windows)]──> codex-windows-sandbox
arg0             ──[cfg(windows)]──> codex-windows-sandbox
config           ──[cfg(target_os="windows")]──> codex-windows-sandbox
network-proxy    ──[cfg(windows).dev-deps]──> codex-windows-sandbox
core             ──[dependencies] 无条件──> codex-windows-sandbox   ← 注意
sandboxing       ──[dependencies] 无条件──> codex-windows-sandbox   ← 注意
mxc-sandbox      ──[dependencies] 无条件──> codex-windows-sandbox
exec-server      ──[dev-deps]──> codex-windows-sandbox-test-support
exec-server      ──[dependencies] 无条件──> codex-mxc-sandbox        ← 注意
sandboxing       ──[dependencies] 无条件──> codex-mxc-sandbox
exec-server-protocol ──[dependencies]──> codex-mxc-sandbox
```

**关键点**：`core/Cargo.toml:96`、`sandboxing/Cargo.toml:24`、`exec-server/Cargo.toml:87`、`mxc-sandbox/Cargo.toml:23` 这 4 处是**无条件依赖**，不是 `[target.'cfg(windows)'.dependencies]`。因此 Linux 构建仍会：

1. 编译 `codex-windows-sandbox` 与 `codex-windows-sandbox-service` 的空壳 lib；
2. 通过 `mxc-sdk = { git = "https://github.com/microsoft/mxc", rev = "c662018..." }`（`codex-rs/Cargo.toml:456`）拉取并编译微软的 Windows 专用 SDK。

> 这是 A 类唯一有「实际影响」的地方：不影响功能，但增加构建时间与外部依赖风险（git 依赖不可用时会直接卡住 Linux 构建）。若想彻底解耦，把这 4 处改为 `[target.'cfg(windows)'.dependencies]` 即可，代码无需改动。

### 1.3 相关测试支撑

| 路径 | 标记 | 说明 |
| --- | --- | --- |
| `codex-rs/windows-sandbox-rs/tests/support/` | 🔴 A | `codex-windows-sandbox-test-support`，Windows 沙箱测试夹具，仅 dev 用 |
| `codex-rs/windows-sandbox-rs/tests/helper_manifest.rs` | 🟠 C | 辅助二进制清单测试 |

---

## 2. 🟡 B 类：共享 crate 里的 Windows 分支（Linux 不编译）

按命中数排序。这些分支在 `cargo build --target x86_64-unknown-linux-gnu` 时被编译器直接剔除，**不进入产物**，保留即可。

| crate | 命中 | 文件数 | 这个分支在做什么 | Linux 对应实现 |
| --- | --- | --- | --- | --- |
| `windows-sandbox-rs` | 249 | 14 | 见 A 类 | — |
| `exec-server` | 99 | 29 | 文件系统沙箱、进程启动、cwd 解析的 Windows 版本 | `bwrap` / `linux-sandbox` |
| `core` | 80 | 38 | `windows_sandbox.rs`、`exec.rs`、Windows 执行策略 | `core/src/exec.rs` 的 unix 分支 |
| `app-server-daemon` | 78 | 19 | 托管安装、`prepare_install_windows.rs`（用 `cmd.exe` 建 junction）、PID 管理 | `backend/pid.rs` 的 unix 分支（`libc::kill(pid, 0)` 探活、`SIGTERM`） |
| `utils`（pty/path-uri/sleep-inhibitor） | 69 | 16 | ConPTY、`SetThreadExecutionState`、Windows 路径规范化 | `utils/pty` 的 unix PTY |
| `network-proxy` | 62 | 8 | Windows 防火墙/WFP 端口代理规则 | Linux 走 `iptables`/网络命名空间 |
| `rmcp-client` | 44 | 10 | 程序解析（`.exe`/`.cmd`/`PATHEXT`）、stdio 启动器 | `program_resolver.rs` 的 `PATH` 分支 |
| `sandboxing` | 43 | 9 | 沙箱后端选择（`SandboxType::WindowsMxc` 等）、`sandboxing/src/windows.rs` | `sandboxing/src/linux.rs`、`bwrap.rs` |
| `app-server` | 42 | 27 | Windows 沙箱 RPC 请求处理器 | — |
| `http-client` | 40 | 9 | Windows 下的 rustls provider / 证书加载 | 共用 rustls 路径 |
| `config` | 26 | 6 | `%ProgramData%\OpenAI\Codex`、注册表策略 `HKLM\SOFTWARE\Policies\OpenAI\Codex`、路径大小写不敏感比较（`loader/mod.rs:1461`） | `/etc/codex/config.toml`、`/etc/codex/requirements.toml` |
| `mxc-sandbox` | 25 | 5 | 见 A 类 | — |
| `hooks` | 19 | 3 | `CREATE_NO_WINDOW`、`JobObject` 进程树 | `codex_utils_pty::Command` |
| `app-server-transport` | 15 | 4 | 控制 socket 的 Windows 路径校验 | Unix socket |
| `uds` | 13 | 2 | Windows 下用命名管道替代 UDS | `UnixStream` |
| `core-plugins` | 11 | 6 | 插件脚本执行 | 同构 |
| `git-utils` | 11 | 4 | Windows 路径/命令 | 同构 |
| `protocol` | 9 | 3 | `shell_environment.rs` 环境变量 | 同构 |
| `arg0` | 8 | 1 | 多路派发中的 Windows 沙箱入口 | **arg0 本身跨平台，不要整体删除** |
| `http-headers-helper` / `codex-mcp` / `voice-host` / `ext` / `shell-command` / `websocket-client` / `login` / `keyring-store` / `process-hardening` / `thread-store` 等 | ≤7 | 1–6 | 零散的平台分支 | — |

> `arg0`（`codex-rs/arg0/`）虽然出现 8 处 `cfg(windows)`，但它的主体职责是 `apply_patch` / `exec-server` / **Linux 沙箱** 的 arg0 派发，Linux 部署必须保留。

### 2.1 不要误删的「看起来像 Windows」的东西

| 路径 | 为什么保留 |
| --- | --- |
| `codex-rs/arg0/` | 跨平台入口派发，含 `codex_sandboxing::linux::CODEX_LINUX_SANDBOX_ARG0` |
| `codex-rs/mxc-sandbox/src/policy.rs` | `cfg(any(windows, test))`，策略转换是可移植逻辑，测试也要用 |
| `app-server-protocol` 中的 `WindowsSandbox*` schema / TS 类型 | 对外协议契约（JSON schema + SDK 类型）。删掉会破坏 SDK 兼容性；正确做法是让 Linux 后端对这些 RPC 返回不支持 |
| `codex-rs/config/src/loader/mod.rs:1461` 的 `cfg!(windows) && eq_ignore_ascii_case` | 跨平台代码里的条件表达式，Linux 求值为 `false`，删掉反而改语义 |
| `patches/windows-link.patch`、`patches/windows-support-*.patch` | 属于 Bazel 的 Windows 目标补丁（D 类），不是业务代码 |

---

## 3. 🟠 C 类：Windows 专用测试与快照

这些测试在 Linux 上要么被 `#![cfg(target_os = "windows")]` 整体跳过，要么只是留下无用的测试目标。

| 路径 | 门控方式 |
| --- | --- |
| `codex-rs/core/tests/windows_sandbox.rs` | `#![cfg(target_os = "windows")]`，独立测试二进制 |
| `codex-rs/core/tests/remote_env_windows/` | Windows 远程环境测试（含独立 `BUILD.bazel`） |
| `codex-rs/exec-server/tests/file_system_windows.rs` | 文件系统沙箱 Windows 用例 |
| `codex-rs/app-server/tests/suite/v2/windows_sandbox_setup.rs` | Windows 沙箱 setup RPC |
| `codex-rs/app-server-daemon/src/prepare_install_windows_tests.rs`、`backend/pid_tests.rs`、`backend/windows_tests.rs` | Windows 安装/PID 单测 |
| `codex-rs/core/src/windows_sandbox_tests.rs`、`windows_sandbox_read_grants_tests.rs`、`exec_policy_windows_tests.rs`、`config/windows_sandbox_config_tests.rs` | Windows 沙箱与策略单测 |
| `codex-rs/windows-sandbox-service/src/{ipc_tests.rs,installation_record_tests.rs,provisioning/registered_tests.rs,registered_runtime/{removal_tests.rs,runtime_lifecycle_tests.rs}}` | Windows 服务单测（含调用 `powershell.exe` 卸载脚本） |
| `codex-rs/network-proxy/src/**`、`codex-rs/uds/src/lib_tests.rs`、`codex-rs/utils/path-uri/src/tests.rs` | 内含 `cfg(windows)` 用例分支 |
| `*.snap` 快照：`all__suite__scenarios__*_windows.snap`、`copy_file__suite__endpoint_errors@windows.snap` 等 | Windows 专属快照，Linux 跑不到对应断言 |

---

## 4. 🔵 D 类：构建、打包、发布、CI 中的 Windows 链路

| 位置 | 内容 | 影响 |
| --- | --- | --- |
| `justfile:6` | `set windows-shell := [...]` | 仅 Windows 开发机生效 |
| `justfile:47` `[windows] install` | 用 winget 装 PowerShell 后 `cargo fetch` | Linux 走 `justfile:42 [unix] install` |
| `justfile:69` `[windows] test` | PowerShell 版本 nextest | Linux 走 `[unix] test` |
| `justfile:93` `[windows] bazel-code-mode-host` | `cd /d` 风格 run_under | Linux 有对应 unix 版本 |
| `justfile:106` `[windows] bazel-lock-check` | PowerShell 错误处理 | 对应 `scripts/check-module-bazel-lock.sh` |
| `scripts/install/install.ps1` | 1266 行 Windows 安装脚本 | Linux 用 `scripts/install/install.sh` |
| `scripts/build_winget_package.py` | WinGet 包适配（只接受 `*-pc-windows-msvc`） | Linux 发布不需要 |
| `scripts/codex_package/targets.py:106,112` | `x86_64-pc-windows-msvc`、`aarch64-pc-windows-msvc` 目标 | 裁剪后不影响 Linux 目标 |
| `patches/*windows*.patch`（11 个） | `abseil_windows_gnullvm_thread_identity`、`protobuf_windows_arm64_seh`、`notify_windows_idle`、`ring_windows_msvc_include_dirs`、`rules_rust_windows_execroot_separators`、`windows-link`、`windows-support-native-tools`、`windows-support-remote-case-aliases`、`bzip2_windows_stack_args`、`xz_windows_stack_args` 等 | 只在 Windows 目标上生效 |
| `BUILD.bazel:18-64` | `local_windows`、`local_windows_msvc`、`windows_x86_64_gnullvm`、`windows_x86_64_msvc`、`windows_gnullvm_tests_on_msvc_host_toolchain` 等平台定义 | 只影响 Windows 构建 |
| `BUILD.bazel:76` / `workspace_root_test_launcher.bat.tpl` | Windows 测试启动器模板 | Linux 用 `.sh.tpl` |
| `MODULE.bazel:24,56-66,68-90` | `windows_support` 模块、`msvc_runtime`（VS 14.50）、`windows_sdk`（10.0.26100） | 只在 Windows 构建时物化 |
| `MODULE.bazel:198-212` | Windows 版 cmake/ninja/pkg-config 工具与 `//third_party/voice:windows_ninja_toolchain` | 同上 |
| `bazel/rules/testing/wine/` | 在 **Linux** 上交叉编译 Windows 二进制并用 Wine 跑测试 | 若只发布 Linux 产物，这套规则可整体移除；它虽在 Linux 执行，但目标是验证 Windows 产物 |
| `third_party/v8/native_windows.bzl`、`third_party/voice/windows_{runtime,build_inputs,bazel_windows}.py` 及对应 `test_windows_*.py` | V8 / 语音模块的 Windows 原生构建 | 只影响 Windows 产物 |
| `.github/workflows/rust-release-windows.yml` | Windows 发布流水线，`WINDOWS_BINARIES` 含 `codex-windows-sandbox-setup`、`codex-windows-sandbox-service`、`codex-command-runner` | Linux 发布不触发 |
| `.github/workflows/bazel.yml:159,256,279,373,477` | `windows-latest` 上的 Bazel 测试分片（gnullvm / msvc） | 可裁掉以省 CI 配额 |
| `.github/dotslash-config.json:21,25,49,53,77` | `windows-x86_64` / `windows-aarch64` 制品匹配规则 | 只影响 Windows 制品下载 |

---

## 5. ⚪ E 类：文档与运行时资产

| 位置 | 内容 | 建议 |
| --- | --- | --- |
| `docs/install.md:7` | 系统要求写明「Windows 11 **via WSL2**」 | 已与 Linux 部署一致，无需改 |
| `README.md:26` | Windows 安装指引（`install.ps1`） | 可加一句「生产部署走 Linux」 |
| `docs/项目结构.md:455,460,716,1032-1034,1185` | 描述 Windows 沙箱包、MSVC 工具链、`windows-sandbox-rs/` 等 | 保留，作为背景说明 |
| `codex-rs/core/assets/tools/mxc_pwsh_cwd.ps1` | MXC 用的 PowerShell 资产 | Windows 专用，可标记 |
| `codex-rs/windows-sandbox-service/src/registered_runtime/removal.ps1` | 卸载脚本 | Windows 专用 |

---

## 6. 平台对照：Windows 机制在 Linux 上的对应物

部署时最容易踩坑的是「配置/路径按 Windows 写的」。下表可直接对照：

| 关注点 | Windows 实现 | Linux 实现 |
| --- | --- | --- |
| 沙箱执行 | `windows-sandbox-rs`（ACL + WFP + AppContainer）或 MXC | `bwrap` + `linux-sandbox`（Landlock/seccomp） |
| 系统级配置 | `%ProgramData%\OpenAI\Codex\config.toml`、注册表 `HKLM\SOFTWARE\Policies\OpenAI\Codex` | `/etc/codex/config.toml`、`/etc/codex/requirements.toml`、`/etc/codex/managed_config.toml` |
| 用户目录 | `%USERPROFILE%\.codex` | `~/.codex`（`utils/home-dir`） |
| 进程树/回收 | `JobObject` | 进程组 + `SIGKILL` 兜底 |
| 终端 | ConPTY | 原生 PTY |
| 本地 IPC | 命名管道（`uds` 的 Windows 分支） | Unix domain socket |
| 防火墙/端口 | WFP 过滤器 | 网络命名空间 / iptables |
| 程序解析 | `.exe`/`.cmd`/`.bat` + `PATHEXT` | `PATH` + 可执行位 |
| 路径比较 | 大小写不敏感（`loader/mod.rs:1461`） | 大小写敏感 |

---

## 7. 裁剪注意事项（动手前必读）

1. **`cfg(windows)` 与 `cfg(not(windows))` / `cfg(unix)` 是成对结构**。只删 Windows 一侧通常安全，但如果某个 `match` 只在 `#[cfg(windows)]` 分支里写了 `return`，删除后会让 Linux 分支收到「不可达」或类型不匹配（`sandboxing/src/manager.rs:538-560`、`hooks/src/engine/command_runner.rs:287-293` 属于此类）。改完必须 `cargo check`。
2. **A 类 crate 仍在 workspace members 里**（`codex-rs/Cargo.toml:127,355-356`）。删除目录必须同步删 members、workspace.dependencies 和 4 处无条件依赖，否则整个 workspace 解析失败。
3. **`app-server-protocol` 的 Windows schema 是协议契约**，不是实现。删 schema 会连带影响 TypeScript/Python SDK 生成物，建议保留。
4. **`mxc-sdk` 是 git 依赖**。即使 Linux 用不到 MXC，当前配置仍会拉取 `github.com/microsoft/mxc`；要消除这个外部依赖，必须把 `codex-mxc-sandbox` 挪到 `[target.'cfg(windows)'.dependencies]`。
5. **`bazel/rules/testing/wine/` 在 Linux 上运行**，容易被误判成「Linux 必需」。它只用于验证 Windows 产物，纯 Linux 发布可删。

---

## 8. 建议的裁剪顺序

```text
第 1 步（零风险）：把 4 处无条件依赖改成 target-specific
        core/Cargo.toml:96、sandboxing/Cargo.toml:24、
        exec-server/Cargo.toml:87、mxc-sandbox/Cargo.toml:23（并连带 mxc-sdk :24）
第 2 步（零风险）：CI / 打包链路去掉 Windows 作业与 dotSlash Windows 条目
第 3 步（低风险）：删除 C 类测试与 *_windows.snap 快照
第 4 步（中风险）：删除 A 类三个 crate + tests/support，同步 Cargo.toml
第 5 步（可选）：清理 B 类残留的 cfg 分支与 D 类补丁
```

验证命令（Linux）：

```bash
cd codex-rs
cargo check --workspace --target x86_64-unknown-linux-gnu
cargo nextest run --no-fail-fast          # 确认跳过的 Windows 测试没影响其他断言
cargo tree -e normal -i mxc-sdk           # 第 1 步完成后应无输出
```

---

## 附录：复现本文统计

```bash
# 1. Windows 条件编译总量
grep -rc --include=*.rs -E 'cfg\((all\()?(windows|target_os = "windows")' codex-rs | awk -F: '$2>0'

# 2. 按 crate 汇总
#    （逐个统计 codex-rs/*/ 下命中数与文件数，见正文表格）

# 3. Windows 命名文件
find . -iname '*windows*' -not -path './codex-rs/target/*' -not -path './.git/*'

# 4. 无条件依赖（需要重点关注的四处）
grep -rn 'codex-windows-sandbox' --include=Cargo.toml codex-rs
```
