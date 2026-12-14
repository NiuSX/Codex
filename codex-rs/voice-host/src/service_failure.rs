//! Fixed local media service failures for diagnostics without native error text.
//! 固定的本地媒体服务失败原因，用于诊断，不携带原生错误文本（即错误信息不依赖底层平台）。

// 服务失败枚举：覆盖本地媒体服务可能出现的各类失败
#[derive(Debug)]
// 仅在某些受支持的目标平台上才允许该枚举“可能未被使用”而不报警告；
// 其他平台上则允许 dead_code，避免未使用告警。
#[cfg_attr(
    not(any(
        target_os = "macos",
        all(target_os = "linux", target_env = "gnu"),
        all(windows, target_env = "msvc")
    )),
    allow(dead_code)
)]
pub(crate) enum ServiceFailure {
    Playout,  // 播放失败
    Render,   // 渲染失败
    Capture,  // 采集处理失败
    Device,   // 音频设备失败
    Send,     // 语音音频发送失败
}

// 为 ServiceFailure 实现 Display，使每种失败都有固定的诊断文本
impl std::fmt::Display for ServiceFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Playout => "audio playout failed",
            Self::Render => "audio rendering failed",
            Self::Capture => "audio capture processing failed",
            Self::Device => "audio device failed",
            Self::Send => "voice audio send failed",
        })
    }
}

// 将其实现为标准错误类型，便于在错误链中使用
impl std::error::Error for ServiceFailure {}