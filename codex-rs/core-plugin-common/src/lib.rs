//! Shared plugin identities and read-only installed-package rules.

mod identity;
/// 已安装插件的版本选择与持久化身份。
pub mod installed;
/// 插件 ID 的解析与校验。
pub mod plugin_id;

pub use identity::PluginIdentity;
