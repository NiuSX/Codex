//! Bounded mono F32LE writes for the native sink, never called from a device callback.
//! Each writer belongs to one speaker epoch. Reset cancels it before locking the producer.
//! 面向原生 sink 的、有界的单声道 F32LE 写入，绝不在设备回调中调用。
//! 每个写入器属于一个扬声器纪元。重置会在锁定生产者之前先取消它。

// 引入缓冲区模块中的块大小、缓冲区与帧类型
use super::buffers::BLOCK;
use super::buffers::Buffers;
use super::buffers::Frame;
// 标准库：原子引用计数、互斥锁、中毒错误、原子顺序、时长、时间戳
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

// Leave room for the block crossing the two-period boundary. Splitting
// writes as callbacks free individual samples can exhaust queue slots.
// 为跨越两个周期边界的块预留空间。若像回调那样把写入拆成
// 逐个样本释放，可能会耗尽队列槽位。
pub(super) const LINUX_48K_LIMIT: u32 = 2 * super::LINUX_48K_PERIOD + BLOCK as u32 - 1;

/// 播放状态：由端口与写入器共享。
pub(super) struct PlaybackState {
    pub(super) producer: Mutex<()>,  // 生产者互斥锁，保证同一时刻只有一个写入者
    buffers: Arc<Buffers>,           // 共享缓冲区
    rate: u32,                       // 采样率
}

/// 播放端口：创建并持有播放状态的句柄，可派生写入器。
pub(super) struct PlaybackPort(pub(super) Arc<PlaybackState>);

/// 播放写入器：绑定到某个扬声器纪元，用于向缓冲区写入样本。
pub(crate) struct PlaybackWriter {
    state: Arc<PlaybackState>,  // 共享播放状态
    epoch: u64,                 // 该写入器所属的扬声器纪元
}

impl PlaybackPort {
    /// 创建新的播放端口。
    pub(super) fn new(buffers: Arc<Buffers>, rate: u32) -> Self {
        Self(Arc::new(PlaybackState {
            producer: Mutex::new(()),
            buffers,
            rate,
        }))
    }

    /// 派生一个写入器，绑定到当前扬声器纪元。
    pub(super) fn writer(&self) -> PlaybackWriter {
        PlaybackWriter {
            state: self.0.clone(),
            epoch: self.0.buffers.speaker.load(Ordering::Acquire),
        }
    }
}

impl PlaybackWriter {
    /// 若该写入器仍属于当前纪元，则将缓冲区标记为失败。
    pub(crate) fn fail_if_current(&self) {
        let buffers = &self.state.buffers;
        // 获取扬声器失败门（纪元切换时使用），避免与切换竞争
        let _transition = buffers
            .speaker_failure_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // 仅当写入器所属纪元仍是当前纪元时才标记失败
        if buffers.speaker.load(Ordering::Acquire) == self.epoch {
            buffers.failed.store(true, Ordering::Release);
        }
    }

    /// 返回该写入器使用的采样率。
    pub(crate) fn rate(&self) -> u32 {
        self.state.rate
    }

    /// 将一段 F32LE 字节写入播放缓冲区，返回实际接受的字节数。
    pub(crate) fn write(&self, bytes: &[u8]) -> Result<usize, &'static str> {
        // 校验：非空且长度为 4 的整数倍（每个 f32 占 4 字节）
        if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
            return Err("invalid speaker buffer");
        }
        // 构造帧：最多填满 BLOCK 个样本
        let mut frame = Frame {
            samples: [0.0; BLOCK],
            len: (bytes.len() / 4).min(BLOCK),
            at: Instant::now(),
            generation: self.epoch,
        };
        // 将字节解码为 f32 样本，并校验均为有限值
        for (sample, bytes) in frame.samples.iter_mut().zip(bytes.as_chunks().0) {
            *sample = f32::from_le_bytes(*bytes);
            if !sample.is_finite() {
                return Err("invalid speaker sample");
            }
        }
        // 获取生产者锁，保证写入串行化
        let _producer = self
            .state
            .producer
            .lock()
            .map_err(|_| "speaker writer failed")?;
        let buffers = &self.state.buffers;
        // 每秒允许的写入窗口数：Linux 下 10 个，其他平台 25 个
        let windows_per_second = if cfg!(target_os = "linux") { 10 } else { 25 };
        // 计算预算（可排队样本上限）与等待时间
        let (budget, wait_ms) = if cfg!(target_os = "linux") && self.state.rate == 48_000 {
            // Allow two periods when sub-period cycles delay the next callback.
            // 当子周期循环延迟下一次回调时，允许两个周期的量。
            (LINUX_48K_LIMIT, 2 * u64::from(super::LINUX_48K_PERIOD) / 48)
        } else {
            (self.state.rate / windows_per_second, 100)
        };
        let deadline = Instant::now() + Duration::from_millis(wait_ms);
        // 实际上限取预算与播放队列容量的较小者
        let limit = budget.min((BLOCK * buffers.playback.capacity()) as u32);
        loop {
            // 若纪元为奇数（已退役）、纪元已变化或缓冲区已失败，则取消写入
            if self.epoch % 2 == 1
                || buffers.speaker.load(Ordering::Acquire) != self.epoch
                || buffers.failed.load(Ordering::Acquire)
            {
                return Err("speaker writer cancelled");
            }
            // 若未超出上限且播放队列未满，则推入帧并返回写入字节数
            if buffers.queued.load(Ordering::Acquire) + frame.len as u32 <= limit
                && !buffers.playback.is_full()
            {
                let bytes = frame.len * 4;
                buffers
                    .push_playback(frame)
                    .map_err(|_| "speaker queue failed")?;
                return Ok(bytes);
            }
            // 超时后丢弃该块并报告成功，以保持有界队列与当前纪元
            if Instant::now() >= deadline {
                // The sink must consume this chunk to catch up with the device clock.
                // Dropping it keeps the bounded queue and current epoch intact.
                // sink 必须消费该块才能跟上设备时钟。
                // 丢弃它可保持有界队列与当前纪元不变。
                return Ok(frame.len * 4);
            }
            // 短暂挂起后重试
            std::thread::park_timeout(Duration::from_millis(/*millis*/ 1));
        }
    }
}

#[cfg(test)]
#[path = "playback_tests.rs"]
mod tests;