# argument-comment-lint

独立的 [Dylint](https://github.com/trailofbits/dylint) 库，用于强制 Rust 参数注释采用精确的 `/*param*/` 形式。

尽可能优先使用自解释的 API，而不是注释繁重的调用点。如果某个调用点否则读起来像 `foo(false)` 或 `bar(None)`，请优先考虑枚举、具名辅助函数、newtype 或其他惯用 Rust API 形式，只有在更小的、保持兼容性的改动更合适时才使用参数注释。

它提供两个 lint：

- `argument_comment_mismatch`（默认 `warn`）：校验存在的 `/*param*/` 注释是否与解析出的被调函数参数名匹配。
- `uncommented_anonymous_literal_argument`（默认 `allow`）：标记没有前置 `/*param*/` 注释的匿名类字面量参数，例如 `None`、`true`、`false` 和数字字面量。

字符串和字符字面量被豁免，因为它们在调用点通常已经自解释。

当方法名与解析出的参数名匹配时，唯一的非 self 方法参数也被豁免。例如，`.enabled(false)` 在解析为 `fn enabled(self, enabled: bool)` 时已经自解释。显式参数注释仍会检查是否不匹配。

## 行为

给定：

```rust
fn create_openai_url(base_url: Option<String>, retry_count: usize) -> String {
    let _ = (base_url, retry_count);
    String::new()
}
```

以下写法被接受：

```rust
create_openai_url(/*base_url*/ None, /*retry_count*/ 3);
```

以下写法会被 `argument_comment_mismatch` 警告：

```rust
create_openai_url(/*api_base*/ None, 3);
```

以下写法仅在启用 `uncommented_anonymous_literal_argument` 时才会警告：

```rust
create_openai_url(None, 3);
```

## 开发

一次性安装所需工具：

```bash
rustup toolchain install nightly-2026-08-20 \
  --component llvm-tools-preview \
  --component rustc-dev \
  --component rust-src
rustup run nightly-2026-08-20 cargo install --locked \
  cargo-dylint@6.3.0 dylint-link@6.3.0
```

运行 lint crate 测试：

```bash
cd tools/argument-comment-lint
cargo test
```

GitHub releases 还会为 macOS arm64、Linux arm64、Linux x64 和 Windows x64 发布名为 `argument-comment-lint` 的 DotSlash 文件。发布的包包含一个小型 runner 可执行文件、随附的 `cargo-dylint` 以及预编译的 lint 库。

该包不是完整的 Rust 工具链。运行预编译路径仍需通过 `rustup` 安装固定的 nightly 工具链：

```bash
rustup toolchain install nightly-2026-08-20 \
  --component llvm-tools-preview \
  --component rustc-dev \
  --component rust-src
```

已提交的 DotSlash 文件位于 `tools/argument-comment-lint/argument-comment-lint`。`run-prebuilt-linter.py` 通过 `dotslash` 解析该文件，这也是 `just argument-comment-lint -p codex-core` 等定目标包运行所使用的路径。全仓库运行现在通过原生 Bazel aspect 进行，它调用自定义 `rustc_driver` 并复用 Bazel 管理的 Rust 依赖元数据，而不是为每个 crate 启动一次 `cargo dylint`。对于迭代 lint crate 本身的人，源码构建路径仍保留在 `run.py` 中。

Unix 归档布局为：

```text
argument-comment-lint/
  bin/
    argument-comment-lint
    cargo-dylint
  lib/
    libargument_comment_lint@<nightly>-<target>.dylib|so
```

在 Windows 上，相同布局会以 `.zip` 发布，文件名后缀改为 `.exe` 和 `.dll`。

DotSlash 将包入口解析为 `argument-comment-lint/bin/argument-comment-lint`（Windows 上为 `.exe`）。该 runner 会找到同级的随附 `cargo-dylint` 二进制和 `lib/` 下唯一的打包 Dylint 库，必要时将库文件名规范化为不含宿主三元组的 nightly 通道名，然后使用仓库默认的 `DYLINT_RUSTFLAGS` 和 `CARGO_INCREMENTAL=0` 设置调用 `cargo-dylint dylint --lib-path <that-library>`。

仓库的 `run-prebuilt-linter.py` wrapper 会调用随附的 `cargo-dylint` 并自行规范化库文件名。它确保 `rustup` shim 保持在 PATH 上任何直接工具链 `cargo` 二进制之前，并在环境尚未提供时从 `rustup show home` 设置 `RUSTUP_HOME`。额外的 `RUSTUP_HOME` 导出对于当前 Windows Dylint driver 路径是必需的。

如果你正在修改 lint crate 本身，请使用源码构建 wrapper：

```bash
./tools/argument-comment-lint/run.py -p codex-core
```

从仓库根目录对 `codex-rs` 运行 lint：

```bash
just argument-comment-lint
bazel build --config=argument-comment-lint -- \
  $(./tools/argument-comment-lint/list-bazel-targets.sh)
./tools/argument-comment-lint/run-prebuilt-linter.py -p codex-core
just argument-comment-lint -p codex-core
```

如果未提供包选择，`just argument-comment-lint` 现在默认对 `//codex-rs/...` 使用 Bazel aspect 路径。Python wrapper 仍是包范围的应急出口，并且除非你显式收窄目标集，否则默认底层 Cargo 调用为 `--all-targets`，因此定向 wrapper 运行默认覆盖仅测试的调用点。Bazel 入口点使用 `tools/argument-comment-lint/list-bazel-targets.sh` 显式添加内部 manual 的 `*-unit-tests-bin` Rust 目标，从而覆盖行内 `#[cfg(test)]` 调用点，而不会拉入无关的 manual release 目标。

仓库运行默认还会将 `argument_comment_mismatch` 和 `uncommented_anonymous_literal_argument` 提升为错误：

```bash
./tools/argument-comment-lint/run-prebuilt-linter.py -p codex-core
```

wrapper 通过设置 `DYLINT_RUSTFLAGS` 实现这一点，并保留已存在的显式设置。除非你已设置，否则它还会默认 `CARGO_INCREMENTAL=0`，因为当前 nightly Dylint 流程在本地可能触发 rustc 增量编译 ICE。若要在临时运行中覆盖该行为：

```bash
DYLINT_RUSTFLAGS="-A argument-comment-mismatch -A uncommented-anonymous-literal-argument" \
CARGO_INCREMENTAL=1 \
  ./tools/argument-comment-lint/run.py -p codex-core
```

若要覆盖显式收窄的目标选择，或在脚本中明确指定：

```bash
./tools/argument-comment-lint/run-prebuilt-linter.py -p codex-core -- --all-targets
```
