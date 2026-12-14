//! Streaming device-rate conversion, echo/noise/gain processing, and 20 ms Opus encoding.
//! Mute transitions and capture gaps reset history; delayed pre-unmute buffers are discarded.
//! 流式的设备采样率转换、回声/噪声/增益处理，以及 20 毫秒 Opus 编码。
//! 静音切换与采集间隙会重置历史；取消静音前延迟到达的缓冲区会被丢弃。

// 标准库：双端队列、时长、时间戳
use std::collections::VecDeque;
use std::time::Duration;
use std::time::Instant;

// rubato 重采样器及相关缓冲区适配器
use rubato::Resampler;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
// sonora 音频处理及各项配置（回声消除、噪声抑制、增益控制）
use sonora::AudioProcessing;
use sonora::StreamConfig;
use sonora::config::AdaptiveDigital;
use sonora::config::EchoCanceller;
use sonora::config::GainController2;
use sonora::config::NoiseSuppression;

// 引入缓冲区模块中的采集间隙容差与帧类型
use super::buffers::CAPTURE_GAP_TOLERANCE;
use super::buffers::Frame;
// 编码后的音频类型
use crate::audio_track::EncodedAudio;

// 本模块的 Result 别名，错误为静态字符串
type Result<T> = std::result::Result<T, &'static str>;
// 每个处理块固定为 480 个样本（10 毫秒 @ 48kHz）
const BLOCK: usize = 480;
// 允许的最大处理延迟（500 毫秒）
pub(super) const MAX_PROCESSING_DELAY: Duration = Duration::from_millis(/*millis*/ 500);
// 处理落后时的错误消息
pub(super) const PROCESSING_LATE: &str = "voice processing fell behind";

/// 流式采样率转换器：把设备采样率转换为 48kHz，并以固定 480 样本块输出。
struct Converter {
    resampler: rubato::Async<f32>,  // rubato 异步重采样器
    input: VecDeque<f32>,           // 待重采样的输入样本
    output: VecDeque<f32>,          // 重采样后的输出样本
    scratch: Vec<f32>,              // 重采样输出用的临时缓冲
    rate: u32,                      // 输入设备采样率
    end: Option<Instant>,           // 已推送样本的时间末端
}

impl Converter {
    /// 为指定输入采样率创建一个转换器（输出固定 48kHz）。
    fn new(rate: u32) -> Result<Self> {
        let resampler = rubato::Async::new_sinc(
            48_000.0 / f64::from(rate),                  // 重采样比例
            /*max_resample_ratio_relative*/ 1.0,
            &rubato::SincInterpolationParameters::default(),
            rate.div_ceil(100) as usize,                 // 块大小（约 10ms）
            /*nbr_channels*/ 1,
            rubato::FixedAsync::Input,
        )
        .map_err(|_| "failed to create voice resampler")?;
        let scratch = vec![0.0; resampler.output_frames_max()];
        Ok(Self {
            resampler,
            input: VecDeque::new(),
            output: VecDeque::new(),
            scratch,
            rate,
            end: None,
        })
    }

    /// 推入一帧设备样本，并尽可能多地进行重采样。
    fn push(&mut self, frame: &Frame) -> Result<()> {
        // 防御性检查：帧长度合法、输入积压不超过 1 秒、输出积压不超过 1 秒
        if frame.len > frame.samples.len()
            || self.input.len() + frame.len > self.rate as usize
            || self.output.len() > 48_000
        {
            return Err("voice resampler backlog exceeded");
        }
        // 更新已推送样本的时间末端
        self.end =
            Some(frame.at + Duration::from_secs_f64(frame.len as f64 / f64::from(self.rate)));
        // 把帧样本追加到输入队列
        self.input.extend(&frame.samples[..frame.len]);
        // 只要输入足够，就执行一次重采样
        while self.input.len() >= self.resampler.input_frames_next() {
            let samples = self.input.make_contiguous();
            let input = InterleavedSlice::new(samples, /*channels*/ 1, samples.len())
                .map_err(|_| "invalid voice resampler input")?;
            let capacity = self.scratch.len();
            let mut output =
                InterleavedSlice::new_mut(&mut self.scratch, /*channels*/ 1, capacity)
                    .map_err(|_| "invalid voice resampler output")?;
            let (consumed, produced) = self
                .resampler
                .process_into_buffer(&input, &mut output, /*indexing*/ None)
                .map_err(|_| "failed to resample voice audio")?;
            // 丢弃已消费的输入，追加新产生的输出
            self.input.drain(..consumed);
            self.output.extend(&self.scratch[..produced]);
        }
        Ok(())
    }

    /// 若输出队列中已有完整的一块（480 样本），则取出并计算其时间戳。
    fn next(&mut self) -> Option<(Instant, [f32; BLOCK])> {
        if self.output.len() < BLOCK {
            return None;
        }
        // 根据输入/输出积压与重采样器延迟，推算该块对应的时间偏移
        let delay = self.input.len() as f64 / f64::from(self.rate)
            + (self.output.len() + self.resampler.output_delay()) as f64 / 48_000.0;
        let end = self.end?;
        let at = end
            .checked_sub(Duration::from_secs_f64(delay))
            .unwrap_or(end);
        let mut output = [0.0; BLOCK];
        // 从输出队列取出 BLOCK 个样本
        for (out, sample) in output.iter_mut().zip(self.output.drain(..BLOCK)) {
            *out = sample;
        }
        Some((at, output))
    }
}

/// 处理器：负责采集与渲染两个方向的转换、AEC/NS/AGC 处理，以及 Opus 编码。
pub(super) struct Processor {
    capture: Converter,        // 采集方向转换器
    render: Converter,         // 渲染方向转换器
    apm: AudioProcessing,      // 音频处理模块（AEC/NS/AGC）
    encoder: opus::Encoder,    // Opus 编码器
    pending: Vec<f32>,         // 待编码的样本累积缓冲
    at: Instant,               // 当前编码包的时间戳
    cutoff: Instant,           // 取消静音的截止时间（早于该时间的采集将被丢弃）
    render_delay: i64,         // 渲染延迟（毫秒，可为负）
}

impl Processor {
    /// 创建处理器：配置两个转换器、APM 与 Opus 编码器。
    pub(super) fn new(input_rate: u32, output_rate: u32) -> Result<Self> {
        Ok(Self {
            capture: Converter::new(input_rate)?,
            render: Converter::new(output_rate)?,
            // 构建 APM：启用回声消除、噪声抑制、自适应数字增益
            apm: AudioProcessing::builder()
                .config(sonora::Config {
                    echo_canceller: Some(EchoCanceller::default()),
                    noise_suppression: Some(NoiseSuppression::default()),
                    gain_controller2: Some(GainController2 {
                        adaptive_digital: Some(AdaptiveDigital::default()),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
                .capture_config(StreamConfig::new(
                    /*sample_rate_hz*/ 48_000, /*num_channels*/ 1,
                ))
                .render_config(StreamConfig::new(
                    /*sample_rate_hz*/ 48_000, /*num_channels*/ 1,
                ))
                .build(),
            // 创建 Opus 编码器：48kHz、单声道、Voip 模式
            encoder: opus::Encoder::new(
                /*sample_rate*/ 48_000,
                opus::Channels::Mono,
                opus::Application::Voip,
            )
            .map_err(|_| "failed to create voice encoder")?,
            pending: Vec::with_capacity(960),
            at: Instant::now(),
            cutoff: Instant::now(),
            render_delay: 0,
        })
    }

    /// 完全重置处理器（保持当前采集与渲染采样率）。
    pub(super) fn reset(&mut self) -> Result<()> {
        *self = Self::new(self.capture.rate, self.render.rate)?;
        Ok(())
    }

    /// 设置渲染（扬声器）采样率；仅在变化时重建渲染转换器。
    pub(super) fn set_render_rate(&mut self, rate: u32) -> Result<()> {
        // Capture keeps its own rate and history across speaker-only changes.
        // 扬声器侧变化时，采集侧保持自身的采样率与历史不变。
        if self.render.rate != rate {
            self.render = Converter::new(rate)?;
        }
        self.reset_render();
        Ok(())
    }

    /// 重置渲染侧状态（丢弃旧的回声参考）。
    pub(super) fn reset_render(&mut self) {
        // Speaker changes discard old references without resetting capture or APM state.
        // 扬声器变化会丢弃旧参考，但不重置采集或 APM 状态。
        self.render.resampler.reset();
        self.render.input.clear();
        self.render.output.clear();
        self.render.end = None;
        self.render_delay = 0;
    }

    /// 校验回调时序：若预计延迟超过处理截止时间则报错。
    pub(super) fn validate_callback_timing(
        &self,
        input_frames: u32,
        output_frames: u32,
    ) -> Result<()> {
        let mut delay = super::super::DEVICE_SERVICE_INTERVAL;
        for (converter, frames) in [(&self.capture, input_frames), (&self.render, output_frames)] {
            // Include callback and queue packing latency, plus the resampler's
            // actual delay and one processing block, for both device directions.
            // 对两个设备方向，均计入回调与队列打包延迟、重采样器实际延迟以及一个处理块。
            delay += Duration::from_secs_f64(
                (f64::from(frames) + super::buffers::BLOCK as f64) / f64::from(converter.rate)
                    + (converter.resampler.output_delay() + BLOCK) as f64 / 48_000.0,
            );
        }
        if delay >= MAX_PROCESSING_DELAY {
            return Err("audio callback timing exceeds processing deadline");
        }
        Ok(())
    }

    /// 处理渲染（扬声器）帧：重采样后送入 APM 作为回声参考。
    pub(super) fn render(&mut self, frame: &Frame) -> Result<()> {
        self.render.push(frame)?;
        while let Some((at, input)) = self.render.next() {
            let mut output = [0.0; BLOCK];
            self.apm
                .process_render_f32(&[&input], &mut [&mut output])
                .map_err(|_| "voice echo reference failed")?;
            // 计算该渲染块相对于当前时间的延迟（可正可负）
            let now = Instant::now();
            self.render_delay = if at > now {
                at.duration_since(now).as_millis() as i64
            } else {
                -(now.duration_since(at).as_millis() as i64)
            };
        }
        Ok(())
    }

    /// 处理采集帧：重采样、AEC/NS/AGC 处理，并按 20ms 打包做 Opus 编码。
    pub(super) fn capture(
        &mut self,
        frame: &Frame,
        now: impl Fn() -> Instant,
    ) -> Result<Vec<EncodedAudio>> {
        // 早于取消静音截止时间的帧直接丢弃
        if frame.at < self.cutoff {
            return Ok(vec![]);
        }
        // 若与上一帧的时间间隔超过采集间隙容差，则重置处理历史
        if self
            .capture
            .end
            .is_some_and(|end| frame.at.saturating_duration_since(end) > CAPTURE_GAP_TOLERANCE)
        {
            // Drop resampler, APM and half-packet history without advancing the
            // unmute boundary: this frame may already have waited in the queue.
            // 丢弃重采样器、APM 与半包历史，但不推进取消静音边界：
            // 该帧可能已在队列中等待过。
            let cutoff = self.cutoff;
            self.reset()?;
            self.cutoff = cutoff;
        }
        self.capture.push(frame)?;
        let mut encoded = Vec::new();
        // 只要采集转换器能输出完整块，就进行处理
        while let Some((at, input)) = self.capture.next() {
            // 计算该采集块从产生到现在的时长
            let capture_age = now().saturating_duration_since(at);
            if capture_age > MAX_PROCESSING_DELAY {
                return Err(PROCESSING_LATE);
            }
            // 综合采集延迟与渲染延迟，得到供 AEC 使用的流延迟
            let delay = (capture_age.as_millis() as i64 + self.render_delay).max(0);
            if delay > MAX_PROCESSING_DELAY.as_millis() as i64 {
                return Err(PROCESSING_LATE);
            }
            self.apm
                .set_stream_delay_ms(delay as i32)
                .map_err(|_| "invalid voice echo delay")?;
            let mut output = [0.0; BLOCK];
            // 对采集块执行 AEC/NS/AGC 处理
            self.apm
                .process_capture_f32(&[&input], &mut [&mut output])
                .map_err(|_| "voice capture processing failed")?;
            // 校验处理后的样本均为有限值
            if output.iter().any(|sample| !sample.is_finite()) {
                return Err("invalid processed voice audio");
            }
            // 若当前无待编码样本，则记录本包的起始时间戳
            if self.pending.is_empty() {
                self.at = at;
            }
            self.pending.extend(output);
            // 累积到 960 个样本（20ms @ 48kHz）时编码为一个 Opus 包
            if self.pending.len() == 960 {
                let mut data = vec![0; 1275];
                let len = self
                    .encoder
                    .encode_float(&self.pending, &mut data)
                    .map_err(|_| "failed to encode voice audio")?;
                data.truncate(len);
                encoded.push(EncodedAudio { data, at: self.at });
                self.pending.clear();
            }
        }
        Ok(encoded)
    }
}

#[cfg(test)]
#[path = "processing_tests.rs"]
mod tests;