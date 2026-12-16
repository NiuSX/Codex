# codex-git-utils

与 git 交互的辅助函数，包括补丁应用。本 crate 还为那些仅把 git 用作可重置 diff 机制的内部目录暴露了轻量级基线 API：`ensure_git_baseline_repository` 保留可用的 `root/.git` 基线，或在缺失/不可用时创建一个；`reset_git_repository` 用全新的单提交基线替换 `root/.git`；`diff_since_latest_init` 返回结构化文件变更，以及从该基线到当前目录内容的 unified diff。

```rust,no_run
use std::path::Path;

use codex_git_utils::{apply_git_patch, ApplyGitRequest};

let repo = Path::new("/path/to/repo");

// 对仓库应用一个补丁（此处省略）。
let request = ApplyGitRequest {
    cwd: repo.to_path_buf(),
    diff: String::from("...diff contents..."),
    revert: false,
    preflight: false,
};
let result = apply_git_patch(&request)?;
```
