mod git; // 声明 git 子模块。
mod metadata; // 声明 metadata 子模块。
mod paths; // 声明 paths 子模块。
mod settings; // 声明 settings 子模块。

use crate::git::GitOperation; // 引入 Git 操作枚举。
use crate::git::git_output; // 引入执行 Git 命令并返回输出的函数。
use crate::git::git_path; // 引入执行 Git 命令并返回路径的函数。
use crate::git::git_path_from_bytes; // 引入将字节解码为路径的函数。
use crate::git::git_stdout; // 引入执行 Git 命令并返回标准输出的函数。
use crate::paths::allocate_worktree_root; // 引入分配工作树根目录的函数。
use crate::paths::remove_empty_bucket; // 引入移除空分桶目录的函数。
use anyhow::Context; // 引入为错误添加上下文的扩展 trait。
use anyhow::Result; // 引入通用结果类型。
use anyhow::bail; // 引入提前返回错误的宏。
use serde::Serialize; // 引入序列化 trait。
use std::ffi::OsStr; // 引入平台原生字符串切片类型。
use std::fs; // 引入文件系统操作模块。
use std::path::Component; // 引入路径组件类型。
use std::path::Path; // 引入路径类型。
use std::path::PathBuf; // 引入拥有所有权的路径类型。

pub use git::default_worktree_base; // 公开导出默认工作树基分支解析函数。
pub use settings::DEFAULT_WORKTREE_KEEP_COUNT; // 公开导出默认保留工作树数量。
pub use settings::WorktreeSettings; // 公开导出工作树设置类型。

/// A Desktop-compatible checkout and the cwd that should be used to start its thread.
/// 一个兼容 Desktop 的检出目录，以及启动其线程时应使用的工作目录。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)] // 派生克隆、调试、相等比较和序列化能力。
#[serde(rename_all = "camelCase")] // 序列化时字段名转换为驼峰命名。
pub struct ManagedWorktree { // 定义受管理工作树结构体。
    pub root: PathBuf, // 工作树根目录。
    pub cwd: PathBuf, // 工作树内的工作目录。
    pub source_root: PathBuf, // 源仓库根目录。
    pub source_cwd: PathBuf, // 源仓库内的工作目录。
    pub head_sha: String, // 工作树 HEAD 提交哈希。
    /// A UTF-8 branch label, when available; absence does not imply detached HEAD.
    /// 可用的 UTF-8 分支名；缺失并不代表处于分离 HEAD 状态。
    pub branch: Option<String>, // 可选分支名。
}

/// 创建 git worktree 的参数。
/// 创建 git worktree 的参数。
#[derive(Clone, Debug, PartialEq, Eq)] // 派生克隆、调试和相等比较能力。
pub struct CreateWorktree { // 定义创建工作树请求结构体。
    pub source_cwd: PathBuf, // 源仓库工作目录。
    pub base: Option<String>, // 可选基分支或修订版本。
}

/// Creates and identifies worktrees using the existing Codex Desktop contract.
/// 使用现有 Codex Desktop 契约创建并识别工作树。
#[derive(Clone, Debug)] // 派生克隆和调试能力。
pub struct WorktreeManager { // 定义工作树管理器结构体。
    settings: WorktreeSettings, // 工作树设置。
}

impl WorktreeManager { // 为工作树管理器实现方法。
    pub fn new(mut settings: WorktreeSettings) -> Self { // 定义构造函数。
        settings.root = dunce::simplified(&settings.root).to_path_buf(); // 简化根路径以去除 Windows 扩展前缀。
        Self { settings } // 返回管理器实例。
    }

    pub fn settings(&self) -> &WorktreeSettings { // 定义获取设置的方法。
        &self.settings // 返回设置的引用。
    }

    pub fn create(&self, request: &CreateWorktree) -> Result<ManagedWorktree> { // 定义创建工作树的方法。
        if !self.settings.root.is_absolute() { // 如果根路径不是绝对路径。
            bail!("managed worktree root must be an absolute path"); // 返回错误。
        }

        let source_cwd = dunce::canonicalize(&request.source_cwd) // 规范化源工作目录路径。
            .with_context(|| format!("cannot resolve {}", request.source_cwd.display()))?; // 添加上下文错误信息。
        let source_root = repository_root(&source_cwd)?; // 获取源仓库根目录。
        let relative_cwd = source_cwd // 计算相对工作目录。
            .strip_prefix(&source_root) // 去掉仓库根前缀。
            .context("working directory is outside the repository root")?; // 添加上下文错误信息。
        let repository_name = source_root // 获取仓库目录名。
            .file_name() // 取最后一段路径。
            .context("repository root has no directory name")?; // 添加上下文错误信息。
        let revision = format!("{}^{{commit}}", request.base.as_deref().unwrap_or("HEAD")); // 构造解析为提交的修订字符串。
        let head_sha = git_stdout( // 解析目标提交哈希。
            &source_root, // 在仓库根执行。
            [ // 命令参数。
                "rev-parse", // 解析修订。
                "--verify", // 验证修订存在。
                "--end-of-options", // 结束选项解析以避免注入。
                revision.as_str(), // 修订字符串。
            ],
        )?;
        let root = allocate_worktree_root(&self.settings.root, repository_name)?; // 分配工作树根目录。

        let result = git_output( // 创建分离且不检出文件的工作树。
            &source_root, // 在源仓库根执行。
            GitOperation::WorkingTree, // 工作树操作。
            [ // 命令参数。
                OsStr::new("worktree"), // worktree 子命令。
                OsStr::new("add"), // 添加工作树。
                OsStr::new("--detach"), // 分离 HEAD。
                OsStr::new("--no-checkout"), // 不检出文件。
                root.as_os_str(), // 工作树根路径。
                OsStr::new(&head_sha), // 检出的提交哈希。
            ],
        );
        if let Err(error) = result { // 如果创建失败。
            remove_empty_bucket(&root); // 移除空分桶目录。
            return Err(error).context("cannot create managed worktree"); // 返回带上下文的错误。
        }

        // Write only the destination's config, without changing shared settings or
        // 只写目标仓库的配置，不改变共享设置。
        // enabling worktreeConfig for the source repository.
        // 也不为源仓库启用 worktreeConfig。
        let result = git_path( // 获取目标配置路径。
            &root, // 在工作树根执行。
            [ // 命令参数。
                "rev-parse", // 解析路径。
                "--path-format=absolute", // 输出绝对路径。
                "--git-path", // 解析 Git 内部路径。
                "config.worktree", // 工作树配置文件。
            ],
        )
        .and_then(|config| { // 成功后继续设置配置。
            git_output( // 写入工作树的 core.worktree 配置。
                &root, // 在工作树根执行。
                GitOperation::Metadata, // 元数据操作。
                [ // 命令参数。
                    OsStr::new("config"), // 配置子命令。
                    OsStr::new("--file"), // 指定配置文件。
                    config.as_os_str(), // 配置文件路径。
                    OsStr::new("core.worktree"), // 配置项。
                    root.as_os_str(), // 工作树路径。
                ],
            )?;
            // Discover destination-only filters before materializing files, and pin
            // 在生成文件前发现目标专属过滤器。
            // the working tree even when per-worktree configuration is disabled.
            // 即使逐工作树配置被禁用也固定工作树。
            git_output( // 执行硬重置以生成文件。
                &root, // 在工作树根执行。
                GitOperation::WorkingTree, // 工作树操作。
                [ // 命令参数。
                    "--work-tree=.", // 固定工作树为当前目录。
                    "reset", // reset 子命令。
                    "--hard", // 硬重置。
                    "--no-recurse-submodules", // 不递归子模块。
                    head_sha.as_str(), // 重置到目标提交。
                ],
            )
        });
        if let Err(error) = result { // 如果填充工作树失败。
            remove_worktree(&source_root, &root) // 回滚不完整的工作树。
                .context("cannot roll back an incomplete managed worktree")?; // 添加上下文错误信息。
            return Err(error).context("cannot populate managed worktree"); // 返回带上下文的错误。
        }

        let cwd = root.join(relative_cwd); // 计算工作树内的工作目录。
        if !is_safe_worktree_cwd(&root, &cwd) { // 如果工作目录不安全。
            remove_worktree(&source_root, &root) // 回滚缺少工作目录的工作树。
                .context("cannot roll back a worktree missing its working directory")?; // 添加上下文错误信息。
            bail!( // 返回错误。
                "requested base does not contain a safe working directory {}", // 错误信息。
                relative_cwd.display() // 相对工作目录。
            );
        }

        Ok(ManagedWorktree { // 返回受管理工作树。
            cwd, // 工作目录。
            root, // 工作树根目录。
            source_root, // 源仓库根目录。
            source_cwd, // 源工作目录。
            head_sha, // HEAD 提交哈希。
            branch: None, // 无分支名。
        })
    }

    pub fn list(&self, source_cwd: &Path) -> Result<Vec<ManagedWorktree>> { // 定义列出受管理工作树的方法。
        let source_cwd = dunce::canonicalize(source_cwd) // 规范化源工作目录路径。
            .with_context(|| format!("cannot resolve {}", source_cwd.display()))?; // 添加上下文错误信息。
        let source_root = repository_root(&source_cwd)?; // 获取源仓库根目录。
        let relative_cwd = source_cwd // 计算相对工作目录。
            .strip_prefix(&source_root) // 去掉仓库根前缀。
            .context("working directory is outside the repository root")?; // 添加上下文错误信息。
        let managed_root = // 计算受管理根目录。
            dunce::canonicalize(&self.settings.root).unwrap_or_else(|_| self.settings.root.clone()); // 规范化失败时回退到原路径。
        let source_common_dir = resolve_git_path(&source_root, "--git-common-dir")?; // 获取源仓库公共目录。
        let output = git_output( // 以机器可读格式列出所有工作树。
            &source_cwd, // 在源工作目录执行。
            GitOperation::Metadata, // 元数据操作。
            ["worktree", "list", "--porcelain", "-z"], // 命令参数。
        )?;
        let fields = output // 获取输出字段。
            .stdout // 标准输出字节。
            .split(|byte| *byte == b'\0') // 按空字符分割。
            .collect::<Vec<_>>(); // 收集为向量。
        let mut worktrees = Vec::new(); // 创建结果向量。

        for entry in fields.split(|field| field.is_empty()) { // 按空字段分割每个工作树条目。
            let mut root = None; // 初始化根目录。
            let mut head_sha = None; // 初始化 HEAD 哈希。
            let mut branch = None; // 初始化分支名。

            for field in entry { // 遍历条目字段。
                if let Some(path) = field.strip_prefix(b"worktree ") { // 如果是工作树路径字段。
                    root = Some(git_path_from_bytes(path)?); // 解码为路径。
                } else if let Some(head) = field.strip_prefix(b"HEAD ") { // 如果是 HEAD 字段。
                    head_sha = Some( // 记录 HEAD 哈希。
                        std::str::from_utf8(head) // 转为 UTF-8。
                            .context("worktree HEAD is not valid UTF-8")? // 添加上下文错误信息。
                            .to_owned(), // 转为拥有所有权的字符串。
                    );
                } else if let Some(name) = field.strip_prefix(b"branch ") { // 如果是分支字段。
                    branch = Some(name.strip_prefix(b"refs/heads/").unwrap_or(name)); // 去掉 refs/heads/ 前缀。
                }
            }

            let Some(root) = root else { // 如果没有根目录。
                continue; // 跳过该条目。
            };
            let Some(bucket) = root.parent() else { // 如果没有父目录。
                continue; // 跳过该条目。
            };
            // Keep aliases from changing which registration supplies the metadata.
            // 防止别名改变提供元数据的注册项。
            if ![root.as_path(), bucket].into_iter().all(|path| { // 检查根目录和分桶目录是否为真实目录。
                fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_dir()) // 使用符号链接元数据判断是否为目录。
            }) {
                continue; // 不是目录则跳过。
            }
            let canonical_root = dunce::canonicalize(&root).unwrap_or_else(|_| root.clone()); // 规范化工作树根路径。
            let linked_git_file = fs::symlink_metadata(canonical_root.join(".git")) // 检查 .git 文件。
                .is_ok_and(|metadata| metadata.file_type().is_file()); // 判断是否为普通文件。
            if !has_managed_layout(&managed_root, &canonical_root) || !linked_git_file { // 如果不是受管理布局或 .git 不是文件。
                continue; // 跳过该条目。
            }
            if linked_worktree_common_dir(&canonical_root).ok().as_ref() != Some(&source_common_dir) // 如果公共目录不匹配。
            {
                continue; // 跳过该条目。
            }
            // A different linked checkout can occupy a stale registration's path.
            // 另一个关联检出可能占用过期注册的路径。
            // Require its administration directory to point back to this checkout.
            // 要求其管理目录指回此检出。
            let Ok(git_dir) = resolve_git_path(&canonical_root, "--git-dir") else { // 获取 Git 目录。
                continue; // 失败则跳过。
            };
            let Ok(backlink) = fs::read(git_dir.join("gitdir")) else { // 读取 gitdir 反向链接。
                continue; // 失败则跳过。
            };
            let backlink = backlink.strip_suffix(b"\n").unwrap_or(&backlink); // 去掉末尾换行符。
            #[cfg(windows)] // 仅在 Windows 平台编译。
            let backlink = backlink.strip_suffix(b"\r").unwrap_or(backlink); // 去掉回车符。
            let Ok(backlink) = git_path_from_bytes(backlink) else { // 解码反向链接为路径。
                continue; // 失败则跳过。
            };
            let Ok(backlink) = dunce::canonicalize(git_dir.join(backlink)) else { // 规范化反向链接路径。
                continue; // 失败则跳过。
            };
            let Ok(git_file) = dunce::canonicalize(canonical_root.join(".git")) else { // 规范化 .git 文件路径。
                continue; // 失败则跳过。
            };
            if backlink != git_file { // 如果反向链接不匹配。
                continue; // 跳过该条目。
            }
            let cwd = root.join(relative_cwd); // 计算工作树内的工作目录。
            if !is_safe_worktree_cwd(&canonical_root, &cwd) { // 如果工作目录不安全。
                continue; // 跳过该条目。
            }

            let head_sha = head_sha // 获取 HEAD 哈希。
                .with_context(|| format!("managed worktree {} has no HEAD", root.display()))?; // 添加上下文错误信息。
            worktrees.push(ManagedWorktree { // 添加受管理工作树。
                cwd, // 工作目录。
                root, // 工作树根目录。
                source_root: source_root.clone(), // 源仓库根目录。
                source_cwd: source_cwd.clone(), // 源工作目录。
                head_sha, // HEAD 哈希。
                branch: branch.and_then(|name| std::str::from_utf8(name).ok().map(str::to_owned)), // 解码分支名。
            });
        }

        worktrees.sort_by(|left, right| left.root.cmp(&right.root)); // 按根路径排序。
        Ok(worktrees) // 返回工作树列表。
    }

    pub fn bind_thread(&self, checkout: &Path, thread_id: &str) -> Result<()> { // 定义将线程绑定到检出的方法。
        let checkout = self.managed_checkout(checkout)?; // 验证并规范化受管理检出。
        metadata::bind_thread(&checkout, thread_id) // 写入线程绑定元数据。
    }

    pub fn owner(&self, checkout: &Path) -> Result<Option<String>> { // 定义获取检出所属线程的方法。
        let checkout = self.managed_checkout(checkout)?; // 验证并规范化受管理检出。
        metadata::owner(&checkout) // 读取所属线程元数据。
    }

    /// Remove a currently registered checkout from this repository, refusing local changes.
    /// 从该仓库移除当前已注册的检出，并拒绝存在本地改动的情况。
    pub fn remove(&self, source_cwd: &Path, root: &Path) -> Result<()> { // 定义移除工作树的方法。
        let checkout = self // 获取受管理工作树管理器。
            .list(source_cwd)? // 列出所有受管理工作树。
            .into_iter() // 转为迭代器。
            .find(|checkout| checkout.root == root) // 找到指定根目录的工作树。
            .with_context(|| { // 添加上下文错误信息。
                format!( // 构造错误信息。
                    "{} is not a managed worktree in this repository", // 错误信息。
                    root.display() // 根目录显示形式。
                )
            })?;
        let source_cwd = dunce::canonicalize(source_cwd).with_context(|| { // 规范化源工作目录路径。
            format!("cannot resolve current directory {}", source_cwd.display()) // 添加上下文错误信息。
        })?;
        let checkout_root = dunce::canonicalize(&checkout.root) // 规范化工作树根路径。
            .with_context(|| format!("cannot resolve worktree {}", checkout.root.display()))?; // 添加上下文错误信息。
        if source_cwd.starts_with(&checkout_root) { // 如果当前目录位于待删除工作树内。
            bail!("switch to another checkout before deleting the current worktree"); // 返回错误。
        }
        let ignored = git_output( // 检查工作树中是否存在被忽略的本地文件。
            &checkout.root, // 在工作树根执行。
            GitOperation::WorkingTree, // 工作树操作。
            [ // 命令参数。
                OsStr::new("ls-files"), // 列出文件。
                OsStr::new("--others"), // 包含未跟踪文件。
                OsStr::new("--ignored"), // 包含被忽略文件。
                OsStr::new("--exclude-standard"), // 使用标准排除规则。
                OsStr::new("-z"), // 使用空字符分隔。
            ],
        )?;
        if !ignored.stdout.is_empty() { // 如果存在被忽略的本地文件。
            bail!("worktree contains ignored local files; remove them before deleting it"); // 返回错误。
        }
        git_output( // 移除工作树。
            &checkout.source_root, // 在源仓库根执行。
            GitOperation::WorkingTree, // 工作树操作。
            [ // 命令参数。
                OsStr::new("worktree"), // worktree 子命令。
                OsStr::new("remove"), // 移除工作树。
                root.as_os_str(), // 工作树根路径。
            ],
        )?;
        remove_empty_bucket(root); // 移除空分桶目录。
        Ok(()) // 返回成功。
    }

    fn managed_checkout(&self, checkout: &Path) -> Result<PathBuf> { // 定义验证并规范化受管理检出的方法。
        let managed_root = dunce::canonicalize(&self.settings.root).with_context(|| { // 规范化受管理根目录。
            format!( // 构造错误信息。
                "cannot resolve managed worktree root {}", // 错误信息前缀。
                self.settings.root.display() // 根目录显示形式。
            )
        })?;
        let checkout = dunce::canonicalize(checkout) // 规范化检出路径。
            .with_context(|| format!("cannot resolve worktree {}", checkout.display()))?; // 添加上下文错误信息。
        if !has_managed_layout(&managed_root, &checkout) { // 如果不是受管理布局。
            bail!("{} is not a managed worktree", checkout.display()); // 返回错误。
        }

        linked_worktree_common_dir(&checkout)?; // 验证是否为关联工作树。
        Ok(checkout) // 返回规范化后的检出路径。
    }
}

fn remove_worktree(source_root: &Path, root: &Path) -> Result<()> { // 定义强制移除工作树的函数。
    let result = git_output( // 执行强制移除工作树命令。
        source_root, // 在源仓库根执行。
        GitOperation::WorkingTree, // 工作树操作。
        [ // 命令参数。
            OsStr::new("worktree"), // worktree 子命令。
            OsStr::new("remove"), // 移除工作树。
            OsStr::new("--force"), // 强制移除。
            root.as_os_str(), // 工作树根路径。
        ],
    );
    remove_empty_bucket(root); // 移除空分桶目录。
    result.map(|_| ()) // 丢弃输出并返回结果。
}

fn is_safe_worktree_cwd(root: &Path, cwd: &Path) -> bool { // 定义判断工作目录是否安全的函数。
    let Ok(root) = dunce::canonicalize(root) else { // 如果根路径规范化失败。
        return false; // 返回不安全。
    };
    dunce::canonicalize(cwd).is_ok_and(|resolved| resolved.is_dir() && resolved.starts_with(&root)) // 判断工作目录是否为根目录下的真实目录。
}

fn linked_worktree_common_dir(checkout: &Path) -> Result<PathBuf> { // 定义获取关联工作树公共目录的函数。
    if checkout != repository_root(checkout)? { // 如果检出不是仓库根。
        bail!("{} is not a worktree root", checkout.display()); // 返回错误。
    }
    let git_dir = resolve_git_path(checkout, "--git-dir")?; // 获取 Git 目录。
    let common_dir = resolve_git_path(checkout, "--git-common-dir")?; // 获取公共目录。
    if git_dir == common_dir { // 如果两者相同。
        bail!("{} is not a linked worktree", checkout.display()); // 返回错误。
    }
    Ok(common_dir) // 返回公共目录。
}

fn has_managed_layout(root: &Path, checkout: &Path) -> bool { // 定义判断是否符合受管理布局的函数。
    let Ok(relative) = checkout.strip_prefix(root) else { // 如果检出不在根目录下。
        return false; // 返回不符合。
    };
    let mut components = relative.components(); // 获取相对路径组件迭代器。
    let Some(Component::Normal(bucket)) = components.next() else { // 第一个组件必须是普通分桶目录。
        return false; // 返回不符合。
    };
    let Some(bucket) = bucket.to_str() else { // 将分桶名转为字符串。
        return false; // 返回不符合。
    };
    bucket.len() == 4 // 分桶名长度为 4。
        && bucket.bytes().all(|byte| byte.is_ascii_hexdigit()) // 分桶名全为十六进制字符。
        && matches!(components.next(), Some(Component::Normal(_))) // 第二个组件是普通目录名。
        && components.next().is_none() // 没有更多组件。
}

fn resolve_git_path(checkout: &Path, argument: &str) -> Result<PathBuf> { // 定义解析 Git 路径的函数。
    let path = checkout.join(git_path(checkout, ["rev-parse", argument])?); // 拼接 Git 返回的相对路径。
    dunce::canonicalize(&path) // 规范化路径。
        .with_context(|| format!("cannot resolve Git path {}", path.display())) // 添加上下文错误信息。
}

fn repository_root(cwd: &Path) -> Result<PathBuf> { // 定义获取仓库根目录的函数。
    let path = git_path(cwd, ["rev-parse", "--show-toplevel"])?; // 获取仓库顶层路径。
    dunce::canonicalize(&path) // 规范化路径。
        .with_context(|| format!("cannot resolve repository root {}", path.display())) // 添加上下文错误信息。
}