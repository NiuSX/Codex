// 引入父模块（super）的全部内容
use super::*;
// 引入缓冲区、播放、播放端口、入站通道等相关类型
use crate::devices::buffers::Buffers;
use crate::devices::buffers::Playback;
use crate::devices::playback::PlaybackPort;
use crate::incoming::Incoming;
// GStreamer 对象子类相关 trait（用于访问 imp() 等）
use gst::glib::subclass::prelude::ObjectSubclassIsExt;
// GStreamer BaseSink 子类相关 trait
use gstreamer_audio::gst_base::subclass::prelude::BaseSinkImpl;
// 友好断言
use pretty_assertions::assert_eq;
// RTC 拦截器中的包与标记包类型，以及 sansio 协议 trait
use rtc::interceptor::Packet;
use rtc::interceptor::TaggedPacket;
use rtc::sansio::Protocol;
// 原子计数、mpsc 通道、时长
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc;
use std::time::Duration;

// 初始化 GStreamer 音频运行时与所需插件
fn init_audio_runtime() {
    gst::init().unwrap();
    // 若在 runfiles 环境（如 Bazel）下，从资源路径定位运行时根目录；
    // 否则从环境变量 CODEX_TEST_VOICE_RUNTIME 读取。
    let root = if codex_utils_cargo_bin::runfiles_available() {
        let resource = format!(
            "../../third_party/voice/native_link_{}_{}/runtime.json",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        Some(
            codex_utils_cargo_bin::find_resource!(resource)
                .unwrap()
                .parent()
                .unwrap()
                .to_path_buf(),
        )
    } else {
        std::env::var_os("CODEX_TEST_VOICE_RUNTIME").map(std::path::PathBuf::from)
    };
    // Ordinary Cargo builds use installed plugins; explicit fixtures must load exactly.
    // 普通 Cargo 构建使用已安装的插件；显式 fixture 必须精确加载指定插件。
    if let Some(root) = root {
        for plugin in
            "app audioconvert audioresample coreelements opus rtp rtpmanager".split_whitespace()
        {
            // 按平台确定插件文件相对路径
            let relative = if cfg!(target_os = "macos") {
                format!("plugins/libgst{plugin}.dylib")
            } else if cfg!(windows) {
                format!("bin/gst{plugin}.dll")
            } else {
                format!("lib/gstreamer-1.0/libgst{plugin}.so")
            };
            gst::Plugin::load_file(root.join(relative)).unwrap();
        }
    }
}

// 测试：抖动缓冲区应保留一次性突发送达的所有包
#[test]
fn jitter_buffer_preserves_packets_delivered_in_a_burst() {
    init_audio_runtime();
    // 创建 Opus 编码器并编码一段音频
    let mut encoder = opus::Encoder::new(
        /*sample_rate*/ 48_000,
        opus::Channels::Mono,
        opus::Application::Voip,
    )
    .unwrap();
    let mut encoded = vec![0; 4096];
    let len = encoder.encode_float(&[0.25; 960], &mut encoded).unwrap();
    encoded.truncate(len);
    // 创建缓冲区与播放端口
    let buffers = Arc::new(Buffers::new(
        /*input_rate*/ 48_000, /*output_rate*/ 48_000,
    ));
    buffers.set_speaker_disabled(/*disabled*/ false).unwrap();
    let port = PlaybackPort::new(buffers.clone(), /*rate*/ 48_000);
    let playout = Playout::new(port.writer()).unwrap();
    // 在管道中找到 rtpopusdepay 元素
    let depay = playout
        .pipeline
        .children()
        .into_iter()
        .find(|element| {
            element
                .factory()
                .is_some_and(|factory| factory.name() == "rtpopusdepay")
        })
        .unwrap();
    // 在 depay 的 sink pad 上加探针，记录转发的每个包
    let (forwarded, received) = mpsc::channel();
    depay
        .static_pad("sink")
        .unwrap()
        .add_probe(gst::PadProbeType::BUFFER, move |_, info| {
            if let Some(buffer) = info.buffer() {
                forwarded
                    .send(buffer.map_readable().unwrap().as_slice().to_vec())
                    .unwrap();
            }
            gst::PadProbeReturn::Ok
        });
    // 创建入站通道（未抑制）
    let (mut incoming, mut ingress) = Incoming::new();
    incoming.set_suppressed(/*suppressed*/ false).unwrap();
    let mut expected = Vec::new();
    // A short scheduling pause can batch valid packets beyond the 60 ms
    // reordering window. Every admitted packet must still reach the decoder.
    // 短暂的调度暂停可能使有效包批量到达，超出 60ms 的重排序窗口。
    // 但每一个被准入的包仍必须送达解码器。
    for sequence in 0..12u16 {
        ingress
            .handle_read(TaggedPacket {
                now: Instant::now(),
                transport: Default::default(),
                message: Packet::Rtp(rtc::rtp::Packet {
                    header: rtc::rtp::header::Header {
                        version: 2,
                        payload_type: crate::audio_track::OPUS_PAYLOAD_TYPE,
                        sequence_number: sequence,
                        timestamp: u32::from(sequence) * 960,
                        ssrc: 7,
                        ..Default::default()
                    },
                    payload: encoded.clone().into(),
                }),
            })
            .unwrap();
        // 从入站通道取出包，记录期望值，并推入播放
        let packet = incoming.take().unwrap().unwrap();
        expected.push(packet.as_ref().to_vec());
        playout.push(packet).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(/*secs*/ 3);
    let mut playback = Playback::default();
    let mut actual = Vec::new();
    // 在截止时间前反复驱动播放，收集解码器实际收到的包
    while actual.len() < expected.len() && Instant::now() < deadline {
        for _ in 0..960 {
            playback.next(&buffers);
        }
        actual.extend(received.try_iter());
        playout.check().unwrap();
        std::thread::park_timeout(Duration::from_millis(/*millis*/ 1));
    }
    buffers.set_speaker_disabled(/*disabled*/ true).unwrap();
    drop(playout);
    // 解码器实际收到的包应与期望完全一致
    assert_eq!(actual, expected);
    assert!(!buffers.failed.load(Ordering::Acquire));
}

// 测试：真实解码器能渲染当前 RTP 包，并拒绝早于纪元边界的到达包
#[test]
fn real_decoder_renders_current_rtp_and_rejects_pre_epoch_arrivals() {
    init_audio_runtime();
    let mut encoder = opus::Encoder::new(
        /*sample_rate*/ 48000,
        opus::Channels::Mono,
        opus::Application::Voip,
    )
    .unwrap();
    // Prepare media before the live clock starts so encoding cost cannot slow the sender.
    // 在实时时钟启动前准备好媒体，避免编码开销拖慢发送端。
    let packets: Vec<_> = (0..40u16)
        .map(|sequence| {
            // 生成正弦波样本并编码
            let samples: Vec<_> = (0..960)
                .map(|n| ((usize::from(sequence) * 960 + n) as f32 * 0.07).sin() * 0.2)
                .collect();
            let mut encoded = vec![0; 4096];
            let len = encoder.encode_float(&samples, &mut encoded).unwrap();
            encoded.truncate(len);
            (sequence, encoded)
        })
        .collect();
    // 一个“旧”时间点，用于模拟早于纪元的包
    let old = Instant::now();
    let buffers = Arc::new(Buffers::new(
        /*input_rate*/ 48000, /*output_rate*/ 48000,
    ));
    buffers.set_speaker_disabled(/*disabled*/ false).unwrap();
    let port = PlaybackPort::new(buffers.clone(), /*rate*/ 48000);
    let playout = Playout::new(port.writer()).unwrap();
    let (mut incoming, mut ingress) = Incoming::new();
    incoming.set_suppressed(/*suppressed*/ false).unwrap();
    // 统计可听样本数、上一次回调耗时与最大回调间隔
    let audible = AtomicUsize::new(0);
    let last_callback_us = AtomicUsize::new(0);
    let max_callback_gap_us = AtomicUsize::new(0);
    let started = Instant::now();
    std::thread::scope(|scope| {
        // Device callbacks run independently of incoming RTP work.
        // 设备回调独立于入站 RTP 工作运行。
        let (stop, stopping) = mpsc::channel::<Instant>();
        let callback_buffers = buffers.clone();
        let callback_audible = &audible;
        let last_callback_us = &last_callback_us;
        let max_callback_gap_us = &max_callback_gap_us;
        // 启动消费线程：模拟设备回调，从缓冲区取样本并统计可听样本
        let consumer = scope.spawn(move || {
            let mut output = Playback::default();
            let mut deadline = None;
            loop {
                // 检查是否收到停止信号及其截止时间
                match stopping.try_recv() {
                    Ok(end) => deadline = Some(end),
                    Err(mpsc::TryRecvError::Disconnected) => break,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
                if deadline.is_some_and(|end| Instant::now() >= end) {
                    break;
                }
                // This checks real decoding, not a wall-clock device cadence.
                // Drain available frames promptly so CI scheduling stalls do not
                // trigger the native sink's production backpressure deadline.
                // 这里检查的是真实解码，而非墙钟设备节拍。
                // 及时排空可用帧，避免 CI 调度停顿触发原生 sink 的生产背压截止时间。
                if callback_buffers.queued.load(Ordering::Acquire) == 0 {
                    std::thread::park_timeout(Duration::from_millis(/*millis*/ 1));
                    continue;
                }
                // 取出一块样本，统计幅度大于 0.01 的可听样本
                let count = (0..960)
                    .filter_map(|_| output.next(&callback_buffers))
                    .filter(|sample| sample.abs() > 0.01)
                    .count();
                callback_audible.fetch_add(count, Ordering::Relaxed);
                let completed_us = started.elapsed().as_micros() as usize;
                let previous_us = last_callback_us.swap(completed_us, Ordering::Relaxed);
                max_callback_gap_us.fetch_max(completed_us - previous_us, Ordering::Relaxed);
            }
        });
        // 依次推送 RTP 包，并按 20ms 节奏睡眠
        for (sequence, encoded) in packets {
            ingress
                .handle_read(TaggedPacket {
                    now: Instant::now(),
                    transport: Default::default(),
                    message: Packet::Rtp(rtc::rtp::Packet {
                        header: rtc::rtp::header::Header {
                            version: 2,
                            payload_type: crate::audio_track::OPUS_PAYLOAD_TYPE,
                            sequence_number: sequence,
                            timestamp: u32::from(sequence) * 960,
                            ssrc: 7,
                            ..Default::default()
                        },
                        payload: encoded.into(),
                    }),
                })
                .unwrap();
            let mut packet = incoming.take().unwrap().unwrap();
            // Exercise the decoder epoch boundary independently of ingress age limits.
            // 独立于入站年龄限制，测试解码器的纪元边界。
            if sequence < 10 {
                packet.at = old;  // 前 10 个包标记为“旧”，应被拒绝
            }
            playout.push(packet).unwrap();
            // RTP advances by 20 ms per packet; avoid accumulating work and wakeup delays.
            // RTP 每个包推进 20ms；避免累积工作与唤醒延迟。
            let next_packet =
                started + Duration::from_millis(/*millis*/ (u64::from(sequence) + 1) * 20);
            std::thread::sleep(next_packet.saturating_duration_since(Instant::now()));
            if sequence == 9 {
                // 前 10 个包均为旧包，此时不应有任何可听样本
                assert_eq!(audible.load(Ordering::Relaxed), 0);
            }
            playout.check().unwrap();
            // 断言缓冲区未失败，并在失败时输出诊断信息
            assert!(
                !buffers.failed.load(Ordering::Acquire),
                "packet {sequence}; elapsed={:?}, audible={}, queued={}, last_callback_us={}, max_callback_gap_us={}",
                started.elapsed(),
                audible.load(Ordering::Relaxed),
                buffers.queued.load(Ordering::Acquire),
                last_callback_us.load(Ordering::Relaxed),
                max_callback_gap_us.load(Ordering::Relaxed)
            );
        }
        // 等待可听样本数量达到阈值（> 4800）或超时
        let deadline = Instant::now() + Duration::from_secs(/*secs*/ 3);
        stop.send(deadline).unwrap();
        while audible.load(Ordering::Relaxed) <= 4800 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(/*millis*/ 20));
            playout.check().unwrap();
            assert!(
                !buffers.failed.load(Ordering::Acquire),
                "drain; elapsed={:?}, audible={}, queued={}, last_callback_us={}, max_callback_gap_us={}",
                started.elapsed(),
                audible.load(Ordering::Relaxed),
                buffers.queued.load(Ordering::Acquire),
                last_callback_us.load(Ordering::Relaxed),
                max_callback_gap_us.load(Ordering::Relaxed)
            );
            if Instant::now() >= deadline {
                break;
            }
        }
        drop(stop);
        consumer.join().unwrap();
        // 断言确实有超过 4800 个非静音样本送达 sink writer
        let audible = audible.load(Ordering::Relaxed);
        assert!(
            audible > 4800,
            "real decoded non-silent audio must reach the sink writer; observed {audible} samples"
        );
        buffers.set_speaker_disabled(/*disabled*/ true).unwrap();
        drop(playout);
        assert!(!buffers.failed.load(Ordering::Acquire));
        buffers.set_speaker_disabled(/*disabled*/ false).unwrap();
        // 向 sink 渲染一个 NaN 样本，应返回错误并标记缓冲区失败
        let sink = Sink::new(port.writer());
        assert!(
            sink.imp()
                .render(&gst::Buffer::from_slice(f32::NAN.to_le_bytes()))
                .is_err()
        );
        assert!(buffers.failed.load(Ordering::Acquire));
    });
}