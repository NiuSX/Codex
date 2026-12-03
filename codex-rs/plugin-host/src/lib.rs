//! Bounded IPC and lifetime management for the dedicated V8 plugin process.

/// 插件管道的共用工装（帧格式）。
pub mod framing;
mod process;
/// 宿主与插件进程之间的实验性 ABI。
pub mod protocol;

pub use process::PluginExit;
pub use process::PluginProcess;
pub use process::PluginProcessError;

pub const HELPER_ARGUMENT: &str = "--codex-ui-plugin-process";
pub const READY: &[u8] = b"codex-ui-plugin-process/3";

pub const MAX_INSTANCES: usize = 32;
