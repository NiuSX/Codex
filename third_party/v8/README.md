# `rusty_v8` 消费方产物

本目录将 `v8` crate 接入精确版本的 Bazel 输入。Bazel 消费方在 Darwin、GNU/musl Linux 和 Windows MSVC/GNU 上从源码构建 V8 归档并生成匹配的 Rust 绑定。`MODULE.bazel` 将 `RUSTY_V8_ARCHIVE` 和 `RUSTY_V8_SRC_BINDING_PATH` 连接到 `@v8_targets` 中这些面向消费方的选择器副本：

- `//third_party/v8:rusty_v8_archive_for_target`
- `//third_party/v8:rusty_v8_binding_for_target`

Bazel `v8` crate 及其原生源码目标启用 V8 的进程内沙箱和指针压缩。

本地 Cargo 构建仍默认使用上游预编译的 `rusty_v8` 归档。选定的 Cargo CI、release 和包构建会用 Codex 发布资产覆盖 `RUSTY_V8_ARCHIVE`/`RUSTY_V8_SRC_BINDING_PATH`。

源码目标强制采用工作区运行时和沙箱/指针压缩 ABI。release-pair 目标强制采用旧版或沙箱 ABI 以及 Chromium 固定版本的运行时。目标 CPU 跟随指定的产物。这些 V8 设置属于内部细节；调用方无需传入单独的 V8 feature 或 libc++ 标志。

当前固定版本：

- Rust crate：`v8 = =152.2.0`
- Bazel 构建嵌入的上游 V8 源码：`15.2.124.1`

## 升级到新的 `v8` 发布版本

以下是维护者进行版本升级的流程：

1. 升级 `v8` crate 版本并刷新 `codex-rs/Cargo.lock`。
2. 使用[源码依赖更新流程](#updating-source-dependencies)更新 `MODULE.bazel` 中的 Bazel 版本化输入，以及 `third_party/v8/dependencies.bzl` 和 `abseil_repository.bzl` 中的源码固定项。通过查询源码归档并为每个受支持平台生成 Torque 和快照来验证导入的源码分组。如果 V8 更改了其 BUILD 节布局，导入器会失败，而不会静默使用旧清单；请更新该边界并审查其固定的特性和 CPU 选择。然后刷新下面匹配的校验和 manifest 及生成的校验和。
3. 发布 release-candidate PR，并验证 `v8-canary` 通过。
4. 如果 canary 通过，发布 release tag 并执行 release 构建。
5. 独立验证已发布的 Codex 构建校验和 manifest，并将其 SHA-256 摘要记录到 `third_party/v8/rusty_v8_<version>_release_manifests.sha256`。
6. release 构建完成后，在 candidate 分支上重新运行构建，验证最终产物能够构建并通过测试。

更改预编译 `rusty_v8` `http_file` 输入时，请保持提交的校验和 manifest 与 `MODULE.bazel` 同步：

```bash
python3 .github/scripts/rusty_v8_bazel.py update-module-bazel
python3 .github/scripts/rusty_v8_bazel.py check-module-bazel
```

对于全部八组已发布配对，请先将每个已发布的 `rusty_v8_ptrcomp_sandbox_release_<target>.sha256` 与已提交的 `rusty_v8_<version>_release_manifests.sha256` 对照验证。将验证后的归档和绑定校验和复制到 `rusty_v8_<version>.sha256`，然后运行以下命令。它们会校验每个匹配的 `http_file` 条目，CI 会阻止校验和漂移。

已发布 release 资产预期位于以下 tag：

- `rusty-v8-v<crate_version>`

对应的原始资产名称为：

- `librusty_v8_release_<target>.a.gz`
- `src_binding_release_<target>.rs`

在沙箱 rollout 期间，启用沙箱的资产会与上述当前资产一起发布在同一 tag 上，其原始名称带有 Rust crate 的沙箱特性后缀：

- `librusty_v8_ptrcomp_sandbox_release_<target>.a.gz`
- Windows MSVC 上的 `rusty_v8_ptrcomp_sandbox_release_<target>.lib.gz`
- `src_binding_ptrcomp_sandbox_release_<target>.rs`

专用的发布工作流是 `.github/workflows/rusty-v8-release.yml`。带 tag 的运行会直接从 Bazel 依赖图构建 release 产物：

- `//third_party/v8:rusty_v8_release_pair_x86_64_apple_darwin`
- `//third_party/v8:rusty_v8_release_pair_aarch64_apple_darwin`
- `//third_party/v8:rusty_v8_release_pair_x86_64_unknown_linux_gnu`
- `//third_party/v8:rusty_v8_release_pair_aarch64_unknown_linux_gnu`
- `//third_party/v8:rusty_v8_release_pair_x86_64_unknown_linux_musl`
- `//third_party/v8:rusty_v8_release_pair_aarch64_unknown_linux_musl`

同一次运行还会构建匹配的沙箱配对目标：

- `//third_party/v8:rusty_v8_sandbox_release_pair_x86_64_apple_darwin`
- `//third_party/v8:rusty_v8_sandbox_release_pair_aarch64_apple_darwin`
- `//third_party/v8:rusty_v8_sandbox_release_pair_x86_64_unknown_linux_gnu`
- `//third_party/v8:rusty_v8_sandbox_release_pair_aarch64_unknown_linux_gnu`
- `//third_party/v8:rusty_v8_sandbox_release_pair_x86_64_unknown_linux_musl`
- `//third_party/v8:rusty_v8_sandbox_release_pair_aarch64_unknown_linux_musl`

该工作流还会从上游 `rusty_v8` 源码构建启用沙箱的 `x86_64-pc-windows-msvc` 和 `aarch64-pc-windows-msvc` 归档/绑定对。这些特定 ABI 的输出无法由 Codex 的 Bazel Windows GNU 工具链生成。

Bazel 依赖图固定了 `rusty_v8 v152.2.0` 使用的相同 libc++、libc++abi 和 llvm-libc 源码修订版本。命名的 release 和 sandbox-release 配对目标会选择这些头文件，并将匹配的运行时对象合并进最终静态归档，使消费方能够使用 `v8` crate 默认的 `use_custom_libcxx` 特性进行链接。该 profile 将对象文件和捆绑运行时保持在 Chromium 的 `std::__Cr` ABI 命名空间中，而不是将这些对象与工具链 libc++ 的默认命名空间混合。选定的 Cargo release 和包构建使用这些已发布归档。显式 Bazel 预编译归档目标仍可用；在 Linux 上，它们解压到私有输出，并弱化 `gnu_libcxx_shared_exception_symbols.txt` 中列出的十个共享 `std::logic_error` 和 `std::runtime_error` 构造函数与赋值入口点。libc++ 在跨内联 ABI 命名空间时将异常函数保留在 `std::` 中；如果两个运行时都被链接，工具链的定义将优先。接受 Chromium 的 `std::__Cr::string` 的构造函数在 V8 归档中保持强符号。已验证的输入和生产者归档从不被修改。这依赖于 libc++ 的共享异常对象 ABI；任一 libc++ 修订版本的更新都必须保持原生 GNU 链接/运行时检查通过。上述 Bazel 配对目标直接指向源码目标，因此新的 release 或 canary 绝不依赖较旧的已发布副本。

Windows x64 和 ARM64 沙箱归档及匹配的 Rust 绑定使用选定的封闭 `@llvm` clang-cl 工具链及其声明的 Microsoft SDK：`//third_party/v8:v8_152_2_0_x86_64_pc_windows_msvc_bazel` 和 `//third_party/v8:v8_152_2_0_aarch64_pc_windows_msvc_bazel`。生产者选择器 `//third_party/v8:rusty_v8_native_windows_archive_for_target` 和 `//third_party/v8:rusty_v8_native_windows_binding_for_target` 直接选择源码输出。两者使用相同的沙箱、指针压缩、目标 CPU 和 Chromium libc++ profile。绑定使用 V8 编译后的头文件和宏定义，使其大小与归档一致，包括 CppGC 成员。

Windows 分发包对 V8、Chromium libc++ 及其原生依赖使用已发布的 MSVC 宽字符 stdio 模式（`_CRT_STDIO_ISO_WIDE_SPECIFIERS=0`）。原生 Windows CI 会检查 COFF 指令和链接，并在 x64 和 ARM64 上运行一个标准 MSVC C++ 消费方，包含 `<cstdio>` 并调用 `v8__V8__IsSandboxEnabled()`。Cargo 会对该暂存归档及其生成的绑定运行 V8 运行时测试。

树内 Bazel 消费方链接另一个从源码构建的归档，使用封闭工具链的 ISO stdio 模式（`1`）和匹配的绑定。两对都使用相同的 V8 源码、沙箱配置和固定的 Chromium libc++。

绑定生成通过标准 rules_rs 工具链使用已发布的封闭 hermeticbuild bindgen v0.0.4 可执行文件。其内嵌的 LLVM 23.1.2 libclang 与选定的 LLVM 资源头匹配；Codex 不从源码构建 bindgen 或 libclang。

绑定生成复用 `V8_COPTS`，包括 MSVC 上的原生 `/std:c++20`。clang-cl bindgen action 在 CL driver 模式下透传工具链和调用方参数，而不翻译其头文件搜索或警告语义。

自有的引擎策略保留 GN MSVC 对 GC 管理微任务队列、随机 Wasm 模块生成、禁用即将弃用警告以及外部 TypedArray 后备存储的默认设置。其他源码目标保留已发布的 Unix 策略，包括 64 字节内联 TypedArray 阈值。生成的 Rust 绑定使用相同阈值；切勿将原生 64 字节阈值与 GN 的零大小绑定常量配对。这些是固定的平台选择，而不是额外的开发者构建开关。

私有 libc++ profile 设置 `@llvm//config:nostdincxx`，并显式提供 Chromium 固定的 libc++ 头文件和归档。Windows MSVC profile 还设置 `@llvm//config:nostdlibxx`。这些设置仅作用于目标：无关的执行工具保留其默认 C++ 运行时。V8 自己的生成器二进制会在执行转换后显式重新应用私有运行时策略。这两个标志都不会抑制 C 头文件、SDK、CRT、compiler-rt 或独立 unwinder。

原生 Windows V8 工作流拥有这些交叉构建目标所需的经批准 Linux 执行环境，并使用静态 CRT 构建它们。

Torque 和其他普通生成器在 Linux 上执行。MSVC 快照生成器是用相同 `@llvm` 工具链编译的 Windows 载荷。`rules_wine` 选择在 Windows 上直接执行，或在 Linux 上通过其固定版本的 Wine 运行时执行。Linux ARM64 worker 使用运行时自带的 FEX 运行 x64 生成器；x64 和 ARM64 目标都使用现有的 `//:rbe` 平台。这保持了 V8 的 Windows 宿主 unwind 写入器启用，包括生成的 `.pdata`/`.xdata`。ARM64 构建请选择 `@llvm//platforms:windows_aarch64_msvc`。

原生 Windows ARM64 使用 ARM64 生成器生成 ARM64 快照。其他 MSVC 组合使用 x64 生成器，包括 V8 的 x64 宿主 ARM64 生成器。现有的 GNU 快照 action 及其 Windows 本地 CI 执行保持不变。现有的 MSVC 汇编到 C++ 转换也保留。

Darwin 和 Linux 的 release 与 CI Cargo 构建使用 `RUSTY_V8_ARCHIVE` 加下载的 `RUSTY_V8_SRC_BINDING_PATH` 直接指向这些 `openai/codex` release 资产。我们不使用 `RUSTY_V8_MIRROR`，因为上游 `v8` crate 硬编码了 `v<crate_version>` tag 布局，而我们的产物发布在 `rusty-v8-v<crate_version>` 下。

切勿跨 crate 版本混用产物。归档和绑定必须与 `codex-rs/Cargo.lock` 中解析出的确切 `v8` crate 版本匹配。

## 源码依赖归属

Darwin、Linux GNU/musl 和 Windows 源码目标消费由 Codex 拥有的 Abseil、Highway、simdutf、ICU、fast_float、dragonbox 和 fp16 仓库。`dependencies.bzl` 声明固定的导入项；这里的 `*.BUILD.bazel` overlay 声明 V8 使用的目标。Abseil、Highway 和 simdutf 通过 `dependency_config.bzl` 应用其 C++ 运行时设置；ICU 在其自己的 overlay 中定义设置。

`engine_repository.bzl` 获取固定版本的 V8 源码并安装 Codex 的引擎 BUILD 到 `@v8`。每次获取时都会从固定的上游 BUILD 读取源文件分组，包括新增、删除或重排的分组。导入器会拒绝缺失的边界、格式错误或空的分节，以及新的编译目标。只跳过两个已知的 Dragonbox 和 FP16 声明，因为依赖 overlay 已提供它们。`v8_binary` 是有效的 V8 语法，但升级时必须对照自有引擎 BUILD 审查编译目标。

上游 `bazel/config` 平台和 CPU 包被复用；只有 CPU 设置从 CLI 标志改为内部设置。`v8_defs.patch` 记录了这一变更以及 Codex 相对上游 `bazel/defs.bzl` 的差异：内部 ABI/运行时设置及其可见性、libc++ 头文件/运行时、Windows 编译器和链接器设置以及快照生成。所有引擎规则（包括 Torque 和 V8 的测试配置辅助函数）都从该文件加载。引擎 BUILD 拥有特性策略和依赖目标。ABI、运行时和 CPU 设置由 `artifact_profile.bzl` 为源码和 release-pair 目标一起选择。

V8 的私有 Abseil 从固定的 20250814.1 源码构建，并使用 `codex_v8_lts_20250814` 作为其受支持的内联命名空间选项。Protobuf 保留常规的共享 Abseil 模块及其 `lts_20250814` 命名空间。两者可以链接进同一个二进制文件，而不会互相介入为不同 C++ 运行时构建的函数。V8 的依赖项不需要在共享 `rules_cc` 库中添加钩子。

### 更新源码依赖

这些依赖会在每次 V8 源码升级时一起评审。没有源码固定项的自动更新器：上面的预编译校验和命令及其 CI 检查只验证已发布的归档/绑定对，而不验证这些源码修订版本。Bazel 会验证声明的下载哈希和 Git 修订版本；它不会替我们选择它们。

以根 `MODULE.bazel` 中 `engine_repository(name = "v8")` 的 V8 tag（当前为 `15.2.124.1`）作为输入。阅读该 tag 的**未打补丁** `DEPS` 和 `MODULE.bazel`；`@v8` 故意不包含上游的 MODULE。升级时还应对照新的 `bazel/defs.bzl` 审查 `v8_defs.patch`，并运行 V8 源码 canary。补丁能干净应用本身并不能验证新的上游默认值或代码生成行为。

```bash
v8_tag=15.2.124.1 # 替换为本次升级选定的 V8 源码 tag。
gh api "repos/v8/v8/contents/DEPS?ref=$v8_tag" \
  -H 'Accept: application/vnd.github.raw+json' |
  rg -n -A 2 "'third_party/(highway/src|icu|dragonbox/src|fp16/src|fast_float/src|simdutf)'"
gh api "repos/v8/v8/contents/MODULE.bazel?ref=$v8_tag" \
  -H 'Accept: application/vnd.github.raw+json' | rg 'bazel_dep\(name = "abseil-cpp"'
```

- `v8_highway`、`v8_icu`、`v8_dragonbox`、`v8_fp16`：复制相应的 DEPS 提交。对于 Highway，在归档 URL 中使用该提交并去除前缀。
- `v8_fast_float`：使用 DEPS 提交。如果选择 release-tag 归档，请验证该 tag 解析到该提交，例如 `gh api repos/fastfloat/fast_float/git/ref/tags/v8.2.10 --jq '.object'`（解引用 annotated tag）。当前 v8.2.10 等于 DEPS 提交 `34164f5`。
- `v8_simdutf`：DEPS 指向 Chromium 的 vendoring 仓库，而不是 simdutf 源码仓库。读取该 DEPS 提交的元数据：

  ```bash
  simdutf_chromium=f7356eed293f8208c40b3c1b344a50bd70971983 # 来自新的 DEPS
  curl -fsSL "https://chromium.googlesource.com/chromium/src/third_party/simdutf/+/$simdutf_chromium/README.chromium?format=TEXT" |
    base64 -d
  ```

  将其 `Version:` 与上游 release tag 匹配，并在接受源码形式前检查 Chromium 的本地改动。Chromium vendor 的是合并后的文件；我们构建上游的 `src/simdutf.cpp`。当前固定版本报告为 7.7.0，但其 `Revision: da645ece` 早于 v7.7.0 tag。这只是版本号匹配，并不声明仓库提交或字节一致。
- `v8_abseil`：遵循 V8 未打补丁 MODULE 中的 `abseil-cpp`，而不是其 Chromium DEPS 的 vendor 修订版本。同时刷新 `abseil_repository.bzl` 的 release 归档及其受保护的内联命名空间；V8 命名空间必须保持私有。

对于每个 `http_archive`/`download_and_extract` 源码，请对确切的新 URL 做哈希，而不是对同一提交的其他归档做哈希：

```bash
source_url='https://github.com/google/highway/archive/2607d3b5b0113992fe84d3848859eae13b3b52c1.tar.gz'
curl -fsSL "$source_url" | shasum -a 256
# 对于 integrity= 字段（Abseil）则使用：
curl -fsSL "$source_url" | openssl dgst -sha256 -binary | openssl base64 -A
```

在 `sha256` 中记录十六进制摘要，或在 `integrity` 中使用带 `sha256-` 前缀的 base64 摘要。对照其声明的源码审查每个匹配的 BUILD overlay，然后在受支持平台上构建 V8 生成器以及源码/归档目标。常规 V8 canary/release 检查验证生成后的引擎；它们并不证明替换源码与上游版本等价。
