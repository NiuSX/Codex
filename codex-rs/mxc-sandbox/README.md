# 原生 Windows MXC 沙箱

本 crate 通过当前 Codex 可执行文件将命令直接路由到 Microsoft 公共 MXC V1 SDK，并继承 stdio。它需要可用的 Windows 进程安全环境（PSEC）。它从不调用 MXC 的 AppContainer 调度器、修改宿主 ACL、创建沙箱用户、运行 setup 或请求提权。现有的 Codex Windows 沙箱仍作为独立后端存在。

Windows 执行器每个进程记录一次带有 `available=true|false` 标签的 `codex.windows_mxc.available`。它独立于选择来衡量运行时可用性。不支持的 Windows 执行器会在执行前拒绝 MXC 请求。

`is_available()` 缓存公共 SDK 的 ProcessContainer 探测结果。这会检查 API 存在性和能力，而不创建安全环境；创建和特定请求的失败仍属于启动错误。当宿主无法强制执行时，SDK 会拒绝请求的拒绝路径。

wrapper 继承命令的管道或 ConPTY 控制台。MXC 以挂起状态创建子进程，在恢复前分配 kill-on-close job，并在工作负载完成期间保留原生策略。文件系统权限来自规范的 Codex 权限 profile，包括受保护的元数据 carveout。受支持的托管网络访问允许 IPv4 和 IPv6 回环客户端和服务器，包括专用代理监听器，同时拒绝直接的非回环出站和一般入站网络访问。Win32k 调用和桌面句柄仍可供 PowerShell 启动使用；剪贴板、输入注入以及桌面/系统控制限制仍然保留。

生成策略中的文件系统冲突由 BaseContainer 强制执行：等价路径拼写和符号链接/junction 别名采用最严格访问级别（`deny` > 只读 > 读写），而更具体的路径覆盖祖先授权。参见 [BaseContainer 路径优先级规则](https://github.com/microsoft/mxc/blob/main/docs/schema.md#overlapping-paths-for-windows-basecontainer)。

不要在卷扩展之前或之后调用 MXC 的共享 `normalize_object_conflicts`。其身份预检用于基于挂载的后端，当网络共享不支持 `FileIdInfo`，或受保护拒绝路径无法打开以获取元数据时，可能会拒绝本来可用的 Windows 策略。Codex 发送显式路径授权，而不进行对象身份查找。公共 SDK 确实会对缺失路径执行元数据检查：立即失败会产生警告，而超过五秒的检查会拒绝启动，包括在缓慢或不可达的网络共享上。我们有意接受两个别名限制：

- 硬链接名称保留独立的路径权限。允许的名称可以读取或修改与被拒绝或只读名称相同的文件；我们不会将所有名称收紧为对象级限制。
- 卷根扩展使用每个根声明的访问权限，而不会先协调别名。例如，可写的 `V:\` 加上指向 `V:\` 的只读 junction 可能生成可写的 `V:\projects` 授权。该生成的更具体授权允许通过任一名称写入，尽管根别名是只读的。

## 选择与 rollout

`windows.sandbox = "mxc"` 是严格模式。默认关闭的 `features.prefer_mxc` 在本地执行且未显式禁止本地绑定时会选择 MXC（如果可用）；否则应用旧版配置和 setup。远程执行器保持其已配置后端。命令失败从不触发后端回退。Desktop 可以在下一次本地 Windows 启动时根据已保存的 rollout 决策提供 `-c features.prefer_mxc=true`。门禁变更需要后续重新启动，回滚可能需要旧版 setup。`config/read` 保留已配置的沙箱；`windowsSandbox/readiness` 反映有效的本地选择。

## 启动契约

`create_command_args()` 像 Seatbelt 后端一样包装命令，使用执行器的 Codex 可执行文件作为原生 SDK 辅助程序。它携带一个类型化请求：规范的 `PermissionProfile`、策略 cwd、代理上下文和确切 argv。辅助程序从共享进程路径继承命令 cwd、环境和 stdio；策略 cwd 可以与命令 cwd 不同。

Windows MXC 在 wrapper 和显式子进程环境中都为宿主的已验证非空 `SystemDrive` 和 `LOCALAPPDATA` 值保留位置。调用方覆盖会被不区分大小写地替换；不可用的宿主值会在启动前失败，并给出指明变量名的诊断信息。Windows 可能会将子进程的 `LOCALAPPDATA` 虚拟化到宿主 profile 下的沙箱目录。

请求使用仅启动器的环境块，以将 Windows 命令行预算留给工作负载。载荷限制为 1,000,000 UTF-8 字节，块大小限制为 4096 字节；辅助程序会在原生进程创建前移除它们。使用 `codex sandbox windows` 通过与执行相同的准备路径进行调试。

## 限制与 Windows 验证

- 拒绝 glob 使用现有的 Windows 沙箱解析器，在启动前将匹配的文件和目录展开为具体路径。它具有与现有 Windows 沙箱相同的快照语义和扫描限制。
- 原生拒绝路径依赖宿主的能力探测。仅安装 Windows 更新并不被视为所有策略特性均已启用的证据。
- 当 MXC 是执行器选定的后端时，托管网络将 `allow_local_binding` 默认为 `true`。应用托管 requirements 后仍为 `false` 属于配置错误：原生宿主回环访问是双向的，且此处未集成 MXC 的 proxy-peer 身份模式。`true` 允许本地服务器和直接的宿主回环连接，并移除代理额外的私有网络目标检查。代理域规则仍适用于经代理的流量；直接 DNS 仍被拒绝。此默认值也适用于远程 Windows 执行器，且不会启用已禁用的网络。
- 只读卷根授权会递归而不枚举子项。可写卷根授权不递归，因此适配器授予根及其直接子项；运行中命令期间新增的子项不会隐式可写。
- 默认读取访问排除与策略或命令 cwd 无关的网络共享。显式读写授权仍受支持。无关共享不会进行对象身份探测，也不会为隐式读取而枚举。
- 原生 API 将路径和环境值表示为 Unicode 字符串。非 Unicode 值会失败，而不会进行有损转换。
- 空子进程环境仍使用 Windows 用户 profile 默认值。仅提供两个键会使其变成不完整的显式环境，因此 wrapper 的引导值会在 SDK 选择默认值前被移除。非空环境仍为显式，除了这两个宿主拥有的值。
- 当前台进程退出以及取消时，上游 runner 会终止剩余后代。两个现有 Windows 后端在正常退出后保留后代，因此分离的服务器目前在 MXC 下会失去该行为。要安全保留后代，需要更长生命周期的所有者来持有原生策略和 job。
- 命令本身仍受 Windows 命令行长度限制。
- 可移植测试验证策略转换和 wrapper 参数。实际强制执行、嵌套访问覆盖、替代路径编码、junction 和硬链接、受保护元数据、ConPTY 行为、进程树取消、代理隔离，以及与现有 Windows 和 Unix 沙箱的比较，需要在受支持的 Windows 和相应平台宿主上运行烟雾测试套件。请测试正常的 `powershell.exe` 和 `pwsh.exe` 命令路径，而不仅仅是 `cmd.exe`。

MXC git 修订版本随工作区依赖一起固定。原生启动错误返回时不会转储 SDK 的诊断缓冲区，其中可能包含命令或环境数据。
