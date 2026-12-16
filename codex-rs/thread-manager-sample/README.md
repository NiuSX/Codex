# ThreadManager 示例

一个小型一次性二进制程序：使用 `codex-core-api` 中的 `ThreadManager` 启动一个 Codex 线程，提交单轮用户输入，并打印最终助手消息。

认证使用 `CODEX_HOME` 下配置的凭据存储，包括 `cli_auth_credentials_store`、`mcp_oauth_credentials_store` 和 `features.secret_auth_storage`。本地的托管认证要求和认证路由设置同样生效。这同样适用于 `cargo run` 构建。其他执行设置保持为该示例的内置配置。

```sh
cargo run -p codex-thread-manager-sample -- "Say hello"
```

使用 `--model` 覆盖配置的默认模型：

```sh
cargo run -p codex-thread-manager-sample -- --model gpt-5.2 "Say hello"
```

提示词也可以通过 stdin 管道传入：

```sh
printf 'Say hello\n' | cargo run -p codex-thread-manager-sample
```
