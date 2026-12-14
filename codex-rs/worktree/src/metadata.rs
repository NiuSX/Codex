//! Reads and binds Desktop-compatible thread ownership for managed worktrees.
//! 读取并绑定受管理工作树的 Desktop 兼容线程归属。
//!
//! Stores a versioned `codex-thread.json` record in each worktree's Git metadata.
//! 在每个工作树的 Git 元数据中存储带版本的 `codex-thread.json` 记录。
//! Binding publishes the record atomically without replacing another owner;
//! 绑定会原子地发布记录，且不会替换其他所有者；
//! binding the same thread again leaves the existing record unchanged.
//! 再次绑定同一线程会保持现有记录不变。

use crate::git::git_path; // 引入执行 Git 命令并返回路径的函数。
use anyhow::Context; // 引入为错误添加上下文的扩展 trait。
use anyhow::Result; // 引入通用结果类型。
use anyhow::bail; // 引入提前返回错误的宏。
use serde::Deserialize; // 引入反序列化 trait。
use serde::Serialize; // 引入序列化 trait。
use std::fs; // 引入文件系统操作模块。
use std::io::Write; // 引入写入 trait。
use std::path::Path; // 引入路径类型。
use std::path::PathBuf; // 引入拥有所有权的路径类型。
use tempfile::NamedTempFile; // 引入具名临时文件类型。

const OWNER_FILENAME: &str = "codex-thread.json"; // 定义所有者记录文件名。
const OWNER_VERSION: u8 = 1; // 定义所有者记录版本号。

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)] // 派生调试、反序列化、相等比较和序列化能力。
#[serde(rename_all = "camelCase", deny_unknown_fields)] // 序列化时转为驼峰命名并拒绝未知字段。
struct OwnerRecord { // 定义所有者记录结构体。
    version: u8, // 记录版本号。
    owner_thread_id: String, // 所有者线程 ID。
}

pub(crate) fn owner(checkout: &Path) -> Result<Option<String>> { // 定义读取工作树所有者线程的方法。
    let path = metadata_path(checkout)?; // 获取元数据文件路径。
    let contents = match fs::read(&path) { // 读取元数据文件内容。
        Ok(contents) => contents, // 读取成功则返回内容。
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None), // 文件不存在则返回 None。
        Err(error) => { // 其他读取错误。
            return Err(error) // 返回错误。
                .with_context(|| format!("cannot read worktree owner at {}", path.display())); // 添加上下文错误信息。
        }
    };

    let record: OwnerRecord = serde_json::from_slice(&contents) // 解析 JSON 记录。
        .with_context(|| format!("invalid worktree owner at {}", path.display()))?; // 添加上下文错误信息。
    if record.version != OWNER_VERSION || record.owner_thread_id.is_empty() { // 如果版本不匹配或线程 ID 为空。
        bail!("invalid worktree owner at {}", path.display()); // 返回错误。
    }

    Ok(Some(record.owner_thread_id)) // 返回所有者线程 ID。
}

pub(crate) fn bind_thread(checkout: &Path, thread_id: &str) -> Result<()> { // 定义将线程绑定到工作树的方法。
    if thread_id.is_empty() { // 如果线程 ID 为空。
        bail!("worktree owner thread ID cannot be empty"); // 返回错误。
    }

    if let Some(existing) = owner(checkout)? { // 如果已存在所有者。
        if existing == thread_id { // 如果所有者就是当前线程。
            return Ok(()); // 直接返回成功。
        }
        bail!("worktree already belongs to thread {existing}"); // 否则返回错误。
    }

    let path = metadata_path(checkout)?; // 获取元数据文件路径。
    let directory = path.parent().context("worktree metadata has no parent")?; // 获取元数据目录。
    let mut temporary = NamedTempFile::new_in(directory) // 在元数据目录创建临时文件。
        .with_context(|| format!("cannot create worktree metadata in {}", directory.display()))?; // 添加上下文错误信息。
    serde_json::to_writer( // 将所有者记录序列化写入临时文件。
        &mut temporary, // 临时文件。
        &OwnerRecord { // 所有者记录。
            version: OWNER_VERSION, // 版本号。
            owner_thread_id: thread_id.to_owned(), // 线程 ID。
        },
    )?;
    temporary.flush()?; // 刷新临时文件缓冲。

    match temporary.persist_noclobber(&path) { // 原子地持久化且不覆盖已存在文件。
        Ok(_) => Ok(()), // 写入成功则返回成功。
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => { // 如果文件已存在。
            if owner(checkout)?.as_deref() == Some(thread_id) { // 如果已存在所有者就是当前线程。
                Ok(()) // 返回成功。
            } else {
                bail!("worktree was concurrently assigned to another thread") // 否则返回并发冲突错误。
            }
        }
        Err(error) => Err(error.error) // 其他写入错误。
            .with_context(|| format!("cannot write worktree owner at {}", path.display())), // 添加上下文错误信息。
    }
}

fn metadata_path(checkout: &Path) -> Result<PathBuf> { // 定义获取元数据文件路径的函数。
    let path = git_path(checkout, ["rev-parse", "--git-path", OWNER_FILENAME])?; // 解析 Git 元数据路径。
    Ok(checkout.join(path)) // 拼接为完整路径并返回。
}