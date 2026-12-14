// 引入父模块（super）的全部内容
use super::*;
// 友好断言
use pretty_assertions::assert_eq;

// 测试：取消静音会拒绝积压数据，直到采集追上后续回调
#[test]
fn unmute_rejects_backlog_until_capture_reaches_the_following_callback() {
    let mut boundary = CaptureBoundary::default();
    // Times are offsets in the same device clock. The first callback's timestamp
    // can precede unmute, so even capture after that timestamp must be rejected.
    // 时间都是同一设备时钟下的偏移。首个回调的时间戳可能早于取消静音，
    // 因此即使时间戳晚于它的采集也必须被拒绝。
    // 每项：(纪元, 回调时间ms, 采集时间ms, 是否接受)
    for (generation, callback, capture, expected) in [
        (1, 20, 10, false), // muted
        (2, 21, 15, false), // first observed unmute
        (2, 25, 22, false), // next callback establishes cutoff 25
        (2, 26, 24, false), // another old/crossing buffer
        (2, 27, 25, true),
        (2, 28, 26, true),  // same generation must not move the cutoff
        (2, 29, 25, false), // backwards device capture is a discontinuity
        (2, 30, 26, true),  // forward capture can resume without moving the cutoff
        (4, 30, 29, false), // mute/unmute happened without a callback
        (4, 34, 31, false),
        (4, 35, 33, false),
        (4, 36, 34, true),
        (5, 37, 35, false), // observed mute
        (6, 38, 36, false),
        (6, 40, 40, true),
        (6, 101, 100, true),
        (6, 102, 90, false),
        (6, 103, 95, false), // rejection must not lower the last accepted timestamp
        (6, 104, 101, true),
    ] {
        assert_eq!(
            boundary.accepts(
                generation,
                Duration::from_millis(callback),
                Duration::from_millis(capture),
            ),
            expected,
            "generation={generation}, callback={callback}, capture={capture}",
        );
    }
}

// 测试：抑制会丢弃上一纪元的半包与已排队数据
#[test]
fn suppression_discards_partial_and_queued_previous_generations() {
    let buffers = Buffers::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000);
    let mut playback = Playback::default();
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ false).unwrap();
    let generation = buffers.speaker.load(Ordering::Acquire);
    // 推入两个完整的播放帧
    for _ in 0..2 {
        assert!(
            buffers
                .push_playback(Frame {
                    samples: [0.5; BLOCK],
                    len: BLOCK,
                    at: Instant::now(),
                    generation
                })
                .is_ok()
        );
    }
    // 取出的第一个样本应为 0.5
    assert_eq!(playback.next(&buffers).unwrap_or(0.0), 0.5);
    // 开启抑制后，取出的样本应为静音
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ true).unwrap();
    assert_eq!(playback.next(&buffers).unwrap_or(0.0), 0.0);
    // 取消抑制后，旧纪元的剩余数据仍应被丢弃，取到静音
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ false).unwrap();
    assert_eq!(playback.next(&buffers).unwrap_or(0.0), 0.0);
    // 播放队列应被清空
    assert!(buffers.playback.is_empty());
}

// 测试：输出样本有限且有界，欠载时输出静音
#[test]
fn output_is_finite_and_bounded_and_underflow_is_silence() {
    let buffers = Buffers::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000);
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ false).unwrap();
    let generation = buffers.speaker.load(Ordering::Acquire);
    // 构造包含 NaN、Infinity、-2.0、2.0 的帧
    let mut samples = [0.0; BLOCK];
    samples[..4].copy_from_slice(&[f32::NAN, f32::INFINITY, -2.0, 2.0]);
    assert!(
        buffers
            .push_playback(Frame {
                samples,
                len: 4,
                at: Instant::now(),
                generation
            })
            .is_ok()
    );
    // 取 5 个样本：NaN/Inf → 0，-2.0 → -1.0，2.0 → 1.0，超出长度 → 0
    let mut playback = Playback::default();
    let output: Vec<_> = (0..5)
        .map(|_| playback.next(&buffers).unwrap_or(0.0))
        .collect();
    assert_eq!(output, [0.0, 0.0, -1.0, 1.0, 0.0]);
}

// 测试：重复的控制不改变纪元，但状态切换会使采集失效
#[test]
fn repeated_controls_preserve_epoch_but_transitions_invalidate_capture() {
    let buffers = Buffers::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000);
    Buffers::set_disabled(&buffers.microphone, /*disabled*/ false).unwrap();
    let first = buffers.microphone.load(Ordering::Acquire);
    // 重复设置相同状态，纪元不变
    Buffers::set_disabled(&buffers.microphone, /*disabled*/ false).unwrap();
    assert_eq!(buffers.microphone.load(Ordering::Acquire), first);
    // 经过一次切换（禁用再启用），纪元应变化
    Buffers::set_disabled(&buffers.microphone, /*disabled*/ true).unwrap();
    Buffers::set_disabled(&buffers.microphone, /*disabled*/ false).unwrap();
    assert_ne!(buffers.microphone.load(Ordering::Acquire), first);
}

// 测试：极小回调共享槽位，并保留最早的时戳
#[test]
fn tiny_callbacks_share_slots_and_preserve_the_oldest_timestamp() {
    let buffers = Buffers::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000);
    let start = Instant::now();
    // 对采集与渲染两个队列分别测试
    for queue in [&buffers.capture, &buffers.rendered] {
        let mut packer = FramePacker::default();
        // Five milliseconds at 384 kHz arrives as 120 sixteen-frame callbacks.
        // 384kHz 下的 5 毫秒会以 120 个 16 帧的回调到达。
        for callback in 0..120 {
            assert!(packer.push(
                Frame {
                    samples: [callback as f32; BLOCK],
                    len: 16,
                    at: start + Duration::from_secs_f64((callback * 16) as f64 / 384_000.0),
                    generation: 2,
                },
                /*rate*/ 384_000.0,
                queue,
            ));
        }
        // 应打包成 7 个完整块
        assert_eq!(queue.len(), 7);
        for block in 0..7 {
            let frame = queue.pop().unwrap();
            // 校验样本内容、长度、时戳与纪元
            assert_eq!(
                (frame.samples, frame.len, frame.at, frame.generation),
                (
                    std::array::from_fn(|sample| (block * 16 + sample / 16) as f32),
                    BLOCK,
                    start + Duration::from_secs_f64((block * BLOCK) as f64 / 384_000.0),
                    2,
                ),
            );
        }
    }
}

// 测试：打包在纪元切换与采集拒绝时丢弃半包音频
#[test]
fn packing_drops_partial_audio_on_generation_changes_and_capture_rejection() {
    let queue = ArrayQueue::new(QUEUE_CAPACITY);
    let mut packer = FramePacker::default();
    let start = Instant::now();
    // 依次推入：纪元 2 的半块、纪元 4 的两个半块
    for (generation, sample) in [(2, 0.1), (4, 0.2), (4, 0.3)] {
        assert!(packer.push(
            Frame {
                samples: [sample; BLOCK],
                len: BLOCK / 2,
                at: start,
                generation,
            },
            /*rate*/ 48_000.0,
            &queue,
        ));
    }
    // 纪元 2 的半块应被丢弃，纪元 4 的两个半块合并为一个完整块
    let frame = queue.pop().unwrap();
    assert_eq!(
        (frame.samples, frame.len, frame.at, frame.generation),
        (
            std::array::from_fn(|i| if i < BLOCK / 2 { 0.2 } else { 0.3 }),
            BLOCK,
            start,
            4
        ),
    );
    // 继续推入半块后立即重置，应丢弃半包
    for sample in [0.4, 0.5] {
        assert!(packer.push(
            Frame {
                samples: [sample; BLOCK],
                len: BLOCK / 2,
                at: start,
                generation: 4
            },
            /*rate*/ 48_000.0,
            &queue,
        ));
        packer.reset();
    }
    // 队列应为空
    assert!(queue.is_empty());
}

// 测试：在不均匀回调下，打包会保留余数部分的时间戳
#[test]
fn packing_preserves_a_remainder_timestamp_across_uneven_callbacks() {
    let queue = ArrayQueue::new(QUEUE_CAPACITY);
    let mut packer = FramePacker::default();
    let start = Instant::now();
    let second = start + Duration::from_millis(10);
    // 推入长度为 100、200、212 的三帧
    for (len, sample, at) in [(100, 0.1, start), (200, 0.2, second), (212, 0.3, second)] {
        assert!(packer.push(
            Frame {
                samples: [sample; BLOCK],
                len,
                at,
                generation: 2
            },
            /*rate*/ 48_000.0,
            &queue,
        ));
    }
    // 第一块由 100 个 0.1 与 256 个 0.2 组成（起始于 start）
    let first = queue.pop().unwrap();
    // 余数块由 44 个 0.2 与其余 0.3 组成，时间戳为 second + 156 样本
    let remainder = queue.pop().unwrap();
    assert_eq!(
        (first.samples, first.at, remainder.samples, remainder.at),
        (
            std::array::from_fn(|i| if i < 100 { 0.1 } else { 0.2 }),
            start,
            std::array::from_fn(|i| if i < 44 { 0.2 } else { 0.3 }),
            second + Duration::from_secs_f64(156.0 / 48_000.0),
        ),
    );
    // 队列应为空
    assert!(queue.is_empty());
}

// 测试：在有界服务暂停期间，采集队列应保留高采样率音频
#[test]
fn capture_queue_retains_high_rate_audio_during_bounded_service_pause() {
    let buffers = Buffers::new(/*input_rate*/ 384_000, /*output_rate*/ 48_000);
    let mut packer = FramePacker::default();
    let start = Instant::now();
    // 630 ms covers a pending batch's 500 ms deadline, an in-flight 100 ms
    // send and callback/service margins. Consumption is deliberately paused.
    // 630ms 覆盖待处理批次的 500ms 截止时间、在途 100ms 发送以及回调/服务余量。
    // 此处故意暂停消费。
    let samples = 384_000 * 63 / 100;
    // 以 17 个样本为步长推入
    for offset in (0..samples).step_by(17) {
        assert!(packer.push(
            Frame {
                samples: [0.25; BLOCK],
                len: (samples - offset).min(17),
                at: start + Duration::from_secs_f64(offset as f64 / 384_000.0),
                generation: 2,
            },
            /*rate*/ 384_000.0,
            &buffers.capture,
        ));
    }
    // 采集队列应完整保留所有块
    assert_eq!(buffers.capture.len(), samples / BLOCK);
    // Enlarging the queue must not turn overflow into unbounded accumulation.
    // 扩大队列不能把溢出变成无界累积。
    for _ in buffers.capture.len()..=buffers.capture.capacity() {
        let available = buffers.capture.len() < buffers.capture.capacity();
        // 队列满后 push 应返回 false
        assert_eq!(
            packer.push(
                Frame {
                    samples: [0.25; BLOCK],
                    len: BLOCK,
                    at: start,
                    generation: 2,
                },
                /*rate*/ 384_000.0,
                &buffers.capture,
            ),
            available,
        );
    }
}