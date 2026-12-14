//! Pumps bounded device queues through capture processing and the outgoing audio track.
//! Devices retain real stream ownership; all queued and partial capture obey mute generations.
//! Muted sessions send generated Opus silence independently of device capture.
//! Retain at most one encoded batch and return between packets so controls can take priority.
//! 将有限设备队列通过采集处理与出站音频轨道进行泵送。
//! 设备保留真实的流所有权；所有排队与半包采集都遵循静音纪元。
//! 静音会话会发送生成的 Opus 静音，独立于设备采集。
//! 最多保留一个已编码批次，并在包之间返回，以便控制消息优先处理。

// 标准库：双端队列、IO、原子引用计数、原子顺序、时间戳
use std::collections::VecDeque;
use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

// 引入父模块中的最大采集年龄、缓冲区、处理模块与失败类型
use super::MAX_CAPTURE_AGE;
use super::buffers::Buffers;
use super::processing;
use crate::service_failure::ServiceFailure;

/// 采集 worker：处理采集/渲染帧、执行静音控制并发送编码音频。
pub(super) struct CaptureWorker {
    pub(super) buffers: Arc<Buffers>,                          // 共享缓冲区
    pub(super) processor: processing::Processor,               // 音频处理器（重采样/AEC/编码）
    pub(super) pending: VecDeque<crate::audio_track::EncodedAudio>, // 待发送的编码音频
}

impl CaptureWorker {
    /// 应用音频控制：先处理扬声器抑制，再处理麦克风静音。
    pub(super) fn set_controls(
        &mut self,
        controls: codex_realtime_webrtc::AudioControls,
    ) -> io::Result<()> {
        // Retire the old sink before rebuilding microphone processing.
        // 在重建麦克风处理之前先退役旧的 sink。
        self.buffers
            .set_speaker_disabled(controls.speaker_suppressed)?;
        let previous = self.buffers.microphone.load(Ordering::Acquire);
        // 设置麦克风静音，若纪元变化则清空待发送并重置处理器
        Buffers::set_disabled(&self.buffers.microphone, controls.microphone_muted)?;
        if previous != self.buffers.microphone.load(Ordering::Acquire) {
            self.pending.clear();
            self.processor.reset().map_err(io::Error::other)?;
        }
        Ok(())
    }

    /// 驱动采集服务：处理渲染与采集队列，并发送最多一个编码包。
    pub(super) async fn service(
        &mut self,
        audio: &mut crate::audio_track::AudioTrack,
        now: impl Fn() -> Instant,
    ) -> io::Result<usize> {
        // Some backends start callbacks during stream construction, before open returns.
        // 某些后端会在流构造期间、open 返回之前就开始回调。
        self.buffers.serviced.store(true, Ordering::Release);
        let generation = self.buffers.microphone.load(Ordering::Acquire);
        // 若渲染队列曾丢弃数据，则重置渲染侧并清空队列
        if self.buffers.render_dropped.swap(false, Ordering::AcqRel) {
            self.processor.reset_render();
            for _ in 0..self.buffers.rendered.capacity() {
                if self.buffers.rendered.pop().is_none() {
                    break;
                }
            }
        }
        // 若采集队列曾丢弃数据，则清空待发送、重置处理器并清空采集队列
        if self.buffers.capture_dropped.swap(false, Ordering::AcqRel) {
            self.pending.clear();
            self.processor.reset().map_err(io::Error::other)?;
            for _ in 0..self.buffers.capture.capacity() {
                if self.buffers.capture.pop().is_none() {
                    break;
                }
            }
        }
        // 处理渲染参考帧：丢弃过期帧，并在首次遇到过期帧时重置渲染侧
        let mut render_stale = false;
        for _ in 0..self.buffers.rendered.capacity() {
            let Some(frame) = self.buffers.rendered.pop() else {
                break;
            };
            if frame.at.elapsed() > MAX_CAPTURE_AGE {
                if !render_stale {
                    self.processor.reset_render();
                    render_stale = true;
                }
                continue;
            }
            render_stale = false;
            self.processor
                .render(&frame)
                .map_err(|_| io::Error::other(ServiceFailure::Render))?;
        }
        // 仅在无待发送数据时处理采集队列
        if self.pending.is_empty() {
            let mut capture_stale = false;
            for _ in 0..self.buffers.capture.capacity() {
                let Some(frame) = self.buffers.capture.pop() else {
                    break;
                };
                // 仅处理非抑制状态且纪元匹配的帧
                if generation.is_multiple_of(2) && frame.generation == generation {
                    // 过期帧：清空待发送并重置处理器
                    if now().saturating_duration_since(frame.at) > processing::MAX_PROCESSING_DELAY
                    {
                        self.pending.clear();
                        if !capture_stale {
                            self.processor.reset().map_err(io::Error::other)?;
                            capture_stale = true;
                        }
                        continue;
                    }
                    capture_stale = false;
                    // 处理采集帧并收集编码结果
                    let frames = self.processor.capture(&frame, &now);
                    match frames {
                        Ok(frames) => self.pending.extend(frames),
                        Err(processing::PROCESSING_LATE) => {
                            self.pending.clear();
                            self.processor.reset().map_err(io::Error::other)?;
                        }
                        Err(_) => return Err(io::Error::other(ServiceFailure::Capture)),
                    }
                }
            }
        }
        // 设备失败则返回错误
        if self.buffers.failed.load(Ordering::Acquire) {
            return Err(io::Error::other(ServiceFailure::Device));
        }
        // 取出一个待发送编码帧；若无则视静音状态决定是否发送静音
        let Some(frame) = self.pending.pop_front() else {
            if !generation.is_multiple_of(2) {
                audio
                    .send_muted_silence(now())
                    .await
                    .map_err(|_| io::Error::other(ServiceFailure::Send))?;
            }
            return Ok(0);
        };
        // 待发送帧若已过期，则清空并重置处理器
        if now().saturating_duration_since(frame.at) > processing::MAX_PROCESSING_DELAY {
            self.pending.clear();
            self.processor.reset().map_err(io::Error::other)?;
            return Ok(0);
        }
        // 发送该帧
        audio
            .send(frame)
            .await
            .map_err(|_| io::Error::other(ServiceFailure::Send))?;
        Ok(1)
    }
}

#[cfg(test)]
#[path = "capture_worker_tests.rs"]
mod tests;