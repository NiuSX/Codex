//! Allocates Desktop-compatible worktree buckets and removes empty buckets.
//! 分配兼容 Desktop 的工作树分桶，并移除空分桶。

use anyhow::Context; // 引入为错误添加上下文的扩展 trait。
use anyhow::Result; // 引入通用结果类型。
use anyhow::bail; // 引入提前返回错误的宏。
use std::ffi::OsStr; // 引入平台原生字符串切片类型。
use std::fs; // 引入文件系统操作模块。
use std::io; // 引入 I/O 错误类型模块。
use std::path::Path; // 引入路径类型。
use std::path::PathBuf; // 引入拥有所有权的路径类型。
use uuid::Uuid; // 引入 UUID 生成类型。

pub(crate) fn allocate_worktree_root(root: &Path, repository_name: &OsStr) -> Result<PathBuf> { // 定义分配工作树根目录的函数。
    fs::create_dir_all(root) // 递归创建根目录。
        .with_context(|| format!("cannot create worktree root {}", root.display()))?; // 添加上下文错误信息。

    #[cfg(target_os = "macos")] // 仅在 macOS 平台编译。
    {
        let marker = root.join(".metadata_never_index"); // 计算禁用 Spotlight 索引的标记文件路径。
        fs::write(&marker, b"").with_context(|| { // 写入空的标记文件。
            format!("cannot disable Spotlight indexing at {}", marker.display()) // 添加上下文错误信息。
        })?;
    }

    for _ in 0..=u16::MAX { // 最多尝试 65536 次分配分桶。
        let identifier = Uuid::new_v4().simple().to_string(); // 生成无连字符的随机 UUID。
        let bucket = root.join(&identifier[..4]); // 取前四个字符作为分桶目录名。
        match fs::create_dir(&bucket) { // 尝试创建分桶目录。
            Ok(()) => return Ok(bucket.join(repository_name)), // 创建成功则返回仓库在工作树中的路径。
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {} // 目录已存在则重试。
            Err(error) => { // 其他创建错误。
                return Err(error).with_context(|| { // 返回带上下文的错误。
                    format!("cannot create worktree bucket {}", bucket.display()) // 错误信息。
                });
            }
        }
    }

    bail!("all managed worktree identifiers are in use") // 所有标识符都用尽时返回错误。
}

pub(crate) fn remove_empty_bucket(checkout: &Path) { // 定义移除空分桶目录的函数。
    if let Some(bucket) = checkout.parent() { // 获取检出目录的父目录（即分桶目录）。
        let _ = fs::remove_dir(bucket); // 尝试删除空的分桶目录，忽略失败。
    }
}