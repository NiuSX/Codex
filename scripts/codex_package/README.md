# Codex 包构建器

本包包含 `scripts/build_codex_package.py` 背后的实现。顶层脚本是稳定的可执行入口；这些模块按职责拆分打包逻辑。

通过 `just` 运行构建器：

```bash
just assemble-codex-package --help
just assemble-codex-package --variant codex-app-server
just assemble-codex-package --target x86_64-unknown-linux-gnu
```

构建器会创建一个规范的 Codex 包目录：

```text
.
├── codex-package.json
├── bin
│   ├── <entrypoint>[.exe]
│   ├── codex-code-mode-host[.exe]
│   └── codex-exec-server[.exe]
├── codex-resources
│   ├── bwrap                             # 仅 Linux
│   ├── codex-command-runner.exe          # 仅 Windows
│   └── codex-windows-sandbox-setup.exe   # 仅 Windows
└── codex-path
    └── rg[.exe]
```

包目录是主要产物。`.tar.gz`、`.tar.zst` 和 `.zip` 等归档格式是该目录的序列化形式。`codex-package.json` 中的 `execServer` 字段声明了打包的执行器。安装器利用该字段的存在来修复缺失的执行器，同时兼容早于独立二进制产物的旧包。

如果省略 `--target`，构建器使用当前宿主平台的发布目标。在 Linux 上，该默认值是 musl 目标，以匹配 Codex 发布产物；如需本地原生 glibc 构建，请显式传入 GNU Linux 目标。如果省略 `--package-dir`，构建器会创建新的临时目录，并在构建完成后打印其路径。

`--variant` 标志选择包的入口点。支持的变体为 `codex` 和 `codex-app-server`。`--package-version` 标志设置 `codex-package.json` 中的版本；默认取 `codex-rs/Cargo.toml` 中的 `[workspace.package].version`。

## 源码构建产物

当需要源码构建且未提供预编译覆盖时，构建器会在每个包的一条分组 `cargo build` 命令中构建本仓库产物：

- 所有目标：选定的入口点，除非提供了 `--entrypoint-bin`
- 所有目标：`codex-code-mode-host`，除非提供了 `--code-mode-host-bin`
- 所有目标：`codex-exec-server`，除非提供了 `--exec-server-bin`
- Linux 目标：`bwrap`，除非提供了 `--bwrap-bin`
- Windows 目标：`codex-command-runner` 和 `codex-windows-sandbox-setup`，除非提供了对应的预编译辅助程序标志

默认 cargo profile 是 `dev-small`，因为本地迭代应优先快速、小体积构建。发布任务应传入 `--cargo-profile release` 和显式目标。已经构建并完成签名/公证入口点的发布任务应传入 `--entrypoint-bin`，使包包含该确切二进制，而不是重新构建。

发布任务同样应传入 `--code-mode-host-bin` 和 `--exec-server-bin`，使包在入口点旁边保留已签名的 host 和执行器。

在 Linux 和 macOS 上，构建器会从 release profile 源码构建的入口点、code-mode host 和执行器的**包内副本**中剥离符号。Cargo 输出保留符号以便调试。默认的 `--strip auto` 也会逐字节保留开发/profiling 构建和预编译输入，包括签名。使用 `--strip all` 也会剥离预编译的第一方可执行文件副本，使用 `--strip none` 则在所有包副本中保留符号。应在生产签名之前剥离；`--strip all` 不适用于必须保留发布签名的输入。Windows MSVC 符号是单独的 PDB 文件，不会包含在包中。

macOS 使用 `xcrun strip -S -x`，与发布流水线一致并保留可执行文件的 ad-hoc 签名。Linux 使用 `llvm-strip`、带目标前缀的 GNU strip，或在宿主架构匹配时使用原生 GNU strip。交叉构建时请安装 `llvm-strip` 或传入 `--strip-tool /path/to/target-strip`。缺少工具或剥离失败会导致构建失败；请使用 `--strip none` 显式退出剥离。第三方资源原样复制。特别是，在 `bwrap` 的完整性摘要被嵌入 Codex 后，绝不要剥离 `bwrap`。

已经构建包资源二进制的发布任务还应传入相应资源标志：Linux 包使用 `--bwrap-bin`，Windows 包使用 `--codex-command-runner-bin` 和 `--codex-windows-sandbox-setup-bin`。这样在签名后，创建包归档就只是纯暂存步骤，无需重新构建资源。

当构建器为 Darwin 或 Linux 目标源码构建入口点时，它会在调用 Cargo 之前下载并验证匹配的 Codex 构建 V8 发布对，并为该构建设置 `RUSTY_V8_ARCHIVE` 和 `RUSTY_V8_SRC_BINDING_PATH`。Windows 目标保持 Cargo 的 release 构建 MSVC 产物路径。当两个变量都已设置时，显式覆盖仍然优先。设置 `V8_FROM_SOURCE=1` 可让构建使用 `v8` crate 的源码构建路径。

`rg` 不从本仓库构建，因此构建器会从 `scripts/codex_package/rg` 的 DotSlash manifest 获取它。下载的归档缓存在 `$TMPDIR/codex-package/<target>-rg` 下，并且只有在记录的尺寸和 SHA-256 摘要验证通过后才会复用。传入 `--rg-bin` 可使用本地 ripgrep 可执行文件。
