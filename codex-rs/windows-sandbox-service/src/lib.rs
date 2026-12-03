use anyhow::Result;

#[cfg(windows)]
mod installation_record;
#[cfg(windows)]
mod ipc;

#[cfg(windows)]
mod machine_policy;
#[cfg(windows)]
mod package_identity;
#[cfg(windows)]
mod package_lifecycle;
#[cfg(windows)]
mod provisioning;
#[cfg(windows)]
mod registered_runtime;
#[cfg(windows)]
mod service;
#[cfg(any(windows, test))]
mod uninstall_policy;

/// 运行方式：系统服务或前台进程。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunMode {
    Service,
    #[cfg(debug_assertions)]
    Foreground,
}

/// 启动 Windows 沙箱服务。
pub fn run(mode: RunMode) -> Result<()> {
    #[cfg(windows)]
    {
        match mode {
            RunMode::Service => service::run(),
            #[cfg(debug_assertions)]
            RunMode::Foreground => service::run_foreground(),
        }
    }

    #[cfg(not(windows))]
    {
        let _ = mode;
        anyhow::bail!("the Codex sandbox service is only available on Windows")
    }
}
