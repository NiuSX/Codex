//! Keep non-native helper targets buildable without linking a host audio backend.
//! 让非原生的 helper 目标在不链接宿主音频后端的情况下仍可编译构建。

// 标准库 IO
use std::io;

// 列出音频设备：非原生目标不支持，直接返回错误
pub(super) fn list_devices(
    _: codex_realtime_webrtc::AudioDeviceKind,
) -> io::Result<Vec<codex_realtime_webrtc::AudioDevice>> {
    Err(io::Error::other(
        "audio devices unavailable for this helper target",
    ))
}

/// 设备占位结构：非原生目标上不存在真正的音频设备。
pub(super) struct Devices;

impl Devices {
    // 接收一个入站 RTP 包：非原生目标上必然失败
    pub(super) fn receive(&self, _: crate::incoming::ReceivedRtp) -> io::Result<()> {
        Self::open(Default::default()).map(|_| ())
    }

    // 取回设备音频状态：非原生目标上必然失败
    pub(super) fn take_state(&self) -> io::Result<codex_realtime_webrtc::AudioState> {
        Self::open(Default::default()).map(|_| codex_realtime_webrtc::AudioState::default())
    }

    // 打开音频设备：非原生目标上必然失败
    pub(super) fn open(_: codex_realtime_webrtc::AudioDeviceSelection) -> io::Result<Self> {
        Err(io::Error::other(
            "audio devices unavailable for this helper target",
        ))
    }

    // 设置音频控制：非原生目标上必然失败
    pub(super) fn set_controls(&self, _: codex_realtime_webrtc::AudioControls) -> io::Result<()> {
        Self::open(Default::default()).map(|_| ())
    }

    // 驱动设备服务：非原生目标上必然失败
    pub(super) async fn service(
        &mut self,
        _: &mut crate::audio_track::AudioTrack,
    ) -> io::Result<usize> {
        Self::open(Default::default()).map(|_| 0)
    }
}