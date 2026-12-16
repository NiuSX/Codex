# 工作流策略

本目录中的工作流经过拆分，使 pull request 能获得快速、便于评审的信号，而 `main` 仍会执行完整的跨平台验证。

## Pull Request

- 必需检查运行在 GitHub 合成的 merge commit 上，而不仅仅是 pull request head。这包括已经在 `main` 上的改动，并在冲突到达分支之前将其捕获。
- `bazel.yml` 是 Rust 代码的主要合并前验证路径。它在受支持的 Bazel 目标上运行 Bazel `test` 和 Bazel `clippy`，包括对行内 `#[cfg(test)]` 代码做 lint 所需的生成式 Rust 测试二进制。
- `rust-ci.yml` 有意保持 Cargo 原生的 PR 检查精简：
  - `cargo fmt --check`
  - `cargo shear`
  - 在 Linux、macOS 和 Windows 上运行 `argument-comment-lint`
  - 当 lint 或其工作流接线变化时，运行 `tools/argument-comment-lint` 包测试

## 合并后的 `main`

- `bazel.yml` 也会在推送到 `main` 时运行。这会重新验证合并后的 Bazel 路径，并填充公共 GCS 缓存。
- `rust-ci-full.yml` 是完整的 Cargo 原生验证工作流。它将较重的检查从 PR 路径移开，同时在合并后仍对其进行验证：
  - 完整的 Cargo `clippy` 矩阵
  - 完整 Cargo `nextest` 矩阵，通过按平台的归档分片运行
  - 在 Windows x64 上交叉编译、然后在原生 Windows ARM64 分片上回放的 Windows ARM64 nextest 归档
  - release profile 的 Cargo 构建
  - 跨平台 `argument-comment-lint`
  - Linux 远程环境测试

## 经验法则

- 如果某项构建/测试/clippy 检查可以用 Bazel 表达，优先把 PR 阶段的版本放进 `bazel.yml`。
- 保持 `rust-ci.yml` 足够快，通常不会主导 PR 延迟。
- 将 `rust-ci-full.yml` 留给 Bazel 尚未替代的重型 Cargo 原生覆盖。

### 公共 Bazel action 缓存

在 `openai/codex` 中把 `CODEX_BAZEL_GCS_BUCKET` 和 `CODEX_BAZEL_GCS_WORKLOAD_IDENTITY_PROVIDER` 设置为 GitHub Actions secrets。它们标识 bucket 及其 GitHub OIDC provider。该 job 会用自身身份换取临时 Google 凭据。受保护的 main 推送会填充缓存。受保护的 main dispatch 和 Rust 发布 tag 可以读取缓存。Pull request 构建时不使用 GCS 凭据。

在一次 main 推送填充缓存并且另一台 runner 报告远程缓存命中后，将仓库变量 `CODEX_BAZEL_RELEASES` 设为 `true`，以便在 Rust 发布 tag 上构建额外的 Bazel 产物。发布工作流会为构建、签名和打包 job 选择一个构建系统矩阵。Cargo 产物仍是默认选择。

公共 Bazel CI 通过后，在 main 分支 ruleset 中要求 `Bazel result` 检查。它报告完整 Bazel 工作流的结果。
