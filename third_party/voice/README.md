# 原生语音源码输入

本阶段固定并准备一个私有捆绑的、基于 GStreamer 的音频运行时源码，包括其原生依赖和构建工具。它不编译原生库、不将其链接进 Codex，也不启用语音。

`sources.json` 记录 11 个归档的版本、URL 和 SHA-256 摘要：

| 用途 | 来源 |
| --- | --- |
| GStreamer 框架和插件源码 | `gstreamer`、`gst-plugins-base`、`gst-plugins-good` |
| 支持性原生库 | `glib`、`libffi`、`pcre2`、`zlib`、`proxy-libintl` |
| 音频编解码器 | `opus` |
| 构建工具，非运行时库 | `meson`、`ninja` |

GLib 的归档中还包含 `gvdb`；它被记录但不单独获取。这些输入不包含原生构建所需的完整平台工具链。

Bazel 使用标准 `http_archive` 规则从该 manifest 获取、校验、解包并缓存这些归档。从仓库根目录运行：

```sh
bazel build //third_party/voice:sources
```

若要在没有 Bazel 的情况下离线准备，请使用 Python 3.12 或更新版本，以及一个文件名与 manifest 匹配的现有归档目录：

```sh
python3 third_party/voice/prepare_sources.py --archives /path/to/archives --output /path/to/new-sources
python3 -m unittest discover -s third_party/voice -p 'test_*.py'
```

适配器会校验归档摘要和边界，然后使用 Python 的 `tarfile` 数据过滤器解压。它在受支持时保留链接，在无法创建链接时（包括 Windows）复制其归档目标。它会拒绝已存在的输出目录，并清理不完整的输出。`prepared.json` 记录的是成功准备，而不是之后对解压树所做编辑的完整性。

普通 CLI 构建不会运行任一流程。Bazel 的 `:sources` 目标是 `manual` 的，因此通配构建不会获取这些归档。`:source_inputs` 为独立消费方导出 manifest 和适配器；`:sources` 暴露带 Bazel 构建元数据的已解压归档。两个目标都不编译库。

校验和确立的是输入身份，而非安全性或许可证批准。原生编译、最终 Cargo/Bazel 链接、安装的包、最低操作系统支持以及双工音频验证仍属于独立阶段。这些输入并不确立与 Rust 消费方共享 Opus 构建，也不确立依赖数量减少。

Rust `opus` 0.4.0 可通过 Socket 获得。添加 Rust 传输依赖并建立共享 Opus 构建仍是单独的集成工作。

## 原生开发输入

私有原生 CI job 还会从同一个已检查的前缀发出 `sdk.tar.gz`。它包含头文件（包括目标的 GLib 配置）、开发库名称、导入/静态库和 pkg-config 元数据。`sdk.json` 记录目标、源码提交、固定的 manifest 以及每个导出文件的哈希。共享库字节必须与原生检查回执匹配；其他开发文件在导出期间做哈希。这是来源证明，不是真实性检查。

Meson 使用其标准选项生成可重定位的 pkg-config 元数据。消费方必须将 `PKG_CONFIG_LIBDIR` 限制为该 SDK，清空 `PKG_CONFIG_PATH`，并对 libffi/PCRE2/zlib 元数据也使用 `pkg-config --define-prefix`。只导出所需的原生元数据；采集 Opus 使用 `opusic-sys`。SDK 导出不会改变原生库加载器路径。这些构建输入不会替代单独的运行时投影，也绝不会被复制到用户的 Codex 包中。最终辅助程序链接和移动包后的执行仍是单独的集成工作；导出 SDK 不会启用语音。

Rust GStreamer 绑定还会链接 GLib 的 GIO 库。其 pkg-config 元数据包含在 SDK 中，运行时准备将其加载器身份与七个插件一起视为显式依赖根。GIO 来自同一个固定的 GLib 构建；它不是另一个源码包或 GStreamer 插件。其传递导入必须满足相同的私有库和系统导入检查。

## 原生构建配方

`bazel build //third_party/voice:native_prefix` 使用 Bazel 声明的源码归档、C/C++ 编译器和 SDK 标志、LLVM ranlib、CMake、Make、pkg-config 和 Python 运行相同的配方。它支持 x64/ARM64 上匹配的原生 macOS 和 Linux GNU 2.28 工具链目标；Windows 继续使用下面的独立配方。macOS 最低版本来自选定的 CcToolchain。此 manual 目标不属于普通通配 CLI 构建。
Mac libffi 部分链接需要 Command Line Tools 中的 Apple `/usr/bin/ld`；LLVM 编译器和普通最终链接标志仍在使用。

根模块为所有 foreign_cc Make 消费方（包括 pkg-config 的 bootstrap）注册现有的固定构建版 Make 工具链，而不是选择宿主 Make。该配方仍需要宿主的标准 Unix 工具和 `/bin/bash`；它不是完全封闭的构建。

该目标导出原始 `prefix.tar` 和 `built.json` 回执（`receipt` 输出组）。这些是构建输入，不是可重定位 SDK 或运行时包。此目标不提供 Rust GStreamer 构建脚本注解或辅助程序加载器路径变更。上游构建失败日志会出现在 action 输出中。

`build_native.py` 在新的输出目录中使用相同归档运行未经修改的上游构建系统。Unix 构建接受重复的 `--c-flag=...`、`--cxx-flag=...`、`--link-flag=...` 以及可选的 `--ar`/`--ranlib` 输入。这些覆盖在 Windows 上会被拒绝；环境中的标志仍被忽略。
Libffi 使用编译器响应文件，在 configure、递归 Make 和 libtool 过程中保留字面定义。响应文件路径不得需要 shell 引用。其 Autoconf 配方无法保留包含空白的标志；这些标志会被拒绝。
声明的归档器和 ranlib 路径用于 libffi 时不得需要 shell 引用。
请显式指定目标以及现有编译器、CMake、make、pkg-config 和 shell 路径。它需要匹配的原生宿主：GNU Linux、macOS 或 Windows MSVC，x64 或 ARM64。

在 macOS 上，使用 `--deployment-target` 指定现有的 release 部署目标；宿主操作系统版本不能作为可接受的默认值。
Windows 需要常规的 Visual Studio SDK 环境、Cygwin GNU make、bash/cygpath、上游 libffi 所需的 Automake 1.18 标准 `ar-lib`、原生 Windows pkgconf，以及指向 NMake 的 `--bootstrap-make`。
该配方不会安装这些构建前置条件，也不会给上游源码打补丁。
可选的 `--windows-build-inputs <json>` 参数记录对这些工具的显式选择，包括目标特定的 MSVC 汇编器、链接器、库管理器、检查器、Windows SDK 资源/manifest 工具、Python 以及 include/library 根目录。
现有的私有 CI 驱动从其配置好的 VS/Cygwin 环境提供此输入。在此模式下，配方会检查命名的工具是否解析到选定的文件，将 MSVC 置于 Cygwin 不同的 `link.exe` 之前，并排除无关的继承 PATH 和 SDK 条目。确切选择保留在构建回执中。
JSON 使用 `schemaVersion: 1`、`target`、`tools`（角色到绝对文件路径）、`systemRoot`，以及绝对目录数组 `INCLUDE`/`LIB`。CLI 工具参数必须与记录的选择一致。未提供此参数时，独立配方继续使用正常的 Visual Studio 环境。

这选择的是已经安装的输入；它不会对其支持文件做哈希、对构建进行沙箱化、提供 Bazel Windows provider 或发布构建工具。这些仍需要完整声明的编译器/bootstrap 闭包以及经批准的公开可读输入。现有的私有 Cygwin release 资产不满足公共自构建访问的要求。没有为了掩盖这一缺口而禁用 Windows 支持。
私有 CI bootstrap 在使用前验证官方 Cygwin 安装程序和原生 pkgconf MSI 哈希。它还会在使用签名元数据离线安装之前，对照固定的归档和成员哈希验证保留的 Cygwin 包快照。已安装的包/版本集合必须与快照 manifest 完全匹配。
MSI 以管理方式提取到 job 存储中，不进行系统安装。
Cygwin 在 ARM64 上以 x64 模拟运行；编译器探测和生成的 DLL 仍必须匹配真正的原生目标。原生 pkgconf 会重定位 libffi 的 POSIX 前缀元数据；CI 会拒绝残留的 Cygwin 路径。这些是构建前置条件，不是随附的运行时组件，也不是语音可用的证据。

CMake 库使用相对安装 runpath（Linux 上为 `$ORIGIN`，Mac 上为 `@loader_path`），Mac 上使用 `@rpath` 安装名。Linux Meson 链接使用 `$ORIGIN:$ORIGIN/..`，匹配 `lib/` 中的库和 `lib/gstreamer-1.0/` 中的插件。Mac Meson 和 libffi 仍需要打包时修正；这些选项并不能让所有 Mac 库在安装时可重定位。

输出位于 `prefix/` 下，构建工具位于 `tools/` 下，日志位于旁边。`build-state.json` 记录已完成的命令和失败；`built.json` 仅在所有构建/安装命令成功时才存在。失败的构建会保留其日志，重试时必须使用新的输出目录。CMake 编译器识别日志和记录的工具/配置输入仍是构建来源信息的一部分。

该配方禁用可选插件和 Meson 回退依赖解析，并将 pkg-config 限制在此前缀。只有系统 ABI 库/框架可以保持外部依赖；运行时闭包检查必须独立验证这一点。`//third_party/voice:build_inputs` 向 Bazel 暴露配方和源码输入。此 filegroup 或成功的前缀构建都不能证明最终的 Cargo/Bazel 链接、安全的私有运行时加载，或安装了具备语音能力的 Codex 包。

## 私有 macOS 运行时投影

`macos_runtime.py --prefix <extracted-prefix> --receipts <native-ci-receipts> --target <macOS-triple> --output <fresh-directory>` 会先验证原生回执、源码 manifest、逐文件摘要和 Mach-O 架构，然后投影七个显式插件及其声明的库依赖。它会移除 SDK 别名和构建机 runpath，相对于每个加载器重写私有导入，并仅重新生成开发用 ad-hoc 签名。输入保持不变。
输出必须是新的且位于输入目录之外；失败时只移除该新输出。`runtime.json` 记录源文件和转换后文件的身份。Xcode 的 `xcrun llvm-objdump` 检查 Mach-O 头和加载命令；准备器读取其输出并执行包依赖策略，而不是自行解码二进制结构。`install_name_tool` 仍负责重写路径。`runtime.py` 负责共享的回执检查、依赖选择、验证复制和清理；每个平台负责其二进制格式和加载器变更。输出包含性使用文件系统身份检查，并在转换前再次检查复制的字节，使输入变化无法静默使源回执失效。

这是仅用于开发的载荷，不是签名分发包，也不是音频行为的证明。仅动态依赖、原生辅助程序链接、LGPL 声明、生产签名/公证、Windows/Linux 加载和安全批准仍属于单独要求。投影过程不会启动任何麦克风、设备、插件扫描器或后端。请在 macOS 上使用 Python 3.12 或更新版本运行其原生重定位测试。

## 私有 GNU Linux 运行时准备

`linux_runtime.py` 接受相同的前缀、回执、目标和输出参数。它直接读取有界的 ELF64 头、段和动态表，并接受 x64/ARM64 GNU Linux 库。共享的 Python 协调器选择七个插件及其声明的依赖，而不改变其字节。原生构建必须已经生成相对于包的 runpath；较旧的绝对路径会被拒绝并给出重建说明。输出保留 `lib/gstreamer-1.0/`，使这些相对路径保持有效。加载器审计/过滤依赖和携带路径的导入会被拒绝。原生测试需要 Python 3.12、C 编译器和 `patchelf`；后者用于构造格式错误的输入，在准备期间不需要，也不会随运行时发布。输出仅用于开发，使用宿主机 glibc，并不确立 musl 或最低 glibc 支持、仅动态依赖闭包、辅助程序加载策略或语音可用。

## 准备 Bazel 的原生构建输出

`bazel build //third_party/voice:native_runtime` 使用现有的平台检查和准备代码准备选定的 Mac 或 GNU Linux 前缀归档。它检查已完成的构建回执、记录当前工作区构建提交、检查物理库并准备经过验证的副本。这些回执描述构建输入和检查结果；它们不是签名或发布批准。

此 manual 目标需要与独立平台准备器相同的主机检查/签名工具。它不链接 Rust、不改变 Windows 构建、不组装 CLI 包，也不启用语音。准备好的运行时是后续步骤的输入。

`native_sdk` 输出从同一个已检查构建导出已有的开发 SDK。Unix Bazel Rust 绑定保留其上游 pkg-config 版本检查，限于此 SDK 和声明的 pkg-config 可执行文件。受支持的 `system-deps` 搜索路径覆盖将链接指向 `native_link` 准备好的库；其 GStreamer 链接器标志覆盖会移除 SDK 的绝对 rpath。标准 CcInfo 提供相对 Bazel runpath 和显式 runfile。规范 ABI 名称和开发别名保持在一起，包括传递原依赖。不使用宿主库回退或版本探测绕过。插件及其 manifest 与这些相同的规范库一起导出；绑定和插件导入必须解析到每个库的同一个物理副本。Cargo 仍消费显式提供的 SDK；Windows MSVC 和最终安装的辅助程序加载器路径仍属于单独的打包步骤。这不会启用语音。

## 私有 Windows 运行时准备

`windows_runtime.py` 对 x64/ARM64 MSVC 构建前缀接受相同参数。MSVC 现有的 `dumpbin` 读取 PE 头、依赖和导出；Python 适配器应用包策略，而不遍历二进制结构。
它检查有界的 PE32+ 导入表，使用不区分大小写的 DLL 身份，并将七个插件及其声明的依赖复制到一个私有 `bin/` 目录，不改变 DLL 字节。延迟导入、托管 DLL 和转发导出不受支持，会被拒绝。原生测试需要 MSVC 和 Python 3.12；它们仅使用 DLL 目录和 System32 搜索标志加载移动后的 DLL。
此开发载荷预期已安装 Windows Universal CRT 和匹配的 Microsoft Visual C++ 运行时（`VCRUNTIME140.dll`）。后者不是保证存在的操作系统组件。发布再分发/许可、Authenticode 策略和实际辅助程序加载仍属于单独要求；此脚本不安装或再分发 Microsoft 运行时文件，也不启用语音。
# Windows Bazel 输入和 action

命名的 `native_prefix_windows_{x86_64,aarch64}`、`native_runtime_windows_{x86_64,aarch64}` 和 `native_link_windows_{x86_64,aarch64}` 目标使用现有的原生配方、运行时检查和 SDK 导出。这些目标仅限 MSVC。它们需要匹配架构的原生 Windows 执行；不是交叉构建。通用 Rust 消费方别名在这些输入之后单独连接。

请显式提供完整的已安装 Cygwin/pkgconf 仓库。对于公共 Windows 构建，`.github/scripts/setup-voice-windows.ps1 -Target x86_64-pc-windows-msvc -SnapshotArchive <path>`（位于 codex-internal 的 `public/` 下）会验证固定的归档以及每个输入的大小和 SHA-512 摘要，然后对照其签名元数据运行离线安装器。ARM64 使用 `aarch64-pc-windows-msvc`，并在模拟下使用相同的 Cygwin x64 工具。已安装的工具树保留在 CI 临时目录中，绝不会添加到 Codex 包中。上游镜像的签名元数据会随时间变化，因此必须单独提供归档快照。私有 CI 会对照其现有固定归档验证此公共 bootstrap。公共 release CI 从 `voice-cygwin-snapshot.json` 指定的公共 `openai/codex` release 获取相同的哈希固定构建输入。该 release 还会在 `cygwin-build-sources.tar` 下提供相应的上游源码归档，并带有自己的大小和 SHA-256 固定项。这些 Cygwin 工具只在构建 runner 上运行；两个归档都不会包含在用户的 Codex 包中。

默认的 `windows_installed_tools` label 设置为空，如果 Windows action 需要它则会失败。这使普通公共依赖查询独立于私有配置；它不会在请求的 Windows 构建中静默省略工具。该模块不会下载该已安装工具树，也不接受编译器许可证。

配置完成后，原生 PowerShell 调用为：

```powershell
$hostArch = $env:PROCESSOR_ARCHITEW6432
if (-not $hostArch) { $hostArch = $env:PROCESSOR_ARCHITECTURE }
bazel build //third_party/voice:native_link_windows_x86_64 `
  --platforms=//:local_windows_msvc `
  --inject_repository="voice_windows_tools=$env:VOICE_WINDOWS_BAZEL_REPOSITORY" `
  --//third_party/voice:windows_installed_tools=@voice_windows_tools//:tools `
  --action_env="SystemRoot=$env:SystemRoot" --host_action_env="SystemRoot=$env:SystemRoot" `
  --action_env="PROCESSOR_ARCHITECTURE=$hostArch" --host_action_env="PROCESSOR_ARCHITECTURE=$hostArch"
```

在原生 ARM64 Windows 上使用 `native_link_windows_aarch64`。现有的 MSVC 许可证接受要求仍然适用。`SystemRoot` 必须是固定的 action 值，而不是继承形式 `--action_env=SystemRoot`；Bazel 分析无法检查该继承值。action 会验证 Windows 命令目录，并根据声明的输入构造其工具搜索路径，而不是开发者 PATH 条目。

编译器、SDK、Python 和 CMake 输入使用现有的固定版本仓库。CMake 和 Cygwin 在 ARM64 上以 x64 模拟执行；编译器、SDK 工具、Python 和 pkgconf 匹配原生架构。完整的支持、include 和库文件都被声明，已安装的入口点必须匹配提供的目标/架构 manifest 并属于该声明的工具树。这不会将调用方提供的文件变成经过认证的输入：配置过程仍承担该责任。这些构建工具绝不应进入发布的 Codex 包。

Windows 链接输入将 SDK 导入库与对应的准备好的 DLL 配对。DLL、插件和回执保留在正常 native-link runfiles 布局下；Windows 不获得 ELF 或 Mach-O 运行时搜索标志。此能力仍需真实的原生 x64/ARM64 Bazel 执行和消费方验证，之后才能确立完整的 Windows 语音支持。现有直接原生配方在 Windows 上通过并不能证明这条新的 Bazel 输入和执行路径。
