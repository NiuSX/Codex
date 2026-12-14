//! Verify that sink backpressure preserves PCM and native flushes cancel speaker writes.
//! 验证 sink 背压能保留 PCM 数据，且原生 flush 能取消扬声器写入。

// 引入父模块（super）的全部内容
use super::*;
// 引入缓冲区、播放器、播放端口等类型
use crate::devices::buffers::Buffers;
use crate::devices::buffers::Playback;
use crate::devices::playback::PlaybackPort;
// 友好断言
use pretty_assertions::assert_eq;
// 标准库：原子引用计数、原子顺序、时长、时间戳
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

// 测试：已排队的音频能在暂停后存活，不会被下一缓冲区的静音覆盖
#[test]
fn queued_audio_survives_a_pause_before_the_next_buffer() {
    gst::init().unwrap();
    // 创建 48kHz 缓冲区并启用扬声器
    let buffers = Arc::new(Buffers::new(
        /*input_rate*/ 48_000, /*output_rate*/ 48_000,
    ));
    buffers.set_speaker_disabled(/*disabled*/ false).unwrap();
    let port = PlaybackPort::new(buffers.clone(), /*rate*/ 48_000);
    // 创建实时 AppSrc，输出 F32LE 单声道 48kHz
    let source = gstreamer_app::AppSrc::builder()
        .is_live(true)
        .format(gst::Format::Time)
        .caps(
            &gst::Caps::builder("audio/x-raw")
                .field("format", "F32LE")
                .field("layout", "interleaved")
                .field("channels", 1i32)
                .field("rate", 48_000i32)
                .build(),
        )
        .build();
    // 创建 sink 与管道，并连接 source -> sink
    let sink = Sink::new(port.writer());
    let pipeline = gst::Pipeline::new();
    pipeline
        .add_many([source.upcast_ref::<gst::Element>(), sink.upcast_ref()])
        .unwrap();
    source.link(&sink).unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    // 推入第一块 960 个 0.25 样本
    let first_samples = 960;
    source
        .push_buffer(gst::Buffer::from_slice(
            0.25_f32.to_le_bytes().repeat(first_samples),
        ))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(/*secs*/ 3);
    // 等待第一块样本被排队
    while buffers.queued.load(Ordering::Acquire) < first_samples as u32 && Instant::now() < deadline
    {
        std::thread::park_timeout(Duration::from_millis(/*millis*/ 1));
    }
    // Leave room for both buffers so a slow test runner cannot trigger the
    // writer's bounded-wait timeout. An independent output ring must not
    // snapshot silence over the next buffer's samples during the pause.
    // 为两个缓冲区留出空间，避免慢速测试运行器触发写入器的有界等待超时。
    // 独立的输出环在暂停期间不得把静音快照覆盖到下一缓冲区的样本上。
    std::thread::sleep(Duration::from_millis(/*millis*/ 20));
    // 推入第二块 960 个 0.5 样本
    source
        .push_buffer(gst::Buffer::from_slice(0.5_f32.to_le_bytes().repeat(960)))
        .unwrap();
    std::thread::sleep(Duration::from_millis(/*millis*/ 20));
    // 通过播放器消费样本
    let mut playback = Playback::default();
    let mut actual = Vec::new();
    while actual.len() < first_samples + 960 && Instant::now() < deadline {
        for _ in 0..480 {
            if let Some(sample) = playback.next(&buffers) {
                actual.push(sample);
            }
        }
        std::thread::park_timeout(Duration::from_millis(/*millis*/ 1));
    }
    // 关闭扬声器与管道
    buffers.set_speaker_disabled(/*disabled*/ true).unwrap();
    pipeline.set_state(gst::State::Null).unwrap();
    // 期望样本为前 960 个 0.25 后接 960 个 0.5
    let expected: Vec<_> = std::iter::repeat_n(0.25, first_samples)
        .chain(std::iter::repeat_n(0.5, 960))
        .collect();
    // 实际输出应与期望完全一致，且未失败
    assert_eq!(actual, expected);
    assert!(!buffers.failed.load(Ordering::Acquire));
}

// 测试：意外的 flush 事件会取消被阻塞的扬声器写入
#[test]
fn unexpected_flush_cancels_a_blocked_speaker_write() {
    gst::init().unwrap();
    // 创建 48kHz 缓冲区并启用扬声器
    let buffers = Arc::new(Buffers::new(
        /*input_rate*/ 48_000, /*output_rate*/ 48_000,
    ));
    buffers.set_speaker_disabled(/*disabled*/ false).unwrap();
    let port = PlaybackPort::new(buffers.clone(), /*rate*/ 48_000);
    let sink = Sink::new(port.writer());
    sink.set_state(gst::State::Playing).unwrap();
    // 计算队列可容纳的样本数（Linux 使用专用上限）
    let capacity = if cfg!(target_os = "linux") {
        crate::devices::playback::LINUX_48K_LIMIT as usize
    } else {
        1_920
    };
    // 一次性写入填满队列
    sink.imp()
        .render(&gst::Buffer::from_slice(vec![0u8; capacity * 4]))
        .unwrap();
    // 在另一线程中尝试再写入一个样本，应被阻塞
    let blocked_sink = sink.clone();
    let blocked = std::thread::spawn(move || {
        blocked_sink
            .imp()
            .render(&gst::Buffer::from_slice([0u8; 4]))
    });
    // The writer holds this lock while waiting for space in the full queue.
    // 写入器在等待已满队列腾出空间期间会持有该锁。
    let deadline = Instant::now() + Duration::from_secs(/*secs*/ 1);
    // 等待写入器确实持有生产者锁（即已阻塞）
    while !matches!(
        port.0.producer.try_lock(),
        Err(std::sync::TryLockError::WouldBlock)
    ) {
        assert!(Instant::now() < deadline, "speaker write did not block");
        std::thread::yield_now();
    }
    // 向 sink 的 sink pad 发送 FlushStart 事件
    assert!(
        sink.static_pad("sink")
            .unwrap()
            .send_event(gst::event::FlushStart::new())
    );
    // 被阻塞的写入应返回错误
    let result = blocked.join().unwrap();
    sink.set_state(gst::State::Null).unwrap();
    assert_eq!(result, Err(gst::FlowError::Error));
    // flush 取消写入后，缓冲区应被标记为失败
    assert!(buffers.failed.load(Ordering::Acquire));
}