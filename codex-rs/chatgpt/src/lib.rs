#![recursion_limit = "256"]

/// 应用命令的请求与执行封装。
pub mod apply_command;
mod chatgpt_client;
/// 从 MCP 工具中汇总可用的连接器。
pub mod connectors;
/// 查询 ChatGPT 任务结果的接口类型。
pub mod get_task;
