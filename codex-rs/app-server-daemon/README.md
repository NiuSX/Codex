# codex-app-server-daemon

> `codex-app-server-daemon` 仍是实验性的，在远程管理流程继续开发期间，其生命周期契约可能发生变化。

`codex-app-server-daemon` 支撑机器可读的 `codex app-server` 生命周期命令，供桌面和移动应用等远程客户端使用。它面向通过 SSH 启动的 Codex 实例，包括应启用 `remote_control` 暴露 app-server 的全新开发机器。

## 平台支持

守护进程使用平台特定的进程和文件锁原语支持 Linux、macOS 和 Windows。Windows 启动需要非提权终端，且其宿主允许分离的子进程。

Windows 自动附加要求规范 socket 地址符合 108 字节的 AF_UNIX 限制（包括终止符）。解析后的地址超过该限制的短 junction 别名会回退到嵌入式服务器。请使用更短的 `CODEX_HOME` 以共享守护进程；发现过程不信任可变别名。

共享客户端使用守护进程启动时继承的环境。在那里打开新终端或清除变量不会清除运行中守护进程的环境；不提供逐客户端环境隔离。设置 `CODEX_EXEC_SERVER_URL` 的调用会跳过隐式守护进程附加，从而保留其执行器选择。如果隐式发现的守护进程无法初始化连接，TUI 会改为启动嵌入式服务器。显式的 `--remote` 端点仍保持权威，并报告连接失败。

## 命令

```sh
codex app-server daemon start
codex app-server daemon restart
codex app-server daemon update
codex app-server daemon enable-remote-control
codex app-server daemon disable-remote-control
codex app-server daemon stop
codex app-server daemon version
codex app-server daemon bootstrap --remote-control
```

成功时，每个命令都会向 stdout 写入恰好一个 JSON 对象。消费方应解析该 JSON，而不是依赖人类可读文本。生命周期响应会报告解析后的后端、socket 路径、本地 CLI 版本以及（适用时的）运行中 app-server 版本。

符合条件且受管理的守护进程默认在五分钟后检查更新，之后每小时检查一次。编辑 `CODEX_HOME/app-server-daemon/settings.json` 可更改此设置：

```json
{
  "remoteControlEnabled": false,
  "shutdownGraceSeconds": 60,
  "updater": { "autoUpdateEnabled": false, "updateIntervalMinutes": 120 }
}
```

正数分钟间隔没有配置上限。`daemon restart` 会应用启用状态；下一次 updater 等待会读取新的间隔。该偏好不影响显式的 `codex update` 命令或 `daemon update`。管理员可以通过托管 `requirements.toml`（或本地 MDM 策略；云下发的 requirements 不能设置此标志）禁止自动和显式的守护进程更新：

```toml
[features]
daemon_updates = false
```

即使禁用自动更新，`daemon update` 也会选择最新的稳定版本。它还会让固定版本或本地管理的包恢复生产更新资格，同时保留自动更新偏好。一旦已发布的安装器和发布版本支持迁移，旧版安装会迁移到专用根目录。JSON 报告 `updated`、`noUpdate` 或 `unsupported`，并附带已安装版本和运行中版本。运行中的守护进程会重启，因此活跃或排队的工作可能被中断；已停止的守护进程保持停止。安装器错误会返回非零退出码。更新器使用已保存的网络设置；CLI 的 `-c` 覆盖不会到达它。

对于所有受管理 app-server 的关闭（包括显式停止、重启以及更新器触发的重启），`shutdownGraceSeconds` 默认为 60，接受 0 到 300 的整数。0 表示在请求优雅退出后立即强制关闭；5 分钟上限限制了即使轮次仍在运行时的等待时间。

## 引导流程

对于新的 Linux 或 macOS 机器：

```sh
curl -fsSL https://chatgpt.com/codex/install.sh | sh
$HOME/.codex/packages/standalone/current/codex app-server daemon bootstrap --remote-control
```

在 Windows 上，使用非提权 PowerShell 终端，且其宿主允许 breakaway：

```powershell
irm https://chatgpt.com/codex/install.ps1 | iex
$codexHome = if ($env:CODEX_HOME) { $env:CODEX_HOME } else { Join-Path $HOME '.codex' }
& "$codexHome\packages\standalone\current\bin\codex.exe" app-server daemon bootstrap --remote-control
```

`bootstrap` 可使用任何完整 CLI 包。如果未安装守护进程包，它会将调用方包复制到 `CODEX_HOME/packages/app-server-daemon`，并打印安装消息而无需确认。现有守护进程包会被复用，包括旧版安装；损坏的选择不会被静默替换。裸可执行文件无法提供新的安装。

它在 `CODEX_HOME/app-server-daemon/` 下记录守护进程设置，并将 app-server 作为由 pidfile 支持的分离进程启动。当启用自动更新、安装器选择了稳定的 `latest` 通道且托管二进制支持 updater 命令时，它会启动分离的 updater 循环。

## 安装与更新情形

新守护进程使用 `CODEX_HOME/packages/app-server-daemon/current/bin/codex`（Windows 上为 `codex.exe`）。该包包含可执行文件及其辅助程序。仅守护进程的安装器更新不会改动用户的 CLI 命令和 shell 设置。

之前启动的旧版守护进程保留 `CODEX_HOME/packages/standalone/current`，包括存在时的扁平二进制布局。启动和计划更新继续使用该位置。显式的生产更新会在停止旧版 updater 和守护进程之前，准备并验证兼容的专用包，选择新包，并仅重启之前正在运行的守护进程。旧 CLI 包文件和选择保持不变。

| 情况                                                                                             | 启动什么                                                             | 此守护进程会获取新二进制吗？                                             | 运行中的 app-server 最终会自动迁移到更新的二进制吗？                                                                                         |
| ----------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------- | ------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| 已运行 latest 通道安装器；启用自动更新时使用 `start` 或 `bootstrap`                              | 受支持时的托管二进制和分离 updater                                     | 受支持时，平台的安装器按配置频率运行。                                    | 受支持时，运行中的服务器会在 updater 替换自身之前用新二进制重启。                                                                             |
| 安装器选择了显式 release；使用 `bootstrap`                                                      | 仅托管二进制                                                           | 否；选定的 release 保持固定。                                             | 否；显式重启使用选定的二进制。                                                                                                                |
| 其他工具更新了托管二进制                                                                         | 全新启动或显式重启使用它；运行中的服务器会被复用。                     | 是，当 latest 通道 updater 运行时，按配置的频率。                        | 在变更期间运行的 updater 会在下一次成功的安装器处理时比较二进制内容，并先刷新服务器。                                                         |

### 受管理的包

对于专用和保留的旧版守护进程安装：

- 生命周期命令使用选定的守护进程包，无论调用方 CLI 版本如何；它们不会隐式替换现有包
- 支持 `bootstrap`
- 仅当启用了自动更新、release 为稳定的 latest 通道且托管二进制支持 updater 命令时，受管理的 `start`、`restart` 和 `bootstrap` 才确保存在一个由 pid 支持的分离 updater 循环
- 安装器会在 `current` 旁边记录 latest 通道选择；选择显式 release 会清除它，即使该版本当前即为最新版本。updater 在持有安装锁时再次检查选择，确保进行中的更新无法覆盖新的固定选择
- 在安装器开始记录通道选择之前进行的安装，需要一次新的 `latest` 安装才能选择加入自动更新；在此之前，守护进程会继续提供 app-server，而不更新选定的 release
- 成功刷新后，如果 app-server 正在运行且托管二进制内容发生变化，updater 会先用该二进制重启 app-server，然后才替换自己的进程映像
- updater 循环不跨重启持久化；重启后的受管理启动会再次启动它

### 带外更新

此守护进程不会监视任意可执行文件是否被替换。如果其他工具更新了托管二进制路径：

- 已在运行的 updater 会在下一次成功的计划安装器处理时注意到托管二进制变化；如果 app-server 正在运行，它会先刷新 app-server，然后在该替换成功启动后刷新自身
- 如果在同版本二进制替换期间 updater 不存在，之后的受管理启动会恢复它，但无法推断运行中服务器之前的可执行文件身份；请使用 `codex app-server daemon restart` 刷新服务器

## 生命周期语义

`start` 是幂等的，并在 app-server 准备好响应 Unix 控制 socket 上的常规 JSON-RPC initialize 握手后返回。

`restart` 停止任何受管理的守护进程并再次启动它。

`enable-remote-control` 和 `disable-remote-control` 为未来启动持久化启动设置。如果受管理的 app-server 已在运行，它们会重启它，使新设置立即生效。

顶层 `codex remote-control start` 为受管理的守护进程启用并持久化远程控制，覆盖已保存的禁用值。它按需启动或引导守护进程。普通 `codex remote-control` 在符合条件时使用受管理的守护进程；`codex remote-control --no-daemon` 运行单独的前台服务器。`codex remote-control stop` 停止受管理的守护进程，但不清除其已保存的远程控制偏好。`daemon start` 和 `daemon restart` 使用该已保存偏好。`daemon bootstrap` 根据 `--remote-control` 设置它（省略时为禁用）。

`stop` 先发送优雅终止请求，若配置的宽限期后进程仍存活，则强制终止进程。

所有会改变状态的生命周期命令都会按 `CODEX_HOME` 串行化，因此并发的 `start`、`restart`、`enable-remote-control`、`disable-remote-control`、`stop` 或 `bootstrap` 不会与其他进行中的生命周期操作竞争。

## 状态

守护进程在 `CODEX_HOME/app-server-daemon/` 下存储本地状态：

- `settings.json` 用于远程控制启动设置和 updater 偏好
- `app-server.pid` 用于 app-server 进程记录
- `app-server-updater.pid` 用于由 pid 支持的独立 updater 循环
- `daemon.lock` 用于守护进程范围的 lifecycle 串行化
