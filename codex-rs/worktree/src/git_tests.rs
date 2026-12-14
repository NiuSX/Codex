//! Tests Git output handling and isolation from configured hooks and filters.
//! 测试 Git 输出处理，以及与被配置钩子和过滤器的隔离。

use std::fs; // 引入文件系统操作模块。
use std::path::Path; // 引入路径类型。
use std::process::Command; // 引入命令构建器类型。

#[cfg(unix)] // 仅在 Unix 平台编译。
use anyhow::Context; // 引入为错误添加上下文的扩展 trait。
use anyhow::Result; // 引入通用结果类型。
use pretty_assertions::assert_eq; // 引入带友好差异对比的断言宏。
use tempfile::TempDir; // 引入临时目录类型。

use super::GitOperation; // 引入父模块的 Git 操作枚举。
use super::configured_filters; // 引入父模块的过滤器发现函数。
use super::git_output; // 引入父模块的 Git 输出函数。
use super::git_stdout; // 引入父模块的 Git 标准输出函数。

fn setup_git(cwd: &Path, args: &[&str]) -> Result<()> { // 定义在指定目录运行 Git 配置命令的辅助函数。
    let output = Command::new("git").current_dir(cwd).args(args).output()?; // 在指定目录执行 Git 命令并获取输出。
    if !output.status.success() { // 如果命令执行失败。
        anyhow::bail!( // 返回包含标准错误的错误。
            "git setup failed: {}", // 错误信息前缀。
            String::from_utf8_lossy(&output.stderr).trim() // 附加标准错误内容。
        );
    }
    Ok(()) // 返回成功。
}

fn repository() -> Result<(TempDir, std::path::PathBuf)> { // 定义创建一个测试仓库的辅助函数。
    let directory = tempfile::tempdir()?; // 创建临时目录。
    let root = directory.path().join("repository"); // 计算仓库根路径。
    fs::create_dir(&root)?; // 创建仓库目录。
    setup_git(&root, &["init", "-b", "main"])?; // 初始化以 main 为默认分支的仓库。
    setup_git(&root, &["config", "user.name", "Codex Test"])?; // 配置用户名。
    setup_git(&root, &["config", "user.email", "codex@example.invalid"])?; // 配置邮箱。
    fs::write(root.join("tracked.txt"), "tracked\n")?; // 写入一个被跟踪的文件。
    setup_git(&root, &["add", "tracked.txt"])?; // 将该文件加入暂存区。
    setup_git(&root, &["commit", "--no-gpg-sign", "-m", "initial"])?; // 创建初始提交。
    Ok((directory, root)) // 返回临时目录句柄和仓库根路径。
}

#[test] // 标记为测试函数。
fn git_stdout_returns_trimmed_output() -> Result<()> { // 测试 git_stdout 是否返回去除首尾空白的结果。
    let (_directory, root) = repository()?; // 创建测试仓库。
    assert_eq!(git_stdout(&root, ["branch", "--show-current"])?, "main"); // 断言当前分支为 main。
    Ok(()) // 返回成功。
}

#[test] // 标记为测试函数。
fn git_output_reports_nonzero_exit_status() -> Result<()> { // 测试 git_output 是否报告非零退出状态。
    let (_directory, root) = repository()?; // 创建测试仓库。
    let error = git_output( // 执行一个应当失败的 Git 命令。
        &root, // 工作目录。
        GitOperation::WorkingTree, // 工作树操作。
        ["rev-parse", "--verify", "missing-ref"], // 查询不存在的引用。
    )
    .expect_err("unknown revision should fail"); // 断言该命令应失败并取出错误。
    assert!(error.to_string().contains("git command failed")); // 断言错误信息包含失败提示。
    Ok(()) // 返回成功。
}

#[test] // 标记为测试函数。
fn discovers_filter_drivers_with_dotted_names() -> Result<()> { // 测试能否发现带点号的过滤器驱动名。
    let (_directory, root) = repository()?; // 创建测试仓库。
    setup_git( // 配置一个带点号嵌套的过滤器。
        &root, // 工作目录。
        &["config", "filter.some.nested.driver.smudge", "cat"], // 设置 smudge 过滤器。
    )?;
    setup_git(&root, &["config", "filter.simple.required", "true"])?; // 配置一个简单过滤器的 required。
    setup_git(&root, &["config", "filter.x=y.process", "cat"])?; // 配置一个名字含等号的过滤器。

    let filters = configured_filters(&root)?; // 获取已配置的过滤器集合。
    assert!(filters.contains("some.nested.driver")); // 断言包含带点号的驱动名。
    assert!(filters.contains("simple")); // 断言包含简单驱动名。
    assert!(filters.contains("x=y")); // 断言包含带等号的驱动名。
    Ok(()) // 返回成功。
}

#[cfg(unix)] // 仅在 Unix 平台编译。
#[test] // 标记为测试函数。
fn checkout_does_not_execute_configured_hooks_fsmonitor_or_filters() -> Result<()> { // 测试 checkout 不会执行配置的钩子、fsmonitor 或过滤器。
    let (directory, root) = repository()?; // 创建测试仓库。
    fs::write(root.join(".gitattributes"), "*.txt filter=x=y -text\n")?; // 写入属性文件以绑定过滤器。
    setup_git(&root, &["add", ".gitattributes"])?; // 将属性文件加入暂存区。
    setup_git(&root, &["commit", "--no-gpg-sign", "-m", "attributes"])?; // 提交属性文件。

    let hooks = directory.path().join("hooks"); // 计算钩子目录路径。
    fs::create_dir(&hooks)?; // 创建钩子目录。
    let hook_marker = directory.path().join("hook-executed"); // 钩子执行标记文件路径。
    let hook = hooks.join("post-checkout"); // post-checkout 钩子路径。
    write_marker_script(&hook, &hook_marker)?; // 写入会留下标记的钩子脚本。

    let fsmonitor_marker = directory.path().join("fsmonitor-executed"); // fsmonitor 执行标记文件路径。
    let fsmonitor = directory.path().join("fsmonitor"); // fsmonitor 脚本路径。
    write_marker_script(&fsmonitor, &fsmonitor_marker)?; // 写入会留下标记的 fsmonitor 脚本。

    let filter_marker = directory.path().join("filter-executed"); // 过滤器执行标记文件路径。
    let filter = directory.path().join("filter"); // 过滤器脚本路径。
    write_marker_script(&filter, &filter_marker)?; // 写入会留下标记的过滤器脚本。

    setup_git( // 配置钩子路径。
        &root, // 工作目录。
        &[
            "config", // 配置子命令。
            "core.hooksPath", // 钩子路径配置项。
            hooks.to_str().context("hooks path")?, // 钩子目录路径字符串。
        ],
    )?;
    setup_git( // 配置 fsmonitor。
        &root, // 工作目录。
        &[
            "config", // 配置子命令。
            "core.fsmonitor", // fsmonitor 配置项。
            fsmonitor.to_str().context("fsmonitor path")?, // fsmonitor 脚本路径字符串。
        ],
    )?;
    for attribute in ["clean", "smudge", "process"] { // 遍历三种过滤器属性。
        setup_git( // 为每种属性配置过滤器脚本。
            &root, // 工作目录。
            &[
                "config", // 配置子命令。
                &format!("filter.x=y.{attribute}"), // 过滤器属性配置项。
                filter.to_str().context("filter path")?, // 过滤器脚本路径字符串。
            ],
        )?;
    }
    setup_git(&root, &["config", "filter.x=y.required", "true"])?; // 将过滤器标记为必需。

    let checkout = directory.path().join("checkout"); // 计算 checkout 目录路径。
    git_output( // 通过 worktree add 创建一个检出的工作树。
        &root, // 工作目录。
        GitOperation::WorkingTree, // 工作树操作。
        [
            "worktree", // worktree 子命令。
            "add", // 添加工作树。
            "--detach", // 分离 HEAD。
            checkout.to_str().context("checkout path")?, // 检出目录路径字符串。
            "HEAD", // 检出 HEAD。
        ],
    )?;
    git_output( // 在检出的工作树中执行 status。
        &checkout, // 检出目录。
        GitOperation::WorkingTree, // 工作树操作。
        ["status", "--porcelain"], // 以机器可读格式查看状态。
    )?;

    assert!(!hook_marker.exists(), "repository hook was executed"); // 断言钩子未被执行。
    assert!(!fsmonitor_marker.exists(), "fsmonitor helper was executed"); // 断言 fsmonitor 未被执行。
    assert!(!filter_marker.exists(), "attribute filter was executed"); // 断言过滤器未被执行。
    assert_eq!( // 断言检出文件内容未被过滤器改写。
        fs::read_to_string(checkout.join("tracked.txt"))?, // 读取检出文件内容。
        "tracked\n" // 期望的原始内容。
    );
    Ok(()) // 返回成功。
}

#[cfg(unix)] // 仅在 Unix 平台编译。
fn write_marker_script(path: &Path, marker: &Path) -> Result<()> { // 定义写入会留下标记的可执行脚本的辅助函数。
    let marker = marker.to_str().context("marker path is not valid UTF-8")?; // 将标记路径转为字符串。
    codex_utils_cargo_bin::write_executable( // 写入可执行脚本。
        path, // 脚本路径。
        &format!("#!/bin/sh\nprintf executed > '{marker}'\ncat\n"), // 脚本内容：写标记后透传输入。
    )?;
    Ok(()) // 返回成功。
}

#[cfg(unix)] // 仅在 Unix 平台编译。
#[test] // 标记为测试函数。
fn default_base_ignores_unrelated_non_utf8_refs() -> Result<()> { // 测试默认基分支解析会忽略无关的非 UTF-8 引用。
    let (_directory, root) = repository()?; // 创建测试仓库。
    let head = git_stdout(&root, ["rev-parse", "HEAD"])?; // 获取当前 HEAD 提交哈希。
    // Packed refs work even on filesystems that cannot store non-UTF-8 filenames.
    // packed-refs 即使在不支持非 UTF-8 文件名的文件系统上也能工作。
    fs::write( // 写入包含非 UTF-8 引用的 packed-refs。
        root.join(".git/packed-refs"), // packed-refs 文件路径。
        [head.as_bytes(), b" refs/heads/unrelated-\xff\n"].concat(), // 拼接哈希与含非法字节的引用名。
    )?;
    assert_eq!(super::default_worktree_base(&root)?, "refs/heads/main"); // 断言默认基分支为本地 main。
    setup_git( // 创建远程发布分支引用。
        &root, // 工作目录。
        &["update-ref", "refs/remotes/origin/release/stable", "HEAD"], // 将远程引用指向 HEAD。
    )?;
    setup_git( // 设置 origin 的符号 HEAD 引用。
        &root, // 工作目录。
        &[
            "symbolic-ref", // 创建符号引用。
            "refs/remotes/origin/HEAD", // 远程 HEAD 引用。
            "refs/remotes/origin/release/stable", // 指向发布分支。
        ],
    )?;
    assert_eq!( // 断言默认基分支优先选择 origin HEAD。
        super::default_worktree_base(&root)?, // 解析默认基分支。
        "refs/remotes/origin/release/stable" // 期望的远程分支。
    );
    Ok(()) // 返回成功。
}