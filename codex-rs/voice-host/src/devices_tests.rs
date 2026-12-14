// 引入父模块（super）的全部内容
use super::*;
// 友好断言
use pretty_assertions::assert_eq;

// 测试：启动阶段输出需等待服务就绪，之后溢出时会丢弃参考
#[test]
fn startup_output_waits_for_service_and_later_overflow_discards_reference() {
    // 创建 48kHz 输入、384kHz 输出的缓冲区
    let buffers = Buffers::new(/*input_rate*/ 48_000, /*output_rate*/ 384_000);
    let mut state = OutputState::default();
    let mut output = [1.0_f32; BLOCK * 2];
    let start = Instant::now();
    // 在服务未就绪时，连续渲染超过队列容量次
    for _ in 0..QUEUE_CAPACITY + 1 {
        render_output(
            &mut output,
            /*channels*/ 2,
            /*rate*/ 384_000.0,
            start,
            &buffers,
            &mut state,
        );
        // 输出应始终为静音
        assert_eq!(output, [0.0; BLOCK * 2]);
    }
    // 服务未就绪时不应有任何参考入队，也不应失败
    assert!(buffers.rendered.is_empty());
    assert!(!buffers.failed.load(Ordering::Acquire));

    // 标记服务已就绪，再渲染一次
    buffers.serviced.store(true, Ordering::Release);
    render_output(
        &mut output,
        /*channels*/ 2,
        /*rate*/ 384_000.0,
        start,
        &buffers,
        &mut state,
    );
    // 此时应有一个参考入队，且其内容为静音
    let reference = buffers.rendered.pop().unwrap();
    assert_eq!(
        (
            reference.samples,
            reference.len,
            reference.at,
            reference.generation
        ),
        (
            [0.0; BLOCK],
            BLOCK,
            start,
            buffers.speaker.load(Ordering::Acquire)
        ),
    );
    // 启用扬声器后，填满队列
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ false).unwrap();
    for _ in 0..buffers.rendered.capacity() {
        render_output(
            &mut output,
            /*channels*/ 2,
            /*rate*/ 384_000.0,
            start,
            &buffers,
            &mut state,
        );
    }
    assert!(!buffers.failed.load(Ordering::Acquire));
    // 再渲染一次，队列已满，应丢弃参考但不会失败
    render_output(
        &mut output,
        /*channels*/ 2,
        /*rate*/ 384_000.0,
        start,
        &buffers,
        &mut state,
    );
    assert!(!buffers.failed.load(Ordering::Acquire));
    // 应记录“渲染被丢弃”标志，且状态仍可正常取出
    assert!(buffers.render_dropped.load(Ordering::Acquire));
    assert!(buffers.take_state().is_ok());
}

// 测试：回调配置应落在支持的范围内，并适配实际队列容量
#[test]
fn callback_configuration_fits_supported_range_and_actual_queue() {
    // 每个元组：(采样率, 最小帧, 最大帧, 非 Linux 帧数, Linux 帧数)
    for (rate, min, max, other_frames, linux_frames) in [
        (96_000, 0, u32::MAX, 960, 4_800),
        (96_000, 1, 16, 16, 16),
        (384_000, 1, 64, 64, 64),
        (8_000, 7_680, 8_192, 7_680, 7_680),
        (384_000, 1, 16, 16, 16),
        (96_000, 1, 15, 15, 15),
        (48_000, 1, 128, 128, 128),
        (48_000, 2_048, 16_384, 2_048, 3_840),
        (384_000, 6_016, 16_384, 6_016, 8_192),
    ] {
        // 按平台选择期望的帧数
        let frames = if cfg!(target_os = "linux") {
            linux_frames
        } else {
            other_frames
        };
        let supported = cpal::SupportedStreamConfig::new(
            /*channels*/ 2,
            rate,
            cpal::SupportedBufferSize::Range { min, max },
            cpal::SampleFormat::F32,
        );
        // 计算有界流配置，并校验其帧数符合预期
        let config = bounded_stream_config(&supported).unwrap();
        assert_eq!(
            config,
            cpal::StreamConfig {
                channels: 2,
                sample_rate: rate,
                buffer_size: cpal::BufferSize::Fixed(frames),
            }
        );
        // 将对应帧数按 BLOCK 切分推入采集与渲染队列，应全部成功
        let buffers = Buffers::new(rate, rate);
        for queue in [&buffers.capture, &buffers.rendered] {
            for offset in (0..frames as usize).step_by(BLOCK) {
                assert!(
                    queue
                        .push(Frame {
                            samples: [0.0; BLOCK],
                            len: (frames as usize - offset).min(BLOCK),
                            at: Instant::now(),
                            generation: 0,
                        })
                        .is_ok()
                );
            }
        }
    }
}

// 测试：PipeWire 图周期应支持采集与播放（仅 Linux）
#[test]
#[cfg(target_os = "linux")]
fn pipewire_graph_cycles_support_capture_and_playback() {
    // 构造 48kHz、1..16384 帧范围的受支持配置
    let supported = cpal::SupportedStreamConfig::new(
        /*channels*/ 2,
        /*sample_rate*/ 48_000,
        cpal::SupportedBufferSize::Range {
            min: 1,
            max: 16_384,
        },
        cpal::SampleFormat::F32,
    );
    // 取出有界配置中的固定周期大小
    let cpal::BufferSize::Fixed(period) = bounded_stream_config(&supported).unwrap().buffer_size
    else {
        panic!("callback size must be bounded");
    };
    // 创建处理器、帧打包器与缓冲区
    let mut processor =
        processing::Processor::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000).unwrap();
    let mut packer = FramePacker::default();
    let buffers = Arc::new(Buffers::new(
        /*input_rate*/ 48_000, /*output_rate*/ 48_000,
    ));
    let start = Instant::now();
    let mut available = 0;
    let mut packets = Vec::new();
    // Include previously working 4800- and 3600-frame cycles, a switch to 4096
    // with samples still unread, and 2048 frames resampled from 44.1 kHz.
    // 包含此前可用的 4800 与 3600 帧周期、仍有未读样本时切换到 4096、
    // 以及从 44.1kHz 重采样得到的 2048 帧。
    let mut elapsed_frames = 0;
    let resampled = (2_048_u32 * 48_000).div_ceil(44_100);
    let cycles = [
        (4_800, 4),
        (2_048, 15),
        (512, 5),
        (4_096, 15),
        (3_600, 16),
        (resampled, 12),
    ];
    // 按周期序列模拟回调
    for quantum in cycles
        .into_iter()
        .flat_map(|(q, n)| std::iter::repeat_n(q, n))
    {
        available += quantum;
        // 可用帧数不得超过两个周期，否则视为溢出
        assert!(available <= 2 * period, "overrun at {quantum} frames");
        elapsed_frames += quantum;
        let now = start + Duration::from_secs_f64(f64::from(elapsed_frames) / 48_000.0);
        // 只要可用帧数达到一个周期，就处理一个周期
        while available >= period {
            let captured = now - Duration::from_secs_f64(f64::from(available) / 48_000.0);
            packer.discard_capture_gap(captured, /*rate*/ 48_000.0);
            // 将一个周期按 BLOCK 切分推入采集队列
            for offset in (0..period as usize).step_by(BLOCK) {
                let frame = Frame {
                    samples: [0.25; BLOCK],
                    len: BLOCK.min(period as usize - offset),
                    at: captured + Duration::from_secs_f64(offset as f64 / 48_000.0),
                    generation: 2,
                };
                assert!(packer.push(frame, /*rate*/ 48_000.0, &buffers.capture));
            }
            available -= period;
            // 从采集队列取出帧并送入处理器编码
            while let Some(frame) = buffers.capture.pop() {
                packets.extend(processor.capture(&frame, || now).unwrap());
            }
        }
    }
    // 应产生足够多的 Opus 包
    assert!(packets.len() >= 90, "capture starved Opus");

    // Every fifteenth 4096-frame cycle needs two full periods from 20 ms packets.
    // 每十五个 4096 帧周期需要两个完整周期的 20ms 包。
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ false).unwrap();
    buffers.serviced.store(true, Ordering::Release);
    let port = PlaybackPort::new(buffers.clone(), /*rate*/ 48_000);
    let writer = port.writer();
    let burst = 2 * period as usize;
    let packet = 0.25_f32.to_le_bytes().repeat(960);
    let mut bytes = 0;
    // 写入两个周期的数据
    while bytes < burst * 4 {
        bytes += writer.write(&packet[bytes % packet.len()..]).unwrap();
    }
    let mut output = vec![0.0_f32; burst];
    // 渲染输出
    render_output(
        &mut output,
        /*channels*/ 1,
        /*rate*/ 48_000.0,
        Instant::now(),
        &buffers,
        &mut OutputState::default(),
    );
    // 输出应全为 0.25
    assert_eq!(output, vec![0.25; burst]);
}

// 测试：回调配置应适配动态队列，并考虑后续回调
#[test]
fn callback_configuration_fits_dynamic_queue_with_following_callbacks() {
    for min in [6_016, 8_192] {
        let supported = cpal::SupportedStreamConfig::new(
            /*channels*/ 1,
            384_000,
            cpal::SupportedBufferSize::Range { min, max: 16_384 },
            cpal::SampleFormat::F32,
        );
        let cpal::BufferSize::Fixed(frames) =
            bounded_stream_config(&supported).unwrap().buffer_size
        else {
            panic!("callback size must be bounded");
        };
        let buffers = Buffers::new(/*input_rate*/ 48_000, /*output_rate*/ 384_000);
        buffers.serviced.store(true, Ordering::Release);
        let mut output = OutputState::default();
        let start = Instant::now();
        // An existing partial block, a full callback, then 5 ms of 128-frame callbacks.
        // 一个已有的不完整块、一个完整回调，然后是 5ms 的 128 帧回调。
        for count in [BLOCK - 1, frames as usize].into_iter().chain([128; 15]) {
            render_output(
                &mut vec![0.0_f32; count],
                /*channels*/ 1,
                /*rate*/ 384_000.0,
                start,
                &buffers,
                &mut output,
            );
        }
        // 渲染队列长度应符合预期，且未超过容量
        assert_eq!(
            buffers.rendered.len(),
            (BLOCK - 1 + frames as usize + 15 * 128) / BLOCK,
        );
        assert!(buffers.rendered.len() < buffers.rendered.capacity());
        assert!(!buffers.failed.load(Ordering::Acquire));
    }
}

// 测试：不支持的缓冲区范围不应回退到默认配置
#[test]
fn unsupported_callback_ranges_do_not_fall_back_to_default() {
    for range in [
        cpal::SupportedBufferSize::Unknown,
        cpal::SupportedBufferSize::Range { min: 0, max: 0 },
        cpal::SupportedBufferSize::Range {
            min: 1_024,
            max: 512,
        },
        cpal::SupportedBufferSize::Range {
            min: 8_193,
            max: 16_384,
        },
    ] {
        let supported = cpal::SupportedStreamConfig::new(
            /*channels*/ 2,
            96_000,
            range,
            cpal::SampleFormat::F32,
        );
        // 这些范围均应被视为不受支持
        assert!(bounded_stream_config(&supported).is_err(), "{range:?}");
    }
}

// 测试：回调时序必须符合服务与过期限制
#[test]
fn callback_timing_must_fit_service_and_stale_limits() {
    for (rate, min, max) in [(8_000, 8_192, 8_192), (8_000, 7_704, 8_192)] {
        let supported = cpal::SupportedStreamConfig::new(
            /*channels*/ 2,
            rate,
            cpal::SupportedBufferSize::Range { min, max },
            cpal::SampleFormat::F32,
        );
        // 这些配置的时序过长，应被拒绝
        assert!(
            bounded_stream_config(&supported).is_err(),
            "rate={rate}, range={min}..={max}",
        );
    }
}

// 测试：回调对（输入+输出）必须符合处理截止时间
#[test]
fn callback_pair_must_fit_the_processing_deadline() {
    // (输入采样率, 输入帧数, 输出采样率, 输出帧数, 是否接受)
    for (input_rate, input_frames, output_rate, output_frames, accepted) in [
        (8_000, 7_680, 48_000, 480, false),
        (8_000, 2_000, 8_000, 2_000, false),
        (48_000, 480, 48_000, 480, true),
        (44_100, 441, 48_000, 480, true),
        (8_000, 1_600, 48_000, 480, true),
    ] {
        // 单个方向的配置本身应有效
        for (rate, frames) in [(input_rate, input_frames), (output_rate, output_frames)] {
            let supported = cpal::SupportedStreamConfig::new(
                /*channels*/ 1,
                rate,
                cpal::SupportedBufferSize::Range {
                    min: frames,
                    max: frames,
                },
                cpal::SampleFormat::F32,
            );
            assert!(bounded_stream_config(&supported).is_ok());
        }
        // 校验回调时序是否在接受范围内
        let processor = processing::Processor::new(input_rate, output_rate).unwrap();
        assert_eq!(
            processor
                .validate_callback_timing(input_frames, output_frames)
                .is_ok(),
            accepted,
            "input={input_rate}/{input_frames}, output={output_rate}/{output_frames}",
        );
    }
}

// 测试：极小的输出回调能打包参考，且不延迟渲染
#[test]
fn tiny_output_callbacks_pack_references_without_delaying_rendering() {
    let buffers = Buffers::new(/*input_rate*/ 48_000, /*output_rate*/ 384_000);
    buffers.serviced.store(true, Ordering::Release);
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ false).unwrap();
    let generation = buffers.speaker.load(Ordering::Acquire);
    let start = Instant::now();
    // 先推入 8 个完整的播放帧
    for _ in 0..8 {
        assert!(
            buffers
                .push_playback(Frame {
                    samples: [0.5; BLOCK],
                    len: BLOCK,
                    at: start,
                    generation,
                })
                .is_ok()
        );
    }
    // 用 32 个样本的小回调渲染 120 次
    let mut state = OutputState::default();
    for callback in 0..120 {
        let mut output = [0.0_f32; 32];
        render_output(
            &mut output,
            /*channels*/ 2,
            /*rate*/ 384_000.0,
            start + Duration::from_secs_f64((callback * 16) as f64 / 384_000.0),
            &buffers,
            &mut state,
        );
        // 输出应全为 0.5
        assert_eq!(output, [0.5; 32]);
    }
    // 记录麦克风峰值
    for sample in [-0.75, 0.25] {
        record_peak(&buffers.microphone_peak, sample);
    }
    // 取出的音频状态应反映峰值
    assert_eq!(
        buffers.take_state().unwrap(),
        codex_realtime_webrtc::AudioState {
            microphone_peak: 49151,
            speaker_peak: 32767,
        }
    );
    // 再次取出应重置为默认
    assert_eq!(buffers.take_state().unwrap(), Default::default());
    // 记录超出范围的峰值，应被截断为 u16::MAX
    record_peak(&buffers.microphone_peak, /*sample*/ 1.5);
    assert_eq!(
        buffers.take_state().unwrap(),
        codex_realtime_webrtc::AudioState {
            microphone_peak: u16::MAX,
            speaker_peak: 0,
        }
    );
    // 渲染队列中应仍有 7 个未消费的块
    assert_eq!(buffers.rendered.len(), 7);
    assert!(!buffers.failed.load(Ordering::Acquire));
}

// 测试：在有界服务暂停期间，渲染队列应保留高采样率回调
#[test]
fn rendered_queue_retains_high_rate_callbacks_during_bounded_service_pause() {
    let buffers = Buffers::new(/*input_rate*/ 48_000, /*output_rate*/ 384_000);
    buffers.serviced.store(true, Ordering::Release);
    let mut state = OutputState::default();
    let start = Instant::now();
    // 63% 秒的样本数
    let samples = 384_000 * 63 / 100;
    // 以 17 个样本为步长渲染
    for offset in (0..samples).step_by(17) {
        let mut output = [1.0_f32; 34];
        let len = (samples - offset).min(17) * 2;
        render_output(
            &mut output[..len],
            /*channels*/ 2,
            /*rate*/ 384_000.0,
            start + Duration::from_secs_f64(offset as f64 / 384_000.0),
            &buffers,
            &mut state,
        );
        // 输出应为静音
        assert_eq!(&output[..len], &[0.0; 34][..len]);
        assert!(!buffers.failed.load(Ordering::Acquire));
    }
    // 渲染队列应完整保留所有块
    assert_eq!(buffers.rendered.len(), samples / BLOCK);
}

// 测试：抑制状态下参考队列满时不应失败
#[test]
fn suppressed_output_does_not_fail_when_reference_queue_is_full() {
    let buffers = Buffers::new(/*input_rate*/ 48_000, /*output_rate*/ 384_000);
    buffers.serviced.store(true, Ordering::Release);
    let mut state = OutputState::default();
    let mut output = [1.0_f32; BLOCK];
    // 在抑制状态下渲染超过队列容量 3 倍次
    for _ in 0..buffers.rendered.capacity() * 3 {
        render_output(
            &mut output,
            /*channels*/ 1,
            /*rate*/ 384_000.0,
            Instant::now(),
            &buffers,
            &mut state,
        );
        // 输出应为静音
        assert_eq!(output, [0.0; BLOCK]);
    }
    // 队列应被填满但未失败
    assert_eq!(buffers.rendered.len(), buffers.rendered.capacity());
    assert!(!buffers.failed.load(Ordering::Acquire));
    // 取消抑制后再渲染，应丢弃参考但不失败
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ false).unwrap();
    render_output(
        &mut output,
        /*channels*/ 1,
        /*rate*/ 384_000.0,
        Instant::now(),
        &buffers,
        &mut state,
    );
    assert!(!buffers.failed.load(Ordering::Acquire));
    assert!(buffers.render_dropped.load(Ordering::Acquire));
}

// 测试：Xrun 可恢复，但设备失败不会被清除
#[test]
fn stream_xruns_recover_without_clearing_device_failure() {
    let buffers = Buffers::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000);
    // Xrun 不应导致失败
    handle_stream_error(&buffers, cpal::ErrorKind::Xrun.into());
    assert!(!buffers.failed.load(Ordering::Acquire));
    // 设备不可用应导致失败
    handle_stream_error(&buffers, cpal::ErrorKind::DeviceNotAvailable.into());
    assert!(buffers.failed.load(Ordering::Acquire));
    // 之后的 Xrun 不应清除失败状态
    handle_stream_error(&buffers, cpal::ErrorKind::Xrun.into());
    assert!(buffers.failed.load(Ordering::Acquire));
}

// 测试：按名称启动时会跳过发现列表中遗漏的同名设备
#[test]
fn named_startup_skips_same_name_devices_omitted_from_discovery() {
    let name = "USB interface";
    // 构造指定声道数的受支持配置
    let supported = |channels| {
        cpal::SupportedStreamConfig::new(
            channels,
            /*sample_rate*/ 48_000,
            cpal::SupportedBufferSize::Range { min: 1, max: 4_096 },
            cpal::SampleFormat::F32,
        )
    };
    // A missing default configuration and a configuration outside our bounds
    // must not shadow the later selectable endpoint with the same name.
    // 缺失的默认配置以及超出我们边界的配置，
    // 都不能遮蔽后面同名的可选端点。
    let descriptions = [None, Some(supported(64)), Some(supported(2))];
    let candidates = || {
        eligible_devices(0..descriptions.len(), |index| {
            descriptions[*index].map(|config| (name.into(), config))
        })
    };
    // 只有索引 2（2 声道）符合条件
    assert_eq!(
        candidates().collect::<Vec<_>>(),
        vec![(2, name.to_string(), 2)]
    );
    // 按名称查找应返回索引 2 的候选
    assert_eq!(
        candidates().find(|(_, candidate, _)| candidate == name),
        Some((2, name.to_string(), 2))
    );
    // 不存在的名称应找不到
    assert_eq!(
        candidates().find(|(_, candidate, _)| candidate == "Unavailable"),
        None
    );
}