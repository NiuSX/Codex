# codex-tools

`codex-tools` 是共享支持 crate，用于在 `codex-core` 之外构建、适配和执行模型可见工具。

目前本 crate 拥有面向宿主的工具模型和辅助代码，它们不再需要放在 `core/src/tools/spec.rs` 或 `core/src/client_common.rs` 中：

- 聚合宿主模型，例如 `ToolSpec`、`ConfiguredToolSpec`、`LoadableToolSpec`、`ResponsesApiNamespace` 和 `ResponsesApiNamespaceTool`
- 组装工具集时使用的宿主发现模型，包括可发现工具模型和请求插件安装辅助代码
- 宿主适配器，例如 schema 净化、MCP/动态转换、代码模式增强和图片细节归一化
- 共享的可执行工具契约，例如 `ToolExecutor`、`ToolCall` 和 `ToolOutput`

这次抽取是更长迁移过程的第一步。目标不是一次性把 `core/src/tools` 全部搬进本 crate，而是以可评审的增量剥离可复用部分，同时在周边边界就绪前将兼容性敏感编排留在 `codex-core`。

## 愿景

随着时间推移，本 crate 应承载被多个消费方共享的宿主侧工具机制，例如：

- 宿主可见的聚合工具模型
- 工具集规划和发现辅助代码
- 将 MCP 和动态工具适配为 Responses API 形态
- 不依赖 `codex-core` 的代码模式兼容 shim
- 多个 crate 需要的其他范围窄小的宿主工具

对应的非目标同样重要：

- 不要过早把 `codex-core` 的编排搬到这里
- 不要把 `Session` / `TurnContext` / 审批流 / 运行时执行逻辑拉进本 crate，除非这些依赖已先拆分为稳定的共享接口
- 不要把本 crate 变成不相关辅助代码的杂物堆

## 迁移方式

预期的迁移形态：

1. 将扩展自有的可执行工具编写保留在 `codex-extension-api`。
2. 当宿主侧规划/适配辅助代码不再需要与 `codex-core` 耦合时，再迁移到这里。
3. 在下游调用点更新期间，将兼容性敏感的适配器留在 `codex-core`。
4. 只有在 crate 边界清晰且可独立测试后，才抽取更高层的宿主基础设施。

## Crate 约定

本 crate 应比 `core/src/tools` 具有更严格的结构，以便后续易于扩展：

- `src/lib.rs` 应只保留导出语句。
- 业务逻辑应放在具名模块文件（例如 `foo.rs`）中。
- `foo.rs` 的单元测试应放在同级的 `foo_tests.rs` 中。
- 实现文件应通过以下方式接入测试：

```rust
#[cfg(test)]
#[path = "foo_tests.rs"]
mod tests;
```

如果本 crate 开始累积需要 `codex-core` 运行时状态的代码，这就是在继续添加之前重新审视抽取边界的信号。
