//! Runs isolated Git commands and decodes native filesystem paths.
//! 运行隔离的 Git 命令并解码原生文件系统路径。
//!
//! Commands remove inherited repository selectors and per-command Git config,
//! select the repository from the supplied working directory, and disable hooks
//! and filesystem monitoring.
//! 命令会移除继承的仓库选择器和逐命令 Git 配置，从指定工作目录选择仓库，并禁用钩子和文件系统监控。
//!
//! Filesystem monitoring is disabled uniformly, including Git's built-in daemon,
//! rather than probing support. These command-local overrides avoid running
//! repository-configured helpers without changing persistent Git settings.
//! 统一禁用文件系统监控（包括 Git 内置守护进程），而不是探测支持；这些命令级覆盖避免运行仓库配置的辅助程序，且不改变持久 Git 设置。
//!
//! Working-tree operations also disable configured clean, smudge, and process filters.
//! 工作树操作还会禁用已配置的 clean、smudge 和 process 过滤器。

use std::collections::BTreeSet; // 引入有序集合类型。
use std::ffi::OsStr; // 引入平台原生字符串切片类型。
use std::path::Path; // 引入路径类型。
use std::path::PathBuf; // 引入拥有所有权的路径类型。
use std::process::Command; // 引入命令构建器类型。
use std::process::Output; // 引入命令输出类型。

use anyhow::Context; // 引入为错误添加上下文的扩展 trait。
use anyhow::Result; // 引入通用结果类型。
use anyhow::bail; // 引入提前返回错误的宏。
use codex_git_utils::SAFE_BARE_REPOSITORY_CONFIG; // 引入安全的裸仓库配置常量。
use codex_git_utils::git_config_override_env; // 引入 Git 配置覆盖环境变量生成函数。
use codex_protocol::shell_environment::scrub_non_inheritable_env_vars; // 引入清理不可继承环境变量的函数。

const DISABLED_HOOKS_PATH: &str = if cfg!(windows) { "NUL" } else { "/dev/null" }; // 定义禁用钩子时使用的空路径。

#[derive(Clone, Copy)] // 派生克隆和拷贝能力。
pub(crate) enum GitOperation { // 定义 Git 操作类型枚举。
    Metadata, // 表示元数据类操作。
    WorkingTree, // 表示工作树类操作。
}

pub(crate) fn git_output( // 定义执行 Git 命令并返回输出的函数。
    cwd: &Path, // 命令执行的工作目录。
    operation: GitOperation, // 本次操作类型。
    args: impl IntoIterator<Item = impl AsRef<OsStr>>, // 传给 Git 的参数迭代器。
) -> Result<Output> { // 返回命令输出结果。
    let mut command = base_git_command(cwd); // 构建基础 Git 命令。
    if matches!(operation, GitOperation::WorkingTree) { // 如果是工作树操作。
        command.envs(git_config_override_env( // 设置 Git 配置覆盖环境变量。
            configured_filters(cwd)?.into_iter().flat_map(|filter| { // 获取已配置过滤器并展开为环境变量。
                [ // 返回每个过滤器的四个覆盖项。
                    (format!("filter.{filter}.process"), String::new()), // 禁用 process 过滤器。
                    (format!("filter.{filter}.clean"), String::new()), // 禁用 clean 过滤器。
                    (format!("filter.{filter}.smudge"), String::new()), // 禁用 smudge 过滤器。
                    (format!("filter.{filter}.required"), "false".to_owned()), // 将 required 设为 false。
                ]
            }),
        ));
    }
    let output = command.args(args).output().context("failed to start git")?; // 执行命令并添加上下文错误信息。
    ensure_git_success(&output)?; // 确保命令执行成功。
    Ok(output) // 返回输出。
}

pub(crate) fn git_stdout<I, S>(cwd: &Path, args: I) -> Result<String> // 定义执行 Git 命令并返回标准输出的函数。
where // 泛型约束开始。
    I: IntoIterator<Item = S>, // 参数迭代器类型。
    S: AsRef<OsStr>, // 参数元素类型。
{
    let output = git_output(cwd, GitOperation::WorkingTree, args)?; // 以工作树操作执行 Git 命令。
    let stdout = String::from_utf8(output.stdout).context("git output is not valid UTF-8")?; // 将输出转为 UTF-8 字符串。
    Ok(stdout.trim().to_owned()) // 去除首尾空白并返回。
}

pub(crate) fn git_path<I, S>(cwd: &Path, args: I) -> Result<PathBuf> // 定义执行 Git 命令并返回路径的函数。
where // 泛型约束开始。
    I: IntoIterator<Item = S>, // 参数迭代器类型。
    S: AsRef<OsStr>, // 参数元素类型。
{
    let output = git_output(cwd, GitOperation::Metadata, args)?; // 以元数据操作执行 Git 命令。
    let bytes = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout); // 去掉末尾换行符。
    #[cfg(windows)] // 仅在 Windows 平台编译。
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes); // 去掉 Windows 下的回车符。
    git_path_from_bytes(bytes) // 将字节解码为路径。
}

pub(crate) fn git_path_from_bytes(bytes: &[u8]) -> Result<PathBuf> { // 定义将字节解码为路径的函数。
    if bytes.is_empty() { // 如果字节为空。
        bail!("git returned an empty path"); // 返回错误。
    }
    #[cfg(unix)] // 仅在 Unix 平台编译。
    {
        use std::os::unix::ffi::OsStringExt; // 引入 Unix 原生字符串扩展 trait。
        Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes.to_vec()))) // 用原始字节构造路径。
    }
    #[cfg(not(unix))] // 在非 Unix 平台编译。
    {
        Ok(PathBuf::from( // 构造路径。
            std::str::from_utf8(bytes).context("git path is not valid UTF-8")?, // 先按 UTF-8 解码字节。
        ))
    }
}

/// Resolves the cached repository default without fetching or inheriting Git selectors.
/// 在不拉取且不继承 Git 选择器的情况下解析缓存的仓库默认分支。
/// Prefer a remote HEAD (origin first), then conventional main/master refs.
/// 优先使用远程 HEAD（origin 优先），其次使用常规的 main/master 引用。
pub fn default_worktree_base(cwd: &Path) -> Result<String> { // 定义解析默认工作树基分支的函数。
    let output = git_output( // 执行 Git 命令。
        cwd, // 工作目录。
        GitOperation::Metadata, // 元数据操作。
        [ // 命令参数。
            "for-each-ref", // 遍历引用。
            "--format=%(refname) %(symref)", // 输出引用名和符号引用目标。
            "refs/remotes", // 远程引用。
            "refs/heads", // 本地分支引用。
        ],
    )?;
    // Unrelated refs may contain non-UTF-8 bytes. Decode only the chosen base,
    // 无关引用可能包含非 UTF-8 字节，因此只解码最终选中的基分支。
    // because CreateWorktree accepts a UTF-8 revision.
    // 因为 CreateWorktree 接受 UTF-8 修订版本。
    let branches = output // 获取命令输出。
        .stdout // 标准输出字节。
        .split(|byte| *byte == b'\n') // 按换行符分割。
        .filter_map(|line| { // 过滤并映射每一行。
            let line = line.strip_suffix(b"\r").unwrap_or(line); // 去掉回车符。
            let separator = line.iter().position(|byte| *byte == b' ')?; // 找到空格分隔符位置。
            Some((&line[..separator], &line[separator + 1..])) // 返回引用名和目标切片。
        })
        .collect::<Vec<_>>(); // 收集为向量。
    let base = branches // 获取分支列表。
        .iter() // 遍历分支。
        .filter(|(name, target)| name.ends_with(b"/HEAD") && !target.is_empty()) // 筛选远程 HEAD 且目标非空。
        .min_by_key(|(name, _)| (!name.starts_with(b"refs/remotes/origin/"), *name)) // 优先选择 origin 的 HEAD。
        .map(|(_, target)| *target) // 取出目标引用。
        .or_else(|| { // 如果没有远程 HEAD，则回退到常规分支。
            [ // 候选分支列表。
                b"refs/remotes/origin/main".as_slice(), // origin/main。
                b"refs/remotes/origin/master".as_slice(), // origin/master。
                b"refs/heads/main".as_slice(), // 本地 main。
                b"refs/heads/master".as_slice(), // 本地 master。
            ]
            .into_iter() // 转为迭代器。
            .find(|candidate| branches.iter().any(|(branch, _)| branch == candidate)) // 找到第一个存在的候选分支。
        })
        .context("Could not determine the project's default branch.")?; // 若都找不到则返回错误。
    std::str::from_utf8(base) // 将基分支字节转为 UTF-8 字符串。
        .context("The project's default branch is not valid UTF-8.") // 添加上下文错误信息。
        .map(str::to_owned) // 转为拥有所有权的字符串。
}

fn base_git_command(cwd: &Path) -> Command { // 定义构建基础 Git 命令的函数。
    let mut command = Command::new("git"); // 创建 git 命令。
    // Git wrappers export repository-local state to their children. Select this
    // Git 包装器会向子进程导出仓库本地状态，因此从 cwd 选择此仓库。
    // repository from cwd, and install only our own per-command config below.
    // 并且只在下方安装我们自己的逐命令配置。
    for name in [ // 遍历需要移除的环境变量名。
        "GIT_ALTERNATE_OBJECT_DIRECTORIES", // 备用对象目录。
        "GIT_CEILING_DIRECTORIES", // 目录搜索上限。
        "GIT_CONFIG", // Git 配置文件。
        "GIT_CONFIG_PARAMETERS", // Git 配置参数。
        "GIT_CONFIG_COUNT", // Git 配置数量。
        "GIT_OBJECT_DIRECTORY", // 对象目录。
        "GIT_DIR", // Git 目录。
        "GIT_WORK_TREE", // 工作树目录。
        "GIT_IMPLICIT_WORK_TREE", // 隐式工作树。
        "GIT_GRAFT_FILE", // graft 文件。
        "GIT_INDEX_FILE", // 索引文件。
        "GIT_NO_REPLACE_OBJECTS", // 禁用替换对象。
        "GIT_REPLACE_REF_BASE", // 替换引用基。
        "GIT_PREFIX", // 路径前缀。
        "GIT_SHALLOW_FILE", // 浅克隆文件。
        "GIT_COMMON_DIR", // 公共目录。
    ] {
        command.env_remove(name); // 移除继承的环境变量。
    }
    command // 继续配置命令。
        .current_dir(cwd) // 设置工作目录。
        .arg("-c") // 传入配置参数标志。
        .arg(SAFE_BARE_REPOSITORY_CONFIG) // 设置安全的裸仓库配置。
        .arg("-c") // 传入配置参数标志。
        .arg(format!("core.hooksPath={DISABLED_HOOKS_PATH}")) // 禁用钩子路径。
        .arg("-c") // 传入配置参数标志。
        .arg("core.fsmonitor=") // 禁用文件系统监控。
        .arg("-c") // 传入配置参数标志。
        .arg("attr.tree=") // 清空属性树。
        .arg("-c") // 传入配置参数标志。
        .arg("core.attributesFile=") // 清空属性文件。
        .env("GIT_LFS_SKIP_SMUDGE", "1") // 跳过 Git LFS smudge。
        .env("GIT_TERMINAL_PROMPT", "0"); // 禁用终端交互提示。
    scrub_non_inheritable_env_vars(&mut command); // 清理不可继承的环境变量。
    command // 返回构建好的命令。
}

fn configured_filters(cwd: &Path) -> Result<BTreeSet<String>> { // 定义获取已配置过滤器名称的函数。
    let output = base_git_command(cwd) // 构建基础 Git 命令。
        .args([ // 传入参数。
            "config", // 配置子命令。
            "--null", // 使用空字符分隔输出。
            "--name-only", // 只输出名称。
            "--get-regexp", // 按正则获取配置。
            "^filter\\.", // 匹配 filter 开头的配置。
        ])
        .output() // 执行并获取输出。
        .context("failed to inspect Git filter configuration")?; // 添加上下文错误信息。

    if !output.status.success() { // 如果命令执行失败。
        if output.status.code() == Some(1) { // 如果退出码为 1（表示没有匹配项）。
            return Ok(BTreeSet::new()); // 返回空集合。
        }
        ensure_git_success(&output)?; // 其他错误则返回错误。
    }

    let mut filters = BTreeSet::new(); // 创建过滤器名称集合。
    let names = String::from_utf8(output.stdout).context("Git filter names are not valid UTF-8")?; // 将输出转为 UTF-8 字符串。
    for name in names.split('\0') { // 按空字符分割每个名称。
        if let Some((driver, attribute)) = name // 尝试解析过滤器名称。
            .strip_prefix("filter.") // 去掉 filter. 前缀。
            .and_then(|name| name.rsplit_once('.')) // 按最后一个点分割驱动名和属性名。
            && !driver.is_empty() // 驱动名非空。
            && matches!(attribute, "clean" | "smudge" | "process" | "required") // 属性名是已知过滤器属性。
        {
            filters.insert(driver.to_owned()); // 插入驱动名。
        }
    }
    Ok(filters) // 返回过滤器集合。
}

fn ensure_git_success(output: &Output) -> Result<()> { // 定义检查 Git 命令是否成功的函数。
    if output.status.success() { // 如果命令成功。
        return Ok(()); // 直接返回成功。
    }
    let stderr = String::from_utf8_lossy(&output.stderr); // 将标准错误转为字符串。
    bail!("git command failed: {}", stderr.trim()) // 返回包含标准错误的错误信息。
}

#[cfg(test)] // 仅在测试时编译。
#[path = "git_tests.rs"] // 指定测试模块文件路径。
mod tests; // 声明测试模块。