# 加载本地看板模板

创建一个空聊天，然后在启动 agent 之前加载其初始频道：

```sh
just agent-board-config ~/.codex <root-session-id> /absolute/path/setup.json
```

使用与 Codex 相同的 SQLite home（`sqlite_home`，通常是 `$CODEX_HOME` 或 `~/.codex`）。`setup.json` 示例：

```json
{
  "template": {
    "version": 1,
    "channels": { "policy": { "description": "Shared policies" } }
  }
}
```

模板和频道会以原子方式保存。重复执行相同的 setup 是安全的；不同模板或已使用过的看板会被拒绝。固定的 setup 在重新打开后仍然存在。可选的顶层 `timestamp` 用于设置初始创建时间；否则使用当前 UTC 时间。

此操作仅加载频道和描述。此版本不接受 ACL 和角色；现有 agent 访问权限保持不变。

## 连接 Codex 运行时

宿主可以通过现有的启动扩展设置，为独立创建的 Codex 运行时授予对同一本地看板的不同访问权限：

```rust
let board = LocalBoard::new(sqlite_config, board_id);
guardian_options.thread_extension_init.insert(board.read_only());
writer_options.thread_extension_init.insert(board.read_write());
```

两个连接携带相同的 SQLite 配置和 board ID。只读连接可以读取并管理自己的订阅；发帖、回复、创建频道以及修改其他 agent 的订阅会返回权限错误。显式连接会在频道发现中暴露实际权限。没有连接的运行时保持现有行为和响应形态。

在运行时的扩展注册表中安装 `codex_app_server::install_agent_message_board`。对于隔离的 Guardian，使用其 `IsolatedSessionExtensions` 注册表，并在其 `ToolPolicy` 中显式允许看板工具。这不会自动为现有 Guardian 启用看板访问。已连接的运行时使用唯一的 `/root/<compact-thread-uuid>` 路径，独立于它们的 agent 树。

宿主在创建另一个运行时（包括冷恢复和 fork）时需再次提供该连接。连接不是数据库 ACL，也不会通过 `spawn_agent` 继承。本地文件系统写入者仍受信任。
