//! Resolves managed-worktree settings shared with Desktop.
//! 解析与 Desktop 共享的受管理工作树设置。
//! CLI allocation uses the same root without enabling automatic cleanup.
//! CLI 分配使用相同根目录，但不启用自动清理。

use anyhow::Context; // 引入为错误添加上下文的扩展 trait。
use anyhow::Result; // 引入通用结果类型。
use anyhow::bail; // 引入提前返回错误的宏。
use serde_json::Value; // 引入 JSON 值类型。
use std::collections::HashMap; // 引入哈希映射类型。
use std::path::Path; // 引入路径类型。
use std::path::PathBuf; // 引入拥有所有权的路径类型。

const WORKTREE_ROOT: &str = "git-worktree-root"; // 定义工作树根目录配置键。
const AUTO_CLEANUP: &str = "worktree-auto-cleanup-enabled"; // 定义自动清理开关配置键。
const KEEP_COUNT: &str = "worktree-keep-count"; // 定义保留数量配置键。

pub const DEFAULT_WORKTREE_KEEP_COUNT: usize = 15; // 定义默认保留工作树数量。

/// Effective host-local settings for managed worktrees.
/// 受管理工作树在本机的有效设置。
#[derive(Clone, Debug, PartialEq, Eq)] // 派生克隆、调试和相等比较能力。
pub struct WorktreeSettings { // 定义工作树设置结构体。
    pub root: PathBuf, // 工作树根目录。
    pub auto_cleanup_enabled: bool, // 是否启用自动清理。
    pub keep_count: usize, // 保留工作树数量。
}

impl WorktreeSettings { // 为工作树设置实现方法。
    /// Shares Desktop's allocation root while leaving CLI cleanup disabled.
    /// 共享 Desktop 的分配根目录，同时保持 CLI 清理禁用。
    pub fn for_cli(codex_home: &Path, desktop: Option<&HashMap<String, Value>>) -> Result<Self> { // 定义构造 CLI 用设置的函数。
        let desktop = desktop // 获取 Desktop 设置。
            .and_then(|settings| settings.get(WORKTREE_ROOT)) // 取出工作树根目录配置。
            .map(|root| HashMap::from([(WORKTREE_ROOT.to_owned(), root.clone())])); // 只保留根目录配置。
        Ok(Self { // 返回设置。
            auto_cleanup_enabled: false, // CLI 禁用自动清理。
            ..Self::from_desktop_config(codex_home, desktop.as_ref())? // 其余字段从 Desktop 配置解析。
        })
    }

    /// Resolves existing `[desktop]` values without introducing another config format.
    /// 解析已有的 `[desktop]` 配置值，而不引入另一种配置格式。
    pub fn from_desktop_config( // 定义从 Desktop 配置解析设置的函数。
        codex_home: &Path, // Codex 主目录。
        desktop: Option<&HashMap<String, Value>>, // 可选的 Desktop 设置。
    ) -> Result<Self> { // 返回设置结果。
        let root = match desktop.and_then(|settings| settings.get(WORKTREE_ROOT)) { // 读取工作树根目录配置。
            None | Some(Value::Null) => codex_home.join("worktrees"), // 未配置时使用默认目录。
            Some(value) => { // 已配置时解析值。
                let configured = value // 获取配置值。
                    .as_str() // 转为字符串。
                    .context("desktop.git-worktree-root must be a string")? // 添加上下文错误信息。
                    .trim(); // 去除首尾空白。
                if configured.is_empty() { // 如果为空字符串。
                    codex_home.join("worktrees") // 使用默认目录。
                } else { // 否则使用配置路径。
                    let path = PathBuf::from(configured); // 构造路径。
                    if !path.is_absolute() { // 如果路径不是绝对路径。
                        bail!("desktop.git-worktree-root must be an absolute path"); // 返回错误。
                    }
                    path // 返回配置路径。
                }
            }
        };

        let auto_cleanup_enabled = desktop // 读取自动清理开关。
            .and_then(|settings| settings.get(AUTO_CLEANUP)) // 取出配置值。
            .map(|value| { // 解析为布尔值。
                value
                    .as_bool() // 转为布尔值。
                    .context("desktop.worktree-auto-cleanup-enabled must be a boolean") // 添加上下文错误信息。
            })
            .transpose()? // 转换结果类型。
            .unwrap_or(true); // 未配置时默认为启用。

        let keep_count = desktop // 读取保留数量。
            .and_then(|settings| settings.get(KEEP_COUNT)) // 取出配置值。
            .map(|value| { // 解析为正整数。
                let count = value // 获取配置值。
                    .as_u64() // 转为无符号整数。
                    .context("desktop.worktree-keep-count must be a positive integer")?; // 添加上下文错误信息。
                if count == 0 { // 如果为零。
                    bail!("desktop.worktree-keep-count must be a positive integer"); // 返回错误。
                }
                usize::try_from(count).context("desktop.worktree-keep-count is too large") // 转为 usize 并检查溢出。
            })
            .transpose()? // 转换结果类型。
            .unwrap_or(DEFAULT_WORKTREE_KEEP_COUNT); // 未配置时使用默认值。

        Ok(Self { // 返回设置。
            root: dunce::simplified(&root).to_path_buf(), // 简化根路径以去除 Windows 扩展前缀。
            auto_cleanup_enabled, // 自动清理开关。
            keep_count, // 保留数量。
        })
    }
}