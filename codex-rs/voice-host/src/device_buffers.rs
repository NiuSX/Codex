//! Meter reads clear accumulated peaks and surface callback failures.
//! Preallocated callback buffers pack small callbacks into full queue slots without locks.
//! Generation changes, rejected capture buffers and capture gaps discard incomplete frames.
//! Capture/render capacity covers the worker deadline; playback and callback limits stay fixed.
//! 计量读取会清零累计峰值，并暴露回调失败。
//! 预分配的回调缓冲区将小回调无锁地打包成完整的队列槽位。
//! 纪元变化、被拒绝的采集缓冲区以及采集间隙都会丢弃不完整的帧。
//! 采集/渲染容量覆盖 worker 截止时间；播放与回调上限保持固定。

// 标准库：互斥锁、中毒错误、原子类型与顺序、时长、时间戳
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU16;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

// 无锁环形队列
use crossbeam_queue::ArrayQueue;

// 每个处理块固定 256 个样本
pub(super) const BLOCK: usize = 256;
// 队列容量（块数）
pub(super) const QUEUE_CAPACITY: usize = 32;
// 单次回调允许的最大帧数
pub(super) const MAX_CALLBACK_FRAMES: usize = BLOCK * QUEUE_CAPACITY;
// Allow ordinary timestamp jitter consistently at both capture buffering boundaries.
// 在两个采集缓冲边界上一致地容忍普通的时间戳抖动。
pub(super) const CAPTURE_GAP_TOLERANCE: Duration = Duration::from_millis(/*millis*/ 20);

/// 一帧音频数据：样本、有效长度、时间戳与纪元。
pub(super) struct Frame {
    pub(super) samples: [f32; BLOCK],
    pub(super) len: usize,
    pub(super) at: Instant,
    pub(super) generation: u64,
}

/// Packs serialized callbacks without allocating; only complete blocks enter the queue.
/// The oldest sample keeps its timestamp. Callers reset after rejected capture data.
/// 在不分配内存的情况下打包串行回调；只有完整的块才会进入队列。
/// 最早的样本保留其时间戳。调用方在被拒绝的采集数据之后需要重置。
#[derive(Default)]
pub(super) struct FramePacker {
    frame: Option<Frame>,
}

impl FramePacker {
    // 清空当前半包
    pub(super) fn reset(&mut self) {
        self.frame = None;
    }

    // Capture checks continuity before packing can hide a gap inside an old partial block.
    // Render callbacks retain their separate existing packing behavior.
    // 采集在打包可能把间隙隐藏进旧半包之前先检查连续性。
    // 渲染回调保留其各自已有的打包行为。
    pub(super) fn discard_capture_gap(&mut self, start: Instant, rate: f64) {
        if self.frame.as_ref().is_some_and(|partial| {
            let end = partial.at + Duration::from_secs_f64(partial.len as f64 / rate);
            start.saturating_duration_since(end) > CAPTURE_GAP_TOLERANCE
        }) {
            self.reset();
        }
    }

    // 推入一帧，必要时切分/合并，并把完整块推入队列
    pub(super) fn push(&mut self, frame: Frame, rate: f64, queue: &ArrayQueue<Frame>) -> bool {
        // 纪元变化时丢弃旧的半包
        if self
            .frame
            .as_ref()
            .is_some_and(|partial| partial.generation != frame.generation)
        {
            self.reset();
        }
        let mut offset = 0;
        while offset < frame.len {
            // 取出或创建当前半包
            let partial = self.frame.get_or_insert_with(|| Frame {
                samples: [0.0; BLOCK],
                len: 0,
                at: frame.at + Duration::from_secs_f64(offset as f64 / rate),
                generation: frame.generation,
            });
            let count = (BLOCK - partial.len).min(frame.len - offset);
            // 拷贝样本到半包
            partial.samples[partial.len..partial.len + count]
                .copy_from_slice(&frame.samples[offset..offset + count]);
            partial.len += count;
            offset += count;
            // 半包填满则尝试入队
            if partial.len == BLOCK
                && let Some(full) = self.frame.take()
                && let Err(rejected) = queue.push(full)
            {
                // Suppressed output is known silence; dropping it cannot lose audible output.
                // Never discard an active generation or a block containing real audio.
                // 被抑制的输出是已知静音；丢弃它不会丢失可听输出。
                // 绝不要丢弃活跃纪元或包含真实音频的块。
                if rejected.generation.is_multiple_of(2)
                    || rejected.samples.iter().any(|sample| *sample != 0.0)
                {
                    return false;
                }
            }
        }
        true
    }
}

/// 共享缓冲区：采集/渲染/播放队列、纪元、失败标志、峰值与排队计数。
pub(super) struct Buffers {
    pub(super) capture: ArrayQueue<Frame>,      // 采集队列
    pub(super) rendered: ArrayQueue<Frame>,     // 渲染参考队列
    pub(super) playback: ArrayQueue<Frame>,     // 播放队列
    pub(super) microphone: AtomicU64,           // 麦克风纪元
    pub(super) speaker: AtomicU64,              // 扬声器纪元
    pub(super) speaker_failure_gate: Mutex<()>, // 扬声器失败门（纪元切换时使用）
    pub(super) serviced: AtomicBool,            // 服务是否已就绪
    pub(super) failed: AtomicBool,              // 是否已失败
    pub(super) capture_dropped: AtomicBool,     // 是否发生过采集丢弃
    pub(super) render_dropped: AtomicBool,      // 是否发生过渲染丢弃
    pub(super) microphone_peak: AtomicU16,      // 麦克风峰值
    pub(super) speaker_peak: AtomicU16,         // 扬声器峰值
    pub(super) queued: AtomicU32,               // 播放队列中已排队的样本数
}

impl Buffers {
    // 读取并清空累计峰值；若设备已失败则返回错误
    pub(super) fn take_state(&self) -> std::io::Result<codex_realtime_webrtc::AudioState> {
        if self.failed.load(Ordering::Acquire) {
            return Err(std::io::Error::other("audio device failed"));
        }
        Ok(codex_realtime_webrtc::AudioState {
            microphone_peak: self.microphone_peak.swap(/*val*/ 0, Ordering::AcqRel),
            speaker_peak: self.speaker_peak.swap(/*val*/ 0, Ordering::AcqRel),
        })
    }

    // 按输入/输出采样率构造缓冲区
    pub(super) fn new(input_rate: u32, output_rate: u32) -> Self {
        // Rates are validated before opening devices. A pending batch can defer
        // capture consumption until its freshness deadline plus one in-flight send.
        // 采样率在打开设备之前已校验。待处理批次可能将采集消费推迟到
        // 其新鲜度截止时间再加上一次在途发送。
        let budget = super::processing::MAX_PROCESSING_DELAY
            + crate::audio_track::SEND_TIMEOUT
            + 2 * crate::DEVICE_SERVICE_INTERVAL;
        // 按采样率与预算计算队列容量（块数）
        let capacity = |rate: u32| {
            let samples = (u128::from(rate) * budget.as_nanos()).div_ceil(1_000_000_000);
            (samples as usize + MAX_CALLBACK_FRAMES + BLOCK).div_ceil(BLOCK)
        };
        Self {
            capture: ArrayQueue::new(capacity(input_rate)),
            rendered: ArrayQueue::new(capacity(output_rate)),
            playback: ArrayQueue::new(QUEUE_CAPACITY),
            microphone: AtomicU64::new(/*v*/ 1),   // 初始纪元 1（奇数=禁用）
            speaker: AtomicU64::new(/*v*/ 1),
            speaker_failure_gate: Mutex::new(()),
            serviced: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            capture_dropped: AtomicBool::new(false),
            render_dropped: AtomicBool::new(false),
            microphone_peak: AtomicU16::new(/*v*/ 0),
            speaker_peak: AtomicU16::new(/*v*/ 0),
            queued: AtomicU32::new(/*v*/ 0),
        }
    }

    // 推入播放帧，并维护排队样本计数
    pub(super) fn push_playback(&self, frame: Frame) -> Result<(), ()> {
        let len = frame.len as u32;
        self.queued.fetch_add(len, Ordering::AcqRel);
        self.playback.push(frame).map_err(|_| {
            self.queued.fetch_sub(len, Ordering::AcqRel);
        })
    }

    // 设置扬声器启用/禁用（受失败门保护）
    pub(super) fn set_speaker_disabled(&self, disabled: bool) -> std::io::Result<()> {
        let _transition = self
            .speaker_failure_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Self::set_disabled(&self.speaker, disabled)
    }

    // One control worker writes each epoch. Odd epochs are disabled; every
    // transition advances the epoch so disable/re-enable cannot replay old audio.
    // 每个纪元由一个控制 worker 写入。奇数纪元表示禁用；
    // 每次切换都会推进纪元，因此禁用/再启用不会重放旧音频。
    pub(super) fn set_disabled(epoch: &AtomicU64, disabled: bool) -> std::io::Result<()> {
        let current = epoch.load(Ordering::Acquire);
        // 仅在奇偶性与期望的禁用状态不一致时推进纪元
        if (current % 2 == 1) != disabled {
            epoch.store(
                current
                    .checked_add(1)
                    .ok_or_else(|| std::io::Error::other("audio generation exhausted"))?,
                Ordering::Release,
            );
        }
        Ok(())
    }
}

/// Rejects capture backlog after unmute, using offsets in the device's clock.
/// This is conservative software admission, not a guarantee of hardware clock accuracy.
/// 取消静音后使用设备时钟下的偏移拒绝采集积压。
/// 这是保守的软件准入，并不保证硬件时钟精度。
#[derive(Default)]
pub(super) struct CaptureBoundary {
    generation: Option<u64>,           // 当前纪元
    cutoff: Option<Duration>,          // 采集截止时间
    previous_capture: Option<Duration>,// 上一次接受的采集时间
}

impl CaptureBoundary {
    // 判断该采集是否可被接受
    pub(super) fn accepts(
        &mut self,
        generation: u64,
        callback: Duration,
        capture: Duration,
    ) -> bool {
        // 纪元为奇数或纪元变化：重置边界，并拒绝本帧
        if generation % 2 == 1 || self.generation != Some(generation) {
            self.generation = Some(generation);
            self.cutoff = None;
            self.previous_capture = None;
            // The current callback timestamp may have been sampled before unmute.
            // Wait for the next serialized callback before establishing a cutoff.
            // 当前回调时间戳可能是在取消静音之前采样的。
            // 等到下一个串行回调再建立截止时间。
            return false;
        }
        // 采集时间须不早于截止时间，且不早于上一次接受的采集时间
        let accepted = capture >= *self.cutoff.get_or_insert(callback)
            && self
                .previous_capture
                .is_none_or(|previous| capture >= previous);
        if accepted {
            self.previous_capture = Some(capture);
        }
        accepted
    }
}

/// 播放器：从播放队列取样本，处理纪元切换与越界钳制。
#[derive(Default)]
pub(super) struct Playback {
    frame: Option<Frame>,  // 当前正在消费的帧
    offset: usize,         // 当前帧内的读取偏移
}

impl Playback {
    // 取出下一个输出样本
    pub(super) fn next(&mut self, buffers: &Buffers) -> Option<f32> {
        let epoch = buffers.speaker.load(Ordering::Acquire);
        // 当前帧已消费完或纪元变化，则丢弃剩余并清空
        if self
            .frame
            .as_ref()
            .is_some_and(|frame| frame.generation != epoch || self.offset == frame.len)
        {
            if let Some(frame) = &self.frame {
                buffers.queued.fetch_sub(
                    frame.len.saturating_sub(self.offset) as u32,
                    Ordering::AcqRel,
                );
            }
            self.frame = None;
        }
        // Bound stale-frame work even if a producer keeps writing during a mute.
        // 即使生产者在静音期间持续写入，也限制对过期帧的处理量。
        for _ in 0..buffers.playback.capacity() {
            if self.frame.is_some() {
                break;
            }
            let Some(frame) = buffers.playback.pop() else {
                break;
            };
            // 仅接受非抑制状态下、纪元匹配且长度合法的帧
            if epoch.is_multiple_of(2)
                && frame.generation == epoch
                && frame.len > 0
                && frame.len <= BLOCK
            {
                self.frame = Some(frame);
                self.offset = 0;
            } else {
                buffers.queued.fetch_sub(frame.len as u32, Ordering::AcqRel);
            }
        }
        let Some(frame) = &self.frame else {
            return None;
        };
        // 取出当前偏移处的样本并推进
        let sample = frame.samples[self.offset];
        self.offset += 1;
        buffers.queued.fetch_sub(/*val*/ 1, Ordering::AcqRel);
        // 抑制状态下输出静音；非有限值也输出静音；否则钳制到 [-1, 1]
        if epoch % 2 == 1 || !sample.is_finite() {
            Some(0.0)
        } else {
            Some(sample.clamp(-1.0, 1.0))
        }
    }
}

#[cfg(test)]
#[path = "device_buffers_tests.rs"]
mod tests;