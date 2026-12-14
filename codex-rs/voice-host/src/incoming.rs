//! Takes incoming Opus RTP before the upstream track queue, preserving network arrival time.
//! Packet and byte permits follow owned data through the consumer, not merely through this queue.
//! Stale or saturated media is discarded so a slow worker can resume with fresh speaker audio.
//! 在上游轨道队列之前接管入站 Opus RTP，并保留网络到达时间。
//! 包与字节许可会随自有数据流经消费者，而不仅仅是流经本队列。
//! 过期或已饱和的媒体会被丢弃，使缓慢的 worker 能够以新鲜的扬声器音频恢复。

// 标准库：原子引用计数、原子布尔值、原子 u64、原子顺序、时长、时间戳
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

// RTC 拦截器相关类型与 sansio 协议、错误、序列化 trait
use rtc::interceptor::Interceptor;
use rtc::interceptor::NoopInterceptor;
use rtc::interceptor::Packet;
use rtc::interceptor::StreamInfo;
use rtc::interceptor::TaggedPacket;
use rtc::interceptor::interceptor;
use rtc::sansio;
use rtc::shared::error::Error;
use rtc::shared::marshal::Marshal;
use rtc::shared::marshal::MarshalSize;
// tokio 的信号量许可、信号量、mpsc 通道
use tokio::sync::OwnedSemaphorePermit;
use tokio::sync::Semaphore;
use tokio::sync::mpsc;

// 包数量上限
const PACKETS: usize = 64;
// 字节总量上限（2 MiB）
const BYTES: usize = 2 * 1024 * 1024;
// 单个包大小上限（64 KiB）
const PACKET_BYTES: usize = 64 * 1024;

/// 共享状态：纪元、失败标志、包与字节信号量。
struct State {
    epoch: AtomicU64,           // 音频纪元（奇数为抑制状态）
    failed: AtomicBool,         // 是否已失败
    packets: Arc<Semaphore>,    // 包数量许可
    bytes: Arc<Semaphore>,      // 字节数量许可
}

/// 已接收的 RTP 包：拥有数据、到达时间、纪元及包/字节许可。
pub(crate) struct ReceivedRtp {
    data: Vec<u8>,                        // 序列化后的 RTP 字节
    pub(crate) at: Instant,               // 网络到达时间
    epoch: u64,                           // 所属纪元
    _packet: OwnedSemaphorePermit,        // 持有的包许可
    _bytes: OwnedSemaphorePermit,         // 持有的字节许可
}

impl AsRef<[u8]> for ReceivedRtp {
    fn as_ref(&self) -> &[u8] {
        &self.data
    }
}

/// 入站接收端：从通道取出已接收的 RTP 包。
pub(crate) struct Incoming {
    state: Arc<State>,                     // 共享状态
    receiver: mpsc::Receiver<ReceivedRtp>, // 接收通道
}

/// 入站拦截器：在读取路径上校验并接纳 RTP 包。
#[derive(Interceptor)]
pub(crate) struct Ingress {
    #[next]
    next: NoopInterceptor,                 // 下一个拦截器（空操作）
    state: Arc<State>,                     // 共享状态
    sender: mpsc::Sender<ReceivedRtp>,     // 发送通道
    stream: Option<u32>,                   // 已锁定的 SSRC
}

impl Incoming {
    /// 创建一对入站接收端与入站拦截器。
    pub(crate) fn new() -> (Self, Ingress) {
        let state = Arc::new(State {
            epoch: AtomicU64::new(/*v*/ 1),           // 初始纪元为 1（奇数表示抑制）
            failed: AtomicBool::new(false),
            packets: Arc::new(Semaphore::new(/*permits*/ PACKETS)),
            bytes: Arc::new(Semaphore::new(/*permits*/ BYTES)),
        });
        let (sender, receiver) = mpsc::channel(/*buffer*/ PACKETS);
        (
            Self {
                state: state.clone(),
                receiver,
            },
            Ingress {
                next: NoopInterceptor::new(),
                state,
                sender,
                stream: None,
            },
        )
    }

    /// 设置/取消抑制；抑制状态与纪元奇偶性保持一致。
    pub(crate) fn set_suppressed(&self, suppressed: bool) -> Result<(), &'static str> {
        let epoch = self.state.epoch.load(Ordering::Acquire);
        // 若纪元奇偶性与期望的抑制状态不一致，则推进纪元
        if (epoch % 2 == 1) != suppressed {
            self.state.epoch.store(
                epoch.checked_add(1).ok_or("audio epoch exhausted")?,
                Ordering::Release,
            );
        }
        Ok(())
    }

    /// 取出下一个有效的 RTP 包；丢弃过期或旧纪元的包。
    pub(crate) fn take(&mut self) -> Result<Option<ReceivedRtp>, &'static str> {
        if self.state.failed.load(Ordering::Acquire) {
            return Err("incoming audio failed");
        }
        let epoch = self.state.epoch.load(Ordering::Acquire);
        // 最多检查 PACKETS 个包，避免无界循环
        for _ in 0..PACKETS {
            let Ok(packet) = self.receiver.try_recv() else {
                return Ok(None);
            };
            // 仅在非抑制状态（偶数纪元）且纪元匹配时接受
            if epoch.is_multiple_of(2) && packet.epoch == epoch {
                // 丢弃到达超过 1 秒的过期包
                if packet.at.elapsed() > Duration::from_secs(/*secs*/ 1) {
                    continue;
                }
                return Ok(Some(packet));
            }
        }
        Ok(None)
    }
}

#[interceptor]
impl Ingress {
    /// 读取路径：校验入站 RTP 包并接纳到队列中。
    #[overrides]
    fn handle_read(&mut self, message: TaggedPacket) -> Result<(), Self::Error> {
        // 只处理 RTP 消息
        let Packet::Rtp(packet) = message.message else {
            return Ok(());
        };
        let epoch = self.state.epoch.load(Ordering::Acquire);
        // 抑制状态或已失败时直接丢弃
        if epoch % 2 == 1 || self.state.failed.load(Ordering::Acquire) {
            return Ok(());
        }
        let size = packet.marshal_size();
        // 校验：大小不超限、载荷类型为 Opus、SSRC 一致（若已锁定）
        if size > PACKET_BYTES
            || packet.header.payload_type != crate::audio_track::OPUS_PAYLOAD_TYPE
            || self.stream.is_some_and(|ssrc| ssrc != packet.header.ssrc)
        {
            self.state.failed.store(true, Ordering::Release);
            return Ok(());
        }
        // 锁定 SSRC
        self.stream = Some(packet.header.ssrc);
        // 丢弃到达超过 1 秒的过期包
        if message.now.elapsed() > Duration::from_secs(/*secs*/ 1) {
            return Ok(());
        }
        // 尝试获取一个包许可；失败说明队列已满，丢弃该包
        let Ok(packet_permit) = self.state.packets.clone().try_acquire_owned() else {
            return Ok(());
        };
        // 尝试获取 size 个字节许可；失败说明字节预算不足，丢弃该包
        let Ok(bytes_permit) = self.state.bytes.clone().try_acquire_many_owned(size as u32) else {
            return Ok(());
        };
        // 序列化 RTP 包到独立缓冲区
        let mut data = vec![0; size];
        if packet.marshal_to(&mut data).ok() != Some(size) {
            self.state.failed.store(true, Ordering::Release);
            return Ok(());
        }
        // 尝试发送到通道（通道满则丢弃该包）
        let _ = self.sender.try_send(ReceivedRtp {
            data,
            at: message.now,
            epoch,
            _packet: packet_permit,
            _bytes: bytes_permit,
        });
        // Consume here: no second copy is retained by the upstream track-event queue.
        // 在此消费：上游轨道事件队列不会再保留第二份拷贝。
        Ok(())
    }
}

#[cfg(test)]
#[path = "incoming_tests.rs"]
mod tests;