# codex-protocol

本 crate 定义 Codex CLI 所用协议的“类型”，既包括 `codex-core` 与 `codex-tui` 之间通信使用的“内部类型”，也包括与 `codex app-server` 一起使用的“外部类型”。

本 crate 应保持最少的依赖。

理想情况下，本 crate 中应避免“实质性的业务逻辑”，因为我们随时可以引入 `Ext` 风格 trait，在其他 crate 中为这些类型添加功能。
