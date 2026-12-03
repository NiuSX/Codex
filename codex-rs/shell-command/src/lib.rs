//! Command parsing and safety utilities shared across Codex crates.

/// shell 类型探测。
pub mod shell_detect;
/// shell 快照的捕获与恢复。
pub mod shell_snapshot;
mod startup;

pub use startup::shell_startup_script;

/// bash 命令解析。
pub mod bash;
pub(crate) mod command_safety;
/// 命令字符串的切分与提取。
pub mod parse_command;
/// PowerShell 命令处理。
pub mod powershell;

pub use command_safety::is_dangerous_command;
