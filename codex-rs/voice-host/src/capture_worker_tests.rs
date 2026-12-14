// 引入父模块与缓冲区模块中的 BLOCK 与 Frame
use super::super::buffers::BLOCK;
use super::super::buffers::Frame;
use super::*;
// 引入音频轨道、传输层、音频控制、异步 Future、断言、RTC 拦截器、错误、时长等
use crate::audio_track::AudioTrack;
use crate::transport::Transport;
use codex_realtime_webrtc::AudioControls;
use futures::future::BoxFuture;
use pretty_assertions::assert_eq;
use rtc::interceptor::Interceptor;
use rtc::interceptor::NoopInterceptor;
use rtc::interceptor::Packet;
use rtc::interceptor::StreamInfo;
use rtc::interceptor::TaggedPacket;
use rtc::interceptor::interceptor;
use rtc::sansio;
use rtc::shared::error::Error;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::sync::mpsc;
use tokio::time::timeout;
use webrtc::peer_connection::PeerConnection;
use webrtc::peer_connection::PeerConnectionBuilder;
use webrtc::peer_connection::PeerConnectionEventHandler;
use webrtc::peer_connection::RTCIceGatheringState;
use webrtc::peer_connection::RTCSessionDescription;

// Consume remote RTP before the upstream track queue: receipt proves the packet
// traversed negotiation, encryption, the loopback socket, and remote decryption.
// 在上游轨道队列之前消费远端 RTP：收到该包即可证明它已经过协商、加密、
// 回环套接字以及远端解密。
#[derive(Interceptor)]
struct RemoteRtp {
    #[next]
    next: NoopInterceptor,
    sender: mpsc::Sender<rtc::rtp::packet::Packet>,
}

#[interceptor]
impl RemoteRtp {
    // 读取路径：把 RTP 包转发到通道
    #[overrides]
    fn handle_read(&mut self, message: TaggedPacket) -> Result<(), Self::Error> {
        if let Packet::Rtp(packet) = message.message {
            self.sender.try_send(packet).unwrap();
        }
        Ok(())
    }
}

// ICE 收集完成通知器
struct Gathered(Arc<Notify>);

impl PeerConnectionEventHandler for Gathered {
    // ICE 收集状态变化：完成则通知
    fn on_ice_gathering_state_change<'a, 'async_trait>(
        &'a self,
        state: RTCIceGatheringState,
    ) -> BoxFuture<'async_trait, ()>
    where
        'a: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            if state == RTCIceGatheringState::Complete {
                self.0.notify_one();
            }
        })
    }
}

// Synthetic callback output enters the same bounded queue as the real cpal
// callback. No hardware availability or physical microphone behavior is claimed.
// 合成的回调输出进入与真实 cpal 回调相同的有界队列。
// 此处不声称任何硬件可用性或物理麦克风行为。
fn enqueue(worker: &CaptureWorker, samples: usize, generation: u64, at: Instant) {
    // 按 BLOCK 切分，生成 440Hz 正弦波样本并推入采集队列
    for offset in (0..samples).step_by(BLOCK) {
        let mut frame = Frame {
            samples: [0.0; BLOCK],
            len: BLOCK.min(samples - offset),
            at: at + Duration::from_secs_f64(offset as f64 / 48_000.0),
            generation,
        };
        for (index, sample) in frame.samples.iter_mut().enumerate() {
            *sample =
                (std::f32::consts::TAU * 440.0 * (offset + index) as f32 / 48_000.0).sin() * 0.25;
        }
        assert!(worker.buffers.capture.push(frame).is_ok());
    }
}

// 测试：同时静音与抑制会取消旧的扬声器与采集工作
#[test]
fn combined_mute_and_suppression_cancel_old_speaker_and_capture_work() {
    let buffers = Arc::new(Buffers::new(
        /*input_rate*/ 48_000, /*output_rate*/ 48_000,
    ));
    let port = super::super::playback::PlaybackPort::new(buffers.clone(), /*rate*/ 48_000);
    let mut worker = CaptureWorker {
        buffers: buffers.clone(),
        processor: processing::Processor::new(
            /*input_rate*/ 48_000, /*output_rate*/ 48_000,
        )
        .unwrap(),
        pending: VecDeque::new(),
    };
    // 先取消静音与抑制
    worker
        .set_controls(AudioControls {
            microphone_muted: false,
            speaker_suppressed: false,
        })
        .unwrap();
    // 放入一个待发送的编码音频
    worker.pending.push_back(crate::audio_track::EncodedAudio {
        data: vec![1],
        at: Instant::now(),
    });
    // A failed speaker transition must not start microphone reset first.
    // 扬声器切换失败时，不能先开始麦克风重置。
    buffers.speaker.store(u64::MAX, Ordering::Release);
    assert!(
        worker
            .set_controls(AudioControls {
                microphone_muted: true,
                speaker_suppressed: false,
            })
            .is_err()
    );
    // 扬声器切换失败后，各状态应保持不变
    assert_eq!(
        (
            buffers.speaker.load(Ordering::Acquire),
            buffers.microphone.load(Ordering::Acquire),
            worker.pending.len(),
        ),
        (u64::MAX, 2, 1)
    );
    // 恢复正常纪元后，同时静音与抑制
    buffers.speaker.store(/*val*/ 2, Ordering::Release);
    let writer = port.writer();
    worker
        .set_controls(AudioControls {
            microphone_muted: true,
            speaker_suppressed: true,
        })
        .unwrap();
    // 纪元推进、待发送清空、旧写入器被取消
    assert_eq!(
        (
            buffers.speaker.load(Ordering::Acquire),
            buffers.microphone.load(Ordering::Acquire),
            worker.pending.len(),
            writer.write(&[0; 4]),
        ),
        (3, 3, 0, Err("speaker writer cancelled"))
    );
}

// 辅助异步函数：驱动采集服务直到无新包，然后接收并解码远端 RTP 包
async fn receive_capture(
    worker: &mut CaptureWorker,
    local: &mut Transport,
    received: &mut mpsc::Receiver<rtc::rtp::packet::Packet>,
    now: Instant,
) -> Vec<rtc::rtp::packet::Packet> {
    let mut count = 0;
    // 循环调用 service 直到没有新发送
    loop {
        let sent = worker.service(&mut local.audio, || now).await.unwrap();
        if sent == 0 {
            break;
        }
        assert_eq!(sent, 1);
        count += sent;
    }
    // 新鲜的采集必须产生音频
    assert!(count > 0, "fresh capture must produce audio");
    let mut packets = Vec::new();
    let mut decoder = opus::Decoder::new(/*sample_rate*/ 48_000, opus::Channels::Mono).unwrap();
    let mut energy = 0.0_f32;
    // 接收并解码每个包，累计能量
    for _ in 0..count {
        let packet = received.recv().await.unwrap();
        assert_eq!(packet.header.payload_type, 111);
        let mut decoded = [0.0; 960];
        assert_eq!(
            decoder
                .decode_float(&packet.payload, &mut decoded, /*fec*/ false)
                .unwrap(),
            960
        );
        assert!(decoded.iter().all(|sample| sample.is_finite()));
        energy += decoded.iter().map(|sample| sample * sample).sum::<f32>();
        packets.push(packet);
    }
    // 解码后的麦克风信号不能是静音
    assert!(
        energy > 0.01,
        "decoded microphone signal must not be silence"
    );
    packets
}

// 测试：采集能到达远端 RTP，且静音会丢弃已排队与半包音频
#[tokio::test]
async fn capture_reaches_remote_rtp_and_mute_discards_queued_and_partial_audio() {
    // 整个测试最长 30 秒
    timeout(Duration::from_secs(/*secs*/ 30), async {
        // 创建远端 RTP 接收通道、ICE 通知、音频轨道与 SettingEngine
        let (sender, mut received) = mpsc::channel(/*buffer*/ 32);
        let gathered = Arc::new(Notify::new());
        let (media, _) = AudioTrack::new().unwrap();
        let mut settings = webrtc::peer_connection::SettingEngine::default();
        settings.set_lite(/*lite*/ true);
        // 构建远端 PeerConnection，并挂载 RemoteRtp 拦截器
        let remote = PeerConnectionBuilder::new()
            .with_media_engine(media)
            .with_setting_engine(settings)
            .with_handler(Arc::new(Gathered(gathered.clone())))
            .with_interceptor_registry(rtc::interceptor::Registry::from(RemoteRtp {
                next: NoopInterceptor::new(),
                sender,
            }))
            .with_udp_addrs(vec!["0.0.0.0:0"])
            .build()
            .await
            .unwrap();
        // 建立本地 Transport 并完成 offer/answer 协商
        let mut local = Transport::new().await.unwrap();
        remote
            .set_remote_description(
                RTCSessionDescription::offer(local.offer().await.unwrap()).unwrap(),
            )
            .await
            .unwrap();
        let answer = remote.create_answer(/*options*/ None).await.unwrap();
        remote.set_local_description(answer).await.unwrap();
        gathered.notified().await;
        local
            .apply_answer(remote.local_description().await.unwrap().sdp)
            .await
            .unwrap();

        // 创建采集 worker（输入 48kHz、输出 44.1kHz）
        let mut worker = CaptureWorker {
            buffers: Arc::new(Buffers::new(
                /*input_rate*/ 48_000, /*output_rate*/ 48_000,
            )),
            pending: Default::default(),
            processor: processing::Processor::new(
                /*input_rate*/ 48_000, /*output_rate*/ 44_100,
            )
            .unwrap(),
        };
        // 取消静音与抑制
        worker.set_controls(AudioControls {
            microphone_muted: false,
            speaker_suppressed: false,
        })
        .unwrap();
        let generation = worker.buffers.microphone.load(Ordering::Acquire);
        // Freeze processing time so this transport test does not benchmark the CI worker.
        // Processor tests separately exercise the real backlog cutoff.
        // 冻结处理时间，使该传输测试不受 CI worker 性能影响。
        // 处理器测试另行验证真实的积压截止时间。
        let start = Instant::now();
        let mut now = start;
        // Feed a distinct speaker tone through the real render resampler and APM
        // before capture; this exercises a different output rate without hardware.
        // 在采集之前，向真实渲染重采样器与 APM 送入一段不同的扬声器音调；
        // 这在无硬件的情况下验证了不同的输出采样率。
        for offset in (0..2_646).step_by(BLOCK) {
            let mut frame = Frame {
                samples: [0.0; BLOCK],
                len: BLOCK.min(2_646 - offset),
                at: start + Duration::from_secs_f64(offset as f64 / 44_100.0),
                generation: 0,
            };
            for (index, sample) in frame.samples.iter_mut().enumerate() {
                *sample = (std::f32::consts::TAU * 220.0 * (offset + index) as f32 / 44_100.0)
                    .sin()
                    * 0.1;
            }
            assert!(worker.buffers.rendered.push(frame).is_ok());
        }
        // 送入 2880 个采集样本，并接收远端包
        enqueue(&worker, /*samples*/ 2_880, generation, now);
        let before = receive_capture(&mut worker, &mut local, &mut received, now).await;
        assert!(worker.buffers.rendered.is_empty());

        // Start with a clean processor, then retain less than one Opus packet.
        // If either resampler or partial encoder history survives the next mute,
        // the equally short fresh segment below would emit audio too early.
        // 从干净的处理器开始，然后保留不足一个 Opus 包的数据。
        // 若任一下采样器或部分编码器历史在下次静音后仍存在，
        // 下面同样短的新片段就会过早地发出音频。
        worker.set_controls(AudioControls {
            microphone_muted: true,
            speaker_suppressed: true,
        })
        .unwrap();
        worker.set_controls(AudioControls {
            microphone_muted: false,
            speaker_suppressed: false,
        })
        .unwrap();
        let old_generation = worker.buffers.microphone.load(Ordering::Acquire);
        now = start + Duration::from_millis(before.len() as u64 * 20 + 580);
        enqueue(&worker, /*samples*/ 720, old_generation, now);
        assert_eq!(worker.service(&mut local.audio, || now).await.unwrap(), 0);
        enqueue(&worker, /*samples*/ 2_880, old_generation, now);
        worker.set_controls(AudioControls {
            microphone_muted: true,
            speaker_suppressed: true,
        })
        .unwrap();
        assert_eq!(worker.service(&mut local.audio, || now).await.unwrap(), 0);
        let silence = received.recv().await.unwrap();
        // 校验静音包的时间戳与序号连续
        assert_eq!(
            silence
                .header
                .timestamp
                .wrapping_sub(before[0].header.timestamp),
            before.len() as u32 * 960 + 27_840
        );
        let mut decoder = opus::Decoder::new(/*sample_rate*/ 48_000, opus::Channels::Mono).unwrap();
        let mut decoded = [1.0; 960];
        assert_eq!(
            decoder
                .decode_float(&silence.payload, &mut decoded, /*fec*/ false)
                .unwrap(),
            960
        );
        // 解码后应为静音
        assert!(decoded.iter().all(|sample| sample.abs() < 0.0001));
        assert_eq!(
            silence.header.sequence_number,
            before
                .last()
                .unwrap()
                .header
                .sequence_number
                .wrapping_add(1)
        );
        assert!(received.try_recv().is_err());

        // A callback that began before mute may enqueue its old generation only
        // after unmute; a newly started callback may still carry an old device
        // timestamp. Exercise both independently through the actual service loop.
        // 静音之前开始的回调可能只在取消静音之后才入队其旧纪元数据；
        // 新开始的回调仍可能携带旧的设备时间戳。通过真实服务循环分别验证这两种情况。
        let pre_unmute = Instant::now() - Duration::from_millis(/*millis*/ 100);
        worker.set_controls(AudioControls {
            microphone_muted: false,
            speaker_suppressed: false,
        })
        .unwrap();
        let generation = worker.buffers.microphone.load(Ordering::Acquire);
        let resumed = Instant::now() + Duration::from_secs(/*secs*/ 1);
        now = resumed;
        enqueue(&worker, /*samples*/ 2_880, old_generation, now);
        assert_eq!(worker.service(&mut local.audio, || now).await.unwrap(), 0);
        enqueue(&worker, /*samples*/ 2_880, generation, pre_unmute);
        assert_eq!(worker.service(&mut local.audio, || now).await.unwrap(), 0);
        enqueue(&worker, /*samples*/ 720, generation, now);
        assert_eq!(worker.service(&mut local.audio, || now).await.unwrap(), 0);

        now += Duration::from_millis(/*millis*/ 15);
        enqueue(&worker, /*samples*/ 2_880, generation, now);
        let after = receive_capture(&mut worker, &mut local, &mut received, now).await;
        // 校验 RTP 时钟间隙以整包为单位推进
        let clock_gap = after[0]
            .header
            .timestamp
            .wrapping_sub(before[0].header.timestamp);
        assert_eq!(clock_gap % 960, 0);
        let expected_gap = (resumed.duration_since(start).as_secs_f64() * 48_000.0) as u32;
        // Real gaps advance by whole packets, keeping wall time within one
        // packet without imposing a wall-clock throughput requirement.
        // 真实间隙按整包推进，使墙钟时间误差控制在一个包以内，
        // 而不强加墙钟吞吐要求。
        assert!(
            clock_gap.abs_diff(expected_gap) <= 960,
            "received RTP clock gap: {clock_gap}, expected {expected_gap}"
        );
        assert_eq!(
            after[0].header.sequence_number,
            silence.header.sequence_number.wrapping_add(1)
        );
        assert!(received.try_recv().is_err());

        // A mute received during a send must discard the rest of that encoded
        // batch before the next service call, including after a quick unmute.
        // 在发送期间收到的静音，必须在下次服务调用前丢弃该编码批次的剩余部分，
        // 包括在快速取消静音之后。
        worker.set_controls(AudioControls {
            microphone_muted: true,
            speaker_suppressed: true,
        })
        .unwrap();
        worker.set_controls(AudioControls {
            microphone_muted: false,
            speaker_suppressed: false,
        })
        .unwrap();
        let generation = worker.buffers.microphone.load(Ordering::Acquire);
        now = Instant::now() + Duration::from_secs(/*secs*/ 1);
        enqueue(&worker, /*samples*/ 2_880, generation, now);
        assert_eq!(worker.service(&mut local.audio, || now).await.unwrap(), 1);
        received.recv().await.unwrap();
        // 发送后仍有待处理数据
        assert!(!worker.pending.is_empty());
        let pending = worker.pending.len();
        worker
            .set_controls(AudioControls {
                microphone_muted: false,
                speaker_suppressed: true,
            })
            .unwrap();
        // 仅抑制扬声器不应清空待发送
        assert_eq!(worker.pending.len(), pending);
        worker.set_controls(AudioControls {
            microphone_muted: true,
            speaker_suppressed: true,
        })
        .unwrap();
        worker.set_controls(AudioControls {
            microphone_muted: false,
            speaker_suppressed: false,
        })
        .unwrap();
        // 完整的静音再取消静音应清空待发送
        assert!(worker.pending.is_empty());
        assert_eq!(worker.service(&mut local.audio, || now).await.unwrap(), 0);
        assert!(received.try_recv().is_err());

        // Waiting behind a slow send discards stale audio without ending the session.
        // 在缓慢发送之后等待，会丢弃过期音频但不会结束会话。
        let generation = worker.buffers.microphone.load(Ordering::Acquire);
        now = Instant::now() + Duration::from_secs(/*secs*/ 1);
        enqueue(&worker, /*samples*/ 2_880, generation, now);
        assert_eq!(worker.service(&mut local.audio, || now).await.unwrap(), 1);
        received.recv().await.unwrap();
        let stale = now + Duration::from_secs(/*secs*/ 1);
        assert_eq!(worker.service(&mut local.audio, || stale).await.unwrap(), 0);
        assert!(received.try_recv().is_err());
        // 用新时间恢复后应能再次产生音频
        now = stale + Duration::from_millis(/*millis*/ 10);
        enqueue(&worker, /*samples*/ 2_880, generation, now);
        let resumed = receive_capture(&mut worker, &mut local, &mut received, now).await;
        assert!(!resumed.is_empty());

        // A saturated callback queue also retires partial processing state, then
        // admits new capture once the worker catches up.
        // 回调队列饱和时也会使部分处理状态退役，然后在 worker 追上后接纳新采集。
        enqueue(&worker, /*samples*/ 2_880, generation, now);
        worker
            .buffers
            .capture_dropped
            .store(true, Ordering::Release);
        assert_eq!(worker.service(&mut local.audio, || now).await.unwrap(), 0);
        assert!(received.try_recv().is_err());
        now += Duration::from_millis(/*millis*/ 70);
        enqueue(&worker, /*samples*/ 2_880, generation, now);
        assert!(
            !receive_capture(&mut worker, &mut local, &mut received, now)
                .await
                .is_empty()
        );

        // A delayed worker must discard a full render-reference queue before
        // it feeds stale speaker audio back into echo cancellation.
        // 延迟的 worker 必须先丢弃已满的渲染参考队列，
        // 然后才能把过期的扬声器音频送入回声消除。
        let mut output = [0.0_f32; BLOCK];
        let mut output_state = super::super::OutputState::default();
        // 将渲染参考队列填满
        for _ in 0..=worker.buffers.rendered.capacity() {
            super::super::render_output(
                &mut output,
                /*channels*/ 1,
                /*rate*/ 44_100.0,
                now,
                &worker.buffers,
                &mut output_state,
            );
        }
        assert_eq!(
            worker.buffers.rendered.len(),
            worker.buffers.rendered.capacity()
        );
        assert!(worker.buffers.render_dropped.load(Ordering::Acquire));
        // 服务时应清空渲染队列并清除丢弃标志
        assert_eq!(worker.service(&mut local.audio, || now).await.unwrap(), 0);
        assert!(worker.buffers.rendered.is_empty());
        assert!(!worker.buffers.render_dropped.load(Ordering::Acquire));
        assert!(!worker.buffers.failed.load(Ordering::Acquire));

        // 再次渲染一个参考帧，并验证采集恢复
        now += Duration::from_millis(/*millis*/ 70);
        super::super::render_output(
            &mut output,
            /*channels*/ 1,
            /*rate*/ 44_100.0,
            now,
            &worker.buffers,
            &mut output_state,
        );
        enqueue(&worker, /*samples*/ 2_880, generation, now);
        assert!(
            !receive_capture(&mut worker, &mut local, &mut received, now)
                .await
                .is_empty()
        );
        assert!(worker.buffers.rendered.is_empty());
        // 关闭本地与远端
        local.close().await.unwrap();
        remote.close().await.unwrap();
    })
    .await
    .unwrap();
}