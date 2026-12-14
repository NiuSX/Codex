//! Owns local device streams on the helper worker. Callbacks allocate no buffers and take no locks.
//! Small callbacks share full queue slots; overload discards stale media and resumes fresh audio.
//! Capture and actual rendered output carry device timing.
//! References start with worker service; unmute rejects earlier device capture buffers.
//! 在 helper worker 上持有本地设备流。回调不分配缓冲区、不获取锁。
//! 小回调共享完整的队列槽位；过载时丢弃过期媒体并恢复新音频。
//! 采集与实际渲染输出都携带设备时序。
//! 参考信号随 worker 服务一起启动；取消静音会拒绝更早的设备采集缓冲区。

// 各子模块：输入声道选择、音频 sink、设备缓冲区、采集 worker、播放、播放管道、处理
#[path = "input_channel.rs"]
mod input_channel;

#[path = "audio_sink.rs"]
mod audio_sink;
#[path = "device_buffers.rs"]
mod buffers;
#[path = "capture_worker.rs"]
mod capture_worker;
#[path = "playback.rs"]
mod playback;
#[path = "playout.rs"]
mod playout;
#[path = "processing.rs"]
mod processing;

// 标准库：IO、原子引用计数、原子 u16、原子顺序、时长、时间戳
use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicU16;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

// 协议类型与 cpal 的样本、格式、设备 trait
use codex_realtime_webrtc::AudioDeviceKind;
use cpal::FromSample;
use cpal::Sample;
use cpal::SampleFormat;
use cpal::SizedSample;
use cpal::traits::DeviceTrait;
use cpal::traits::HostTrait;
use cpal::traits::StreamTrait;

// 引入缓冲区模块中的常量与类型
use buffers::BLOCK;
use buffers::Buffers;
use buffers::CaptureBoundary;
use buffers::Frame;
use buffers::FramePacker;
use buffers::MAX_CALLBACK_FRAMES;
use buffers::Playback;
use buffers::QUEUE_CAPACITY;
use playback::PlaybackPort;

// 选择音频设备：按名称或默认设备
fn device(
    host: &cpal::Host,
    kind: AudioDeviceKind,
    name: Option<&str>,
) -> io::Result<cpal::Device> {
    let selected = match (kind, name) {
        // 未指定名称：使用默认输入/输出设备
        (AudioDeviceKind::Input, None) => host.default_input_device(),
        (AudioDeviceKind::Output, None) => host.default_output_device(),
        // 指定名称：在候选设备中按名称查找
        (kind, Some(name)) => {
            let devices = match kind {
                AudioDeviceKind::Input => host.input_devices(),
                AudioDeviceKind::Output => host.output_devices(),
            }
            .map_err(io::Error::other)?;
            eligible_devices(devices, |device| device_description(device, kind))
                .find(|(_, candidate, _)| candidate == name)
                .map(|(device, _, _)| device)
        }
    };
    selected.ok_or_else(|| io::Error::other("selected audio device unavailable"))
}

// 列出指定类型的可用音频设备
pub(super) fn list_devices(
    kind: AudioDeviceKind,
) -> io::Result<Vec<codex_realtime_webrtc::AudioDevice>> {
    let host = cpal::default_host();
    // 获取默认设备的 ID，用于标记 is_default
    let default_id = device(&host, kind, /*name*/ None)
        .ok()
        .and_then(|device| device.id().ok());
    let devices = match kind {
        AudioDeviceKind::Input => host.input_devices(),
        AudioDeviceKind::Output => host.output_devices(),
    }
    .map_err(io::Error::other)?;
    // 对合格设备逐个构造 AudioDevice 描述
    Ok(
        eligible_devices(devices, |device| device_description(device, kind))
            .map(
                |(device, name, channels)| codex_realtime_webrtc::AudioDevice {
                    name,
                    channels,
                    is_default: default_id.is_some() && device.id().ok() == default_id,
                },
            )
            .collect(),
    )
}

// 获取设备名称及其默认流配置
fn device_description(
    device: &cpal::Device,
    kind: AudioDeviceKind,
) -> Option<(String, cpal::SupportedStreamConfig)> {
    let config = match kind {
        AudioDeviceKind::Input => device.default_input_config(),
        AudioDeviceKind::Output => device.default_output_config(),
    }
    .ok()?;
    Some((device.description().ok()?.name().to_owned(), config))
}

// Listing and named startup must agree on which endpoints can be selectable.
// 列表与按名称启动必须对“哪些端点可选”保持一致。
fn eligible_devices<D>(
    devices: impl Iterator<Item = D>,
    mut describe: impl FnMut(&D) -> Option<(String, cpal::SupportedStreamConfig)>,
) -> impl Iterator<Item = (D, String, u16)> {
    // 最多检查 64 个设备，过滤出配置有效且名称长度合规的设备
    devices.take(/*n*/ 64).filter_map(move |device| {
        let (name, config) = describe(&device)?;
        bounded_stream_config(&config).ok()?;
        (name.chars().count() <= 256).then(|| (device, name, config.channels()))
    })
}

// CPAL reads whole periods from a two-period ALSA ring. With 3840 frames,
// 4096-frame cycles leave at most 3584 unread and 4800-frame cycles leave
// at most 2880. Both fit on the next cycle. Smaller periods lose samples
// on at least one of these steady graphs. One period holds four 20 ms Opus packets.
// CPAL 从双周期 ALSA 环中读取整个周期。取 3840 帧时，
// 4096 帧周期最多剩 3584 帧未读，4800 帧周期最多剩 2880 帧。
// 两者都能在下一周期内消化。更小的周期会在这些稳定图中至少一种情况下丢样本。
// 一个周期可容纳四个 20ms 的 Opus 包。
const LINUX_48K_PERIOD: u32 = 3840;

// 采集样本的最大年龄（1 秒）
const MAX_CAPTURE_AGE: Duration = Duration::from_secs(/*secs*/ 1);

/// 设备集合：持有输入/输出流及相关的播放、处理与采集 worker。
pub(super) struct Devices {
    _input: cpal::Stream,              // 输入流（保持存活）
    output: Option<cpal::Stream>,      // 输出流（可被抑制时临时移除）
    output_device: cpal::Device,       // 输出设备（用于重新查询配置）
    input_frames: u32,                 // 输入回调帧数
    playback: PlaybackPort,            // 播放端口
    playout: Option<playout::Playout>, // 播放管道（抑制时不存在）
    worker: capture_worker::CaptureWorker, // 采集 worker
}

// 宏：根据样本格式分派到对应类型的流构建函数
macro_rules! stream {
    ($format:expr, $build:ident, $($arg:expr),+) => {
        match $format {
            SampleFormat::I8 => $build::<i8>($($arg),+),
            SampleFormat::I16 => $build::<i16>($($arg),+),
            SampleFormat::I32 => $build::<i32>($($arg),+),
            SampleFormat::I64 => $build::<i64>($($arg),+),
            SampleFormat::U8 => $build::<u8>($($arg),+),
            SampleFormat::U16 => $build::<u16>($($arg),+),
            SampleFormat::U32 => $build::<u32>($($arg),+),
            SampleFormat::U64 => $build::<u64>($($arg),+),
            SampleFormat::F32 => $build::<f32>($($arg),+),
            SampleFormat::F64 => $build::<f64>($($arg),+),
            _ => Err(cpal::Error::from(cpal::ErrorKind::UnsupportedConfig)),
        }
    };
}

impl Devices {
    // 取回音频状态（峰值等）
    pub(super) fn take_state(&self) -> io::Result<codex_realtime_webrtc::AudioState> {
        self.worker.buffers.take_state()
    }

    // 按选择打开输入/输出设备并启动流
    pub(super) fn open(selection: codex_realtime_webrtc::AudioDeviceSelection) -> io::Result<Self> {
        let host = cpal::default_host();
        // 选择麦克风与扬声器设备
        let input = device(
            &host,
            AudioDeviceKind::Input,
            selection.microphone.as_deref(),
        )?;
        let output = device(&host, AudioDeviceKind::Output, selection.speaker.as_deref())?;
        // 获取默认配置并计算有界流配置
        let input_config = input
            .default_input_config()
            .map_err(|_| io::Error::other("microphone configuration unavailable"))?;
        let output_config = output
            .default_output_config()
            .map_err(|_| io::Error::other("speaker configuration unavailable"))?;
        let input_stream_config = bounded_stream_config(&input_config)?;
        // 构造输入声道选择
        let source = input_channel::InputChannel::new(selection.channel, input_config.channels())?;
        let output_stream_config = bounded_stream_config(&output_config)?;
        // 创建共享缓冲区、播放端口、处理器
        let buffers = Arc::new(Buffers::new(
            input_config.sample_rate(),
            output_config.sample_rate(),
        ));
        let playback = PlaybackPort::new(buffers.clone(), output_config.sample_rate());
        let processor =
            processing::Processor::new(input_config.sample_rate(), output_config.sample_rate())
                .map_err(io::Error::other)?;
        let (cpal::BufferSize::Fixed(input_frames), cpal::BufferSize::Fixed(output_frames)) = (
            input_stream_config.buffer_size,
            output_stream_config.buffer_size,
        ) else {
            return Err(io::Error::other("audio callback size unavailable"));
        };
        // 校验回调时序
        processor
            .validate_callback_timing(input_frames, output_frames)
            .map_err(io::Error::other)?;
        // 构建输入流
        let input = stream!(
            input_config.sample_format(),
            build_input,
            &input,
            &input_stream_config,
            source,
            buffers.clone()
        )
        .map_err(|_| io::Error::other("failed to open microphone"))?;
        // 构建输出流
        let output_stream = stream!(
            output_config.sample_format(),
            build_output,
            &output,
            &output_stream_config,
            buffers.clone()
        )
        .map_err(|_| io::Error::other("failed to open speaker"))?;
        // 启动输出流与输入流
        output_stream
            .play()
            .map_err(|_| io::Error::other("failed to start speaker"))?;
        input
            .play()
            .map_err(|_| io::Error::other("failed to start microphone"))?;
        Ok(Self {
            _input: input,
            output: Some(output_stream),
            output_device: output,
            input_frames,
            playback,
            playout: None,
            worker: capture_worker::CaptureWorker {
                buffers,
                processor,
                pending: Default::default(),
            },
        })
    }

    // 应用音频控制（静音/抑制）；若扬声器状态变化则重建输出流
    pub(super) fn set_controls(
        &mut self,
        controls: codex_realtime_webrtc::AudioControls,
    ) -> io::Result<()> {
        let buffers = self.worker.buffers.clone();
        let previous = buffers.speaker.load(Ordering::Acquire);
        self.worker.set_controls(controls)?;
        // 若扬声器纪元发生变化，需要重建输出流
        if previous != buffers.speaker.load(Ordering::Acquire) {
            // Stop callbacks before native teardown can block the worker.
            // 在原生销毁可能阻塞 worker 之前停止回调。
            drop(self.output.take());
            drop(self.playout.take());
            // The new epoch cancelled writers before either teardown; wait for
            // any in-flight write before resetting its queue.
            // 新纪元已在销毁之前取消了写入器；重置队列前等待任何在途写入完成。
            let producer = self
                .playback
                .0
                .producer
                .lock()
                .map_err(|_| io::Error::other("speaker writer failed"))?;
            while buffers.playback.pop().is_some() {}
            while buffers.rendered.pop().is_some() {}
            buffers.queued.store(/*val*/ 0, Ordering::Release);
            drop(producer);
            while buffers.rendered.pop().is_some() {}
            // Opening a Bluetooth microphone can change the speaker's format.
            // Requery after stopping the old stream rather than restoring its
            // pre-microphone rate, which the device may no longer support.
            // 打开蓝牙麦克风可能改变扬声器格式。应在停止旧流后重新查询配置，
            // 而不是恢复其麦克风启用前的采样率，因为设备可能已不再支持。
            let output_config = self
                .output_device
                .default_output_config()
                .map_err(|_| io::Error::other("speaker configuration unavailable"))?;
            let output_stream_config = bounded_stream_config(&output_config)?;
            let cpal::BufferSize::Fixed(output_frames) = output_stream_config.buffer_size else {
                return Err(io::Error::other("audio callback size unavailable"));
            };
            // 更新处理器的渲染采样率并重新校验时序
            self.worker
                .processor
                .set_render_rate(output_config.sample_rate())
                .map_err(io::Error::other)?;
            self.worker
                .processor
                .validate_callback_timing(self.input_frames, output_frames)
                .map_err(io::Error::other)?;
            // 重建播放端口；若未抑制则重建播放管道
            self.playback = PlaybackPort::new(buffers.clone(), output_config.sample_rate());
            if !controls.speaker_suppressed {
                self.playout =
                    Some(playout::Playout::new(self.playback.writer()).map_err(io::Error::other)?);
            }
            // 重建并启动输出流
            let output = stream!(
                output_config.sample_format(),
                build_output,
                &self.output_device,
                &output_stream_config,
                buffers
            )
            .map_err(|_| io::Error::other("failed to reset speaker"))?;
            output
                .play()
                .map_err(|_| io::Error::other("failed to restart speaker"))?;
            self.output = Some(output);
        }
        Ok(())
    }

    // 驱动设备服务：检查播放管道并运行采集 worker
    pub(super) async fn service(
        &mut self,
        audio: &mut crate::audio_track::AudioTrack,
    ) -> io::Result<usize> {
        if let Some(playout) = &self.playout {
            playout
                .check()
                .map_err(|_| io::Error::other(crate::service_failure::ServiceFailure::Playout))?;
        }
        self.worker.service(audio, Instant::now).await
    }

    // 接收一个入站 RTP 包并推入播放管道
    pub(super) fn receive(&self, packet: crate::incoming::ReceivedRtp) -> io::Result<()> {
        if let Some(playout) = &self.playout {
            playout.push(packet).map_err(io::Error::other)?;
        }
        Ok(())
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        // 标记失败，停止输出流与播放管道，并获取生产者锁
        self.worker.buffers.failed.store(true, Ordering::Release);
        drop(self.output.take());
        drop(self.playout.take());
        let _producer = self.playback.0.producer.lock().ok();
    }
}

// 校验并计算有界的流配置
fn bounded_stream_config(
    supported: &cpal::SupportedStreamConfig,
) -> io::Result<cpal::StreamConfig> {
    // 校验声道数与采样率范围
    if supported.channels() == 0
        || supported.channels() > 32
        || !(8_000..=384_000).contains(&supported.sample_rate())
    {
        return Err(io::Error::other("unsupported audio device configuration"));
    }
    // 获取回调帧数范围
    let cpal::SupportedBufferSize::Range { min, max } = *supported.buffer_size() else {
        return Err(io::Error::other("audio callback size range unavailable"));
    };
    let mut config = supported.config();
    let min = min.max(1);
    let max = max.min(MAX_CALLBACK_FRAMES as u32);
    if min > max {
        return Err(io::Error::other("unsupported audio callback size range"));
    }
    // 计算目标帧数：Linux 48kHz 使用专用周期，其余按每秒周期数
    let periods_per_second = if cfg!(target_os = "linux") { 20 } else { 100 };
    let target = if cfg!(target_os = "linux") && config.sample_rate == 48_000 {
        LINUX_48K_PERIOD
    } else {
        config.sample_rate / periods_per_second
    };
    let frames = target.clamp(min, max);
    let callback_duration =
        Duration::from_secs_f64(f64::from(frames) / f64::from(config.sample_rate));
    // Backends may deliver smaller callbacks than requested. Packing makes queue
    // coverage depend on samples, while an incomplete block adds bounded latency.
    // 后端可能交付比请求更小的回调。打包使队列覆盖范围取决于样本数，
    // 而不完整块会引入有界延迟。
    let packing_duration = Duration::from_secs_f64(BLOCK as f64 / f64::from(config.sample_rate));
    let queue_duration = packing_duration * QUEUE_CAPACITY as u32;
    // 校验回调时序是否在可接受范围内
    if callback_duration + packing_duration + super::DEVICE_SERVICE_INTERVAL >= MAX_CAPTURE_AGE
        || queue_duration <= super::DEVICE_SERVICE_INTERVAL
    {
        return Err(io::Error::other("unsupported audio callback timing"));
    }
    config.buffer_size = cpal::BufferSize::Fixed(frames);
    Ok(config)
}

// 记录峰值（将样本绝对值映射到 u16 并取最大值）
fn record_peak(peak: &AtomicU16, sample: f32) {
    peak.fetch_max(
        (sample.abs().min(1.0) * f32::from(u16::MAX)) as u16,
        Ordering::Relaxed,
    );
}

// CPAL reports recoverable underruns/overruns through the same callback as device loss.
// CPAL 通过同一个回调上报可恢复的欠载/过载以及设备丢失。
fn handle_stream_error(buffers: &Buffers, error: cpal::Error) {
    // 只有非 Xrun 错误才标记为失败
    if error.kind() != cpal::ErrorKind::Xrun {
        buffers.failed.store(true, Ordering::Release);
    }
}

// 构建输入流：在回调中采集样本、记录峰值并推入采集队列
fn build_input<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    source: input_channel::InputChannel,
    buffers: Arc<Buffers>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let rate = f64::from(config.sample_rate);
    let failure = buffers.clone();
    let mut origin = None;
    let mut boundary = CaptureBoundary::default();
    let mut capture = FramePacker::default();
    device.build_input_stream(
        *config,
        move |data: &[T], info: &cpal::InputCallbackInfo| {
            // 检查麦克风纪元：奇数表示静音
            let generation = buffers.microphone.load(Ordering::Acquire);
            if generation % 2 == 1 {
                capture.reset();
                return;
            }
            let timestamp = info.timestamp();
            // 记录首个时间戳作为基准
            let origin = origin.get_or_insert(timestamp.capture);
            let (Some(callback), Some(captured)) = (
                timestamp.callback.checked_duration_since(*origin),
                timestamp.capture.checked_duration_since(*origin),
            ) else {
                capture.reset();
                return;
            };
            // 边界检查失败则重置
            if !boundary.accepts(generation, callback, captured) {
                capture.reset();
                return;
            }
            // 计算本回调数据的起始时间
            let start = Instant::now()
                .checked_sub(
                    timestamp
                        .callback
                        .checked_duration_since(timestamp.capture)
                        .unwrap_or_default(),
                )
                .unwrap_or_else(Instant::now);
            capture.discard_capture_gap(start, rate);
            // 按 BLOCK 切分并逐样本转换
            for (index, chunk) in data.chunks(BLOCK * channels).enumerate() {
                let mut frame = Frame {
                    samples: [0.0; BLOCK],
                    len: chunk.len() / channels,
                    at: start + Duration::from_secs_f64((index * BLOCK) as f64 / rate),
                    generation,
                };
                for (output, input) in frame.samples.iter_mut().zip(chunk.chunks_exact(channels)) {
                    *output = source.sample(input);
                    // 非有限值视为失败
                    if !output.is_finite() {
                        buffers.failed.store(true, Ordering::Release);
                        return;
                    }
                    record_peak(&buffers.microphone_peak, *output);
                }
                // 推入采集队列；失败则重置并记录丢弃
                if !capture.push(frame, rate, &buffers.capture) {
                    capture.reset();
                    buffers.capture_dropped.store(true, Ordering::Release);
                    return;
                }
            }
        },
        move |error| handle_stream_error(&failure, error),
        /*timeout*/ None,
    )
}

// 构建输出流：在回调中渲染输出并记录参考帧
fn build_output<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    buffers: Arc<Buffers>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let rate = f64::from(config.sample_rate);
    let failure = buffers.clone();
    let mut output = OutputState::default();
    device.build_output_stream(
        *config,
        move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
            let timestamp = info.timestamp();
            // 计算实际播放起始时间
            let start = Instant::now()
                + timestamp
                    .playback
                    .checked_duration_since(timestamp.callback)
                    .unwrap_or_default();
            render_output(data, channels, rate, start, &buffers, &mut output);
        },
        move |error| handle_stream_error(&failure, error),
        /*timeout*/ None,
    )
}

/// 输出回调的局部状态：播放器与参考帧打包器。
#[derive(Default)]
struct OutputState {
    playback: Playback,
    reference: FramePacker,
}

// 渲染输出：从播放队列取样本填充输出，并打包参考帧
fn render_output<T>(
    data: &mut [T],
    channels: usize,
    rate: f64,
    start: Instant,
    buffers: &Buffers,
    output: &mut OutputState,
) where
    T: SizedSample + FromSample<f32>,
    f32: FromSample<T>,
{
    // 服务未就绪时输出静音
    if !buffers.serviced.load(Ordering::Acquire) {
        data.fill(T::from_sample(0.0));
        return;
    }
    // 按 BLOCK 切分输出缓冲
    for (index, chunk) in data.chunks_mut(BLOCK * channels).enumerate() {
        let mut reference = Frame {
            samples: [0.0; BLOCK],
            len: chunk.len() / channels,
            at: start + Duration::from_secs_f64((index * BLOCK) as f64 / rate),
            generation: buffers.speaker.load(Ordering::Acquire),
        };
        for (frame, sample) in chunk.chunks_mut(channels).zip(&mut reference.samples) {
            // 从播放队列取一个样本（无则静音），填充到所有声道
            let rendered = T::from_sample(output.playback.next(buffers).unwrap_or(0.0));
            frame.fill(rendered);
            *sample = f32::from_sample(rendered);
            record_peak(&buffers.speaker_peak, *sample);
        }
        // 推入参考队列；失败则重置并记录丢弃
        if !output.reference.push(reference, rate, &buffers.rendered) {
            output.reference.reset();
            buffers.render_dropped.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod tests;