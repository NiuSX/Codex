# Codex MCP 运行时

本 crate 管理 Codex 的 MCP 连接、工具调用及其捕获的授权信息。

## 沙箱请求元数据

MCP 服务器可以声明实验性能力 `codex/sandbox-state`，以便在工具调用时接收沙箱元数据。已弃用的能力名称 `codex/sandbox-state-meta` 在迁移期间可选择加入同一契约。

Codex 会在请求的 `_meta` 对象中提供以下条目：

| 键                         | 值                                                                                                                       |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| `codex/sandbox-state`      | 不透明的策略，传给 `codex sandbox --sandbox-state-json`。                                                                |
| `codex/sandbox-state-meta` | 该策略在已弃用名称下的完全相同的副本。                                                                                   |
| `codex/sandbox-launcher`   | 在可用时，一个对象，包含指向 MCP 服务器主机上经过验证的完整 Codex CLI 的绝对路径 `codexExecutable`。                    |

使用启动器路径调用 `sandbox --sandbox-state-json`，将整个 state 值序列化为单个参数，随后跟上 `--` 和要运行的命令。state 中不包含启动器发现数据，也不包含弃用消息。请通过转发原始值来保留未知策略字段，而不是反序列化后再重建。这两个 state 名称是别名，不是独立策略；新消费方应优先使用 `codex/sandbox-state`。

启动器元数据目前仅对本地 stdio 服务器可用。HTTP 端点（包括回环地址）或远程执行器与 harness 之间不具备共享文件系统。当启动器路径未知、无法表示为 UTF-8 或未通过缓存的能探测时，Codex 会省略启动器。省略并不授权进行 PATH 搜索或未沙箱化的回退。需要启动器的服务器必须失败关闭，或要求操作者显式选择退出。

state 和启动器描述的是发起调用的上下文。在启动长期运行的子进程或缓存绑定策略的结果时，应同时保留两者；在复用前若授权已变化则拒绝。模型提供的工具参数不构成授权。线协议类型见 [`sandbox_metadata.rs`](src/sandbox_metadata.rs)，执行环境选择见 [`binding.rs`](src/binding.rs)。
