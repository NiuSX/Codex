// 引入父模块（super）的全部内容
use super::*;
// 友好断言
use pretty_assertions::assert_eq;

// 测试：渲染参考信号会影响解码后的回声采集（即 AEC 生效）
#[test]
fn rendered_reference_changes_decoded_echo_capture() {
    // 创建两个处理器（一个用于参考/处理，一个用于对照）
    let mut processors = [
        Processor::new(/*input_rate*/ 48_000, /*output_rate*/ 44_100).unwrap(),
        Processor::new(/*input_rate*/ 48_000, /*output_rate*/ 44_100).unwrap(),
    ];
    for processor in &mut processors {
        // Isolate echo cancellation from independent noise/gain adaptation.
        // 仅启用回声消除，隔离噪声抑制/增益自适应等其他因素。
        processor.apm.apply_config(sonora::Config {
            echo_canceller: Some(EchoCanceller::default()),
            ..Default::default()
        });
    }
    let start = Instant::now();
    // 测试信号：三个正弦波叠加后的低幅度信号
    let signal = |seconds: f32| {
        [311.0, 719.0, 1_423.0]
            .into_iter()
            .map(|frequency| (std::f32::consts::TAU * frequency * seconds).sin() * 0.1)
            .sum::<f32>()
    };
    // 保存两个处理器产生的编码包
    let mut packets = [Vec::new(), Vec::new()];
    // Two seconds of deterministic samples allow AEC startup, without sleeping.
    // 两秒的确定性样本足以让 AEC 启动，无需实际睡眠。
    for block in 0..200 {
        // 先向两个处理器渲染参考帧（每块 441 个样本，按 44.1kHz 计算时间）
        for offset in [0, 256] {
            let mut frame = Frame {
                samples: [0.0; 256],
                len: 256.min(441 - offset),
                at: start - Duration::from_secs(/*secs*/ 10)
                    + Duration::from_secs_f64((block * 441 + offset) as f64 / 44_100.0),
                generation: 0,
            };
            for (index, sample) in frame.samples[..frame.len].iter_mut().enumerate() {
                *sample = signal((block * 441 + offset + index) as f32 / 44_100.0);
            }
            processors[0].render(&frame).unwrap();
        }
        // Keep delay metadata identical: only consuming reference samples may
        // explain the difference in the decoded capture signal.
        // 保持两个处理器的延迟元数据一致：只有是否消耗参考样本才能解释
        // 解码采集信号上的差异。
        processors[1].render_delay = processors[0].render_delay;
        // 再向两个处理器送入采集帧（每块 480 个样本，按 48kHz 计算时间）
        for offset in [0, 256] {
            let mut frame = Frame {
                samples: [0.0; 256],
                len: 256.min(480 - offset),
                at: start + Duration::from_secs_f64((block * 480 + offset) as f64 / 48_000.0),
                generation: 2,
            };
            for (index, sample) in frame.samples[..frame.len].iter_mut().enumerate() {
                *sample = signal((block * 480 + offset + index) as f32 / 48_000.0 - 0.05);
            }
            // 两个处理器各自对采集帧进行处理，并收集产生的编码包
            for (processor, packets) in processors.iter_mut().zip(&mut packets) {
                packets.extend(processor.capture(&frame, || frame.at).unwrap());
            }
        }
    }
    // 用 Opus 解码器把两个处理器的编码包解码为样本序列
    let decoded = packets.map(|packets| {
        let mut decoder = opus::Decoder::new(/*sample_rate*/ 48_000, opus::Channels::Mono).unwrap();
        let mut decoded = Vec::new();
        for packet in packets {
            let mut samples = [0.0; 960];
            assert_eq!(
                decoder
                    .decode_float(&packet.data, &mut samples, /*fec*/ false)
                    .unwrap(),
                960
            );
            assert!(samples.iter().all(|sample| sample.is_finite()));
            decoded.extend(samples);
        }
        decoded
    });
    // 两个解码结果长度应一致，且都超过 1 秒
    assert_eq!(decoded[0].len(), decoded[1].len());
    assert!(decoded[0].len() > 48_000);
    // 计算第 1 秒之后的能量（跳过 AEC 启动阶段）
    let energy = decoded.map(|samples| {
        samples[48_000..]
            .iter()
            .map(|sample| sample * sample)
            .sum::<f32>()
    });
    // 对照组的能量应显著大于 1.0（说明确实包含回声信号）
    assert!(
        energy[1] > 1.0,
        "control capture must contain the echo signal"
    );
    // 处理组的能量应小于对照组的 50%（说明回声被消除）
    assert!(
        energy[0] < energy[1] * 0.5,
        "reference/control echo energy: {energy:?}"
    );
}

// 测试：真实编码器能产生 20 毫秒的 Opus 包
#[test]
fn real_encoder_produces_twenty_millisecond_opus_packets() {
    for rate in [44_100, 48_000] {
        let mut processor = Processor::new(rate, /*output_rate*/ 48_000).unwrap();
        let mut packets = Vec::new();
        let start = Instant::now();
        for block in 0..40 {
            let mut frame = Frame {
                samples: [0.0; 256],
                len: 256,
                // Synthetic samples are contiguous even when the test thread is descheduled.
                // 即使测试线程被调度出去，合成样本在时间上仍然是连续的。
                at: start + Duration::from_secs_f64(f64::from(block * 256) / f64::from(rate)),
                generation: 2,
            };
            // 生成 440Hz 正弦波
            for (index, sample) in frame.samples.iter_mut().enumerate() {
                *sample = (std::f32::consts::TAU * 440.0 * (block as usize * 256 + index) as f32
                    / rate as f32)
                    .sin()
                    * 0.1;
            }
            packets.extend(processor.capture(&frame, || frame.at).unwrap());
        }
        assert!(!packets.is_empty());
        // 解码所有包并累计能量
        let mut decoder = opus::Decoder::new(/*sample_rate*/ 48_000, opus::Channels::Mono).unwrap();
        let mut energy = 0.0_f32;
        for packet in packets {
            let mut output = [0.0; 960];
            assert_eq!(
                decoder
                    .decode_float(&packet.data, &mut output, /*fec*/ false)
                    .unwrap(),
                960
            );
            assert!(output.iter().all(|sample| sample.is_finite()));
            energy += output.iter().map(|sample| sample * sample).sum::<f32>();
        }
        // 解码后的信号应具有可感知的能量
        assert!(
            energy > 0.01,
            "decoded capture must contain signal at {rate} Hz"
        );
    }
}

// 测试：取消静音后的重置会拒绝迟到的静音前音频与不完整历史
#[test]
fn unmute_reset_rejects_delayed_pre_unmute_audio_and_partial_history() {
    let mut processor = Processor::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000).unwrap();
    let frame = Frame {
        samples: [0.25; 256],
        len: 256,
        at: Instant::now(),
        generation: 2,
    };
    // 首次采集不应产生任何包
    assert!(processor.capture(&frame, || frame.at).unwrap().is_empty());
    // 使用超前的时间戳反复采集，应报告“处理落后”
    assert_eq!(
        (0..10).find_map(|_| processor
            .capture(&frame, || frame.at + Duration::from_secs(1))
            .err()),
        Some("voice processing fell behind")
    );
    // 重置后，后续采集不应再产生包
    processor.reset().unwrap();
    for _ in 0..10 {
        assert!(processor.capture(&frame, || frame.at).unwrap().is_empty());
    }
    // 内部缓冲应被清空
    assert!(processor.pending.is_empty());
    assert!(processor.capture.input.is_empty());
    assert!(processor.capture.output.is_empty());
}

// 测试：扬声器采样率变化会丢弃旧参考信号，但保留采集历史
#[test]
fn speaker_rate_change_discards_old_reference_but_keeps_capture_history() {
    for rate in [48_000, 24_000, 44_100] {
        let mut processor = Processor::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000).unwrap();
        // 对照组：直接用新采样率新建的处理器
        let mut fresh = Processor::new(/*input_rate*/ 48_000, rate).unwrap();
        let start = Instant::now();
        let mut frame = Frame {
            samples: [0.75; 256],
            len: 256,
            at: start,
            generation: 2,
        };
        // 预先向处理器注入一些参考信号、采集输入与待处理数据
        processor.render.push(&frame).unwrap();
        processor.render.output.push_back(0.75);
        processor.capture.input.extend([0.25; 256]);
        processor.pending.extend([0.25; 480]);
        processor.render_delay = 123;
        // 切换渲染采样率
        processor.set_render_rate(rate).unwrap();
        // 采集历史应保留，但延迟元数据被重置
        assert_eq!(processor.capture.input, VecDeque::from(vec![0.25; 256]));
        assert_eq!(processor.pending, vec![0.25; 480]);
        assert_eq!(processor.render_delay, 0);

        frame.samples.fill(0.0);
        let mut actual = Vec::new();
        let mut expected = Vec::new();
        // 继续渲染若干帧，比较处理器的输出与新建对照处理器的输出
        for index in 0..5 {
            frame.at = start + Duration::from_secs_f64(index as f64 * 256.0 / f64::from(rate));
            processor.render.push(&frame).unwrap();
            fresh.render.push(&frame).unwrap();
            actual.extend(std::iter::from_fn(|| processor.render.next()));
            expected.extend(std::iter::from_fn(|| fresh.render.next()));
        }
        assert!(!actual.is_empty());
        // 丢弃旧参考信号后，处理器行为应与新建处理器一致
        assert_eq!(actual, expected);
    }
}

// 测试：采集间隙会丢弃旧的半包，并保留取消静音的截止时间
#[test]
fn capture_gap_discards_old_partial_packet_and_preserves_unmute_cutoff() {
    let mut processor = Processor::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000).unwrap();
    let mut fresh = Processor::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000).unwrap();
    let cutoff = processor.cutoff;
    let start = Instant::now();
    let mut frame = Frame {
        samples: [0.25; 256],
        len: 240,
        at: start,
        generation: 2,
    };
    // 连续送入若干短帧，不应产生任何包
    for index in 0..5 {
        frame.at = start + Duration::from_millis(index * 5);
        assert!(processor.capture(&frame, || frame.at).unwrap().is_empty());
    }
    // 内部应存在待处理数据
    assert!(!processor.pending.is_empty());
    assert!(!processor.capture.input.is_empty());

    // 时间跳跃 100ms，模拟采集间隙
    let resumed = start + Duration::from_millis(/*millis*/ 100);
    frame.samples.fill(0.0);
    let mut packets = Vec::new();
    let mut expected = Vec::new();
    for index in 0..12 {
        frame.at = resumed + Duration::from_millis(index * 5);
        let emitted = processor.capture(&frame, || frame.at).unwrap();
        // 间隙后的前两帧应不产生包
        if index < 2 {
            assert!(emitted.is_empty());
        }
        packets.extend(emitted.into_iter().map(|packet| (packet.at, packet.data)));
        // 对照处理器也处理相同的帧
        expected.extend(
            fresh
                .capture(&frame, || frame.at)
                .unwrap()
                .into_iter()
                .map(|packet| (packet.at, packet.data)),
        );
    }
    assert!(!packets.is_empty());
    // 丢弃旧的半包后，处理器输出应与新建处理器一致
    assert_eq!(packets, expected);
    // 取消静音的截止时间应保持不变
    assert_eq!(processor.cutoff, cutoff);
}

// 测试：普通的时间戳抖动不应丢弃已有的半包音频
#[test]
fn ordinary_capture_timestamp_jitter_keeps_partial_audio() {
    for jitter_ms in [-2_i64, 0, 2] {
        let mut processor = Processor::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000).unwrap();
        let start = Instant::now();
        let mut frame = Frame {
            samples: [0.1; 256],
            len: 240,
            at: start,
            generation: 2,
        };
        for index in 0..5 {
            frame.at = start + Duration::from_millis(index * 5);
            assert!(processor.capture(&frame, || frame.at).unwrap().is_empty());
        }
        // 在 25ms 基础上叠加抖动，仍应产生 1 个包
        frame.at = start + Duration::from_millis((25 + jitter_ms) as u64);
        assert_eq!(processor.capture(&frame, || frame.at).unwrap().len(), 1);
    }
}

// 测试：回调间隙不能隐藏在打包后的半块中
#[test]
fn callback_gap_cannot_hide_in_a_packed_partial_block() {
    let mut processor = Processor::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000).unwrap();
    let mut packer = super::super::buffers::FramePacker::default();
    let queue = crossbeam_queue::ArrayQueue::new(/*capacity*/ 8);
    let start = Instant::now();
    // Leave both an incomplete callback block and a processed half-packet.
    // 同时留下一个不完整的回调块和一个已处理的半包。
    for index in 0..6 {
        let at = start + Duration::from_millis(index * 5);
        packer.discard_capture_gap(at, /*rate*/ 48_000.0);
        assert!(packer.push(
            Frame {
                samples: [0.25; 256],
                len: 240,
                at,
                generation: 2
            },
            /*rate*/ 48_000.0,
            &queue
        ));
        while let Some(frame) = queue.pop() {
            assert!(processor.capture(&frame, || frame.at).unwrap().is_empty());
        }
    }
    // 处理器中应存在待处理数据
    assert!(!processor.pending.is_empty());
    // 模拟 100ms 的回调间隙
    let resumed = start + Duration::from_millis(/*millis*/ 100);
    packer.discard_capture_gap(resumed, /*rate*/ 48_000.0);
    assert!(packer.push(
        Frame {
            samples: [0.0; 256],
            len: 256,
            at: resumed,
            generation: 2
        },
        /*rate*/ 48_000.0,
        &queue
    ));
    // 从队列取出帧并校验其字段
    let frame = queue.pop().unwrap();
    assert_eq!(
        (frame.samples, frame.len, frame.at, frame.generation),
        ([0.0; 256], 256, resumed, 2)
    );
    // 间隙被检测到后，处理器不应产生包，且待处理数据应被清空
    assert!(processor.capture(&frame, || resumed).unwrap().is_empty());
    assert!(processor.pending.is_empty());
}

// 测试：过期的回声参考信号不能掩盖采集数据的陈旧（年龄）检测
#[test]
fn stale_echo_reference_cannot_cancel_capture_age() {
    for render_delay in [0, -750] {
        let mut processor = Processor::new(/*input_rate*/ 48_000, /*output_rate*/ 48_000).unwrap();
        processor.render_delay = render_delay;
        let start = Instant::now();
        let now = start + Duration::from_millis(/*millis*/ 750);
        // 用“当前时间”超前 750ms 去检查采集帧，应报告处理落后
        let failure = (0..8).find_map(|index| {
            let frame = Frame {
                samples: [0.25; 256],
                len: 256,
                at: start + Duration::from_secs_f64((index * 256) as f64 / 48_000.0),
                generation: 2,
            };
            processor.capture(&frame, || now).err()
        });
        assert_eq!(failure, Some("voice processing fell behind"));
    }
}