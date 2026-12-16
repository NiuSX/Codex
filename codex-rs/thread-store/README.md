# Thread Store

`codex-thread-store` 是 Codex 线程的存储边界。它定义了 `ThreadStore` trait 以及本地实现和内存实现。其他存储实现可以位于本仓库之外。

## 职责

- `ThreadStore::append_items` 是原始规范历史追加 API。它不会从条目内容中推断元数据。
- `ThreadStore::update_thread_metadata` 是唯一的线程元数据写入 API。它接受单一的字面量元数据补丁形态，无论调用方是在应用用户/API 变更，还是在应用存储层之上根据追加历史推导出的事实。
- `LiveThread` 是活跃会话持久化的首选 API。它拥有每线程元数据同步辅助逻辑，应用 rollout 持久化策略，追加规范历史，然后通过 `ThreadStore::update_thread_metadata` 发送元数据补丁。
- `ThreadManager` 将已加载线程和冷线程的元数据变更统一路由到一个入口。已加载线程使用其 `LiveThread`；冷线程直接访问存储。
- `LocalThreadStore` 通过 `codex-rollout` JSONL 文件持久化历史，并在可用时通过 SQLite 状态数据库持久化可查询的元数据。本地显式元数据变更还维护 JSONL/name-index 兼容性，使读取旧的或不含 SQLite 的本地存储仍然可用。
- `RolloutRecorder` 是本地 JSONL 写入器。它为 `ThreadStore::append_items` 写入已经是规范形式的条目；它不再为活跃 thread-store 追加决定元数据更新。
- `core/session` 创建或恢复 `LiveThread` 句柄，不需要知道持久化是由本地文件还是其他存储支持。

## 方向

新的元数据观察语义应位于 `ThreadStore` 之上。存储层持久化显式元数据字段，但原始历史追加仍然只涉及历史本身。
