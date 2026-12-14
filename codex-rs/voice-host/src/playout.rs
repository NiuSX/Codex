//! One explicit RTP jitter/decode pipeline per audible epoch; no autoplugging or device discovery.
//! Owned RTP memory retains ingress permits, bounding bursts without dropping valid queued speech.
//! Native bus messages never accumulate or escape.
//! 每个可听纪元对应一个显式的 RTP 抖动/解码管道；不使用自动插件或设备发现。
//! 自有 RTP 内存保留入站许可，从而限制突发流量而不丢弃有效的排队语音。
//! 原生 bus 消息既不会累积也不会泄漏。

// 引入音频 sink、播放写入器、入站 RTP 类型
use super::audio_sink::Sink;
use super::playback::PlaybackWriter;
use crate::incoming::ReceivedRtp;
// GStreamer 相关 prelude 与模块
use gst::prelude::*;
use gstreamer as gst;
// 原子引用计数、原子布尔值、时间戳
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Instant;

/// 播放管道：将入站 RTP 包经过抖动缓冲、解包、解码、重采样后送入音频 sink。
pub(super) struct Playout {
    pipeline: gst::Pipeline,                 // GStreamer 管道
    source: gstreamer_app::AppSrc,           // 应用源（RTP 包入口）
    anchor: (Instant, gst::ClockTime),       // 时间锚点：Instant 与对应管道运行时间
    failed: Arc<AtomicBool>,                 // 管道是否失败的标志
    latency: Arc<AtomicBool>,                // 是否需要重新计算延迟的标志
}

impl Playout {
    /// 创建一个播放管道并启动到 Playing 状态。
    pub(super) fn new(writer: PlaybackWriter) -> Result<Self, &'static str> {
        gst::init().map_err(|_| "audio runtime initialization failed")?;
        // 构造最终输出的原始音频 caps：F32LE、交织、单声道、指定采样率
        let caps = gst::Caps::builder("audio/x-raw")
            .field("format", "F32LE")
            .field("layout", "interleaved")
            .field("channels", 1i32)
            .field("rate", writer.rate() as i32)
            .build();
        // 构造 AppSrc：实时源、按时间格式、不阻塞、限制缓冲数量与字节数，输入为 RTP caps
        let source = gstreamer_app::AppSrc::builder()
            .is_live(true)
            .format(gst::Format::Time)
            .block(false)
            .max_buffers(64)
            .max_bytes(2 * 1024 * 1024)
            .caps(
                &gst::Caps::builder("application/x-rtp")
                    .field("media", "audio")
                    .field("encoding-name", "OPUS")
                    .field("clock-rate", 48000i32)
                    .field("payload", i32::from(crate::audio_track::OPUS_PAYLOAD_TYPE))
                    .build(),
            )
            .build();
        // 抖动缓冲：60ms 延迟、slave 模式、不在延迟时丢包、报告丢包、不做重传
        let jitter = gst::ElementFactory::make("rtpjitterbuffer")
            .property("latency", 60u32)
            .property_from_str("mode", "slave")
            // Latency is the reordering deadline, not a cap on valid burst audio.
            // Ingress permits already bound retained packets and bytes through decoding.
            // 延迟是重排序的截止时间，而不是对有效突发音频的上限。
            // 入站许可已经限制了解码过程中保留的包与字节数。
            .property("drop-on-latency", false)
            .property("do-lost", true)
            .property("do-retransmission", false)
            .build()
            .map_err(|_| "jitter buffer unavailable")?;
        // RTP Opus 解包器
        let depay = gst::ElementFactory::make("rtpopusdepay")
            .build()
            .map_err(|_| "audio depayloader unavailable")?;
        // Opus 解码器：启用丢包隐藏，不启用带内 FEC
        let decoder = gst::ElementFactory::make("opusdec")
            .property("plc", true)
            .property("use-inband-fec", false)
            .build()
            .map_err(|_| "audio decoder unavailable")?;
        // 音频格式转换与重采样
        let convert = gst::ElementFactory::make("audioconvert")
            .build()
            .map_err(|_| "audio converter unavailable")?;
        let resample = gst::ElementFactory::make("audioresample")
            .build()
            .map_err(|_| "audio resampler unavailable")?;
        // 最终格式过滤（输出 caps）
        let filter = gst::ElementFactory::make("capsfilter")
            .property("caps", caps)
            .build()
            .map_err(|_| "audio format filter unavailable")?;
        // 音频 sink（写入 PlaybackWriter）
        let sink = Sink::new(writer);
        // 创建管道并按顺序添加各元素
        let pipeline = gst::Pipeline::new();
        let elements = [
            source.upcast_ref(),
            &jitter,
            &depay,
            &decoder,
            &convert,
            &resample,
            &filter,
            sink.upcast_ref(),
        ];
        pipeline
            .add_many(elements)
            .map_err(|_| "audio pipeline assembly failed")?;
        // 按顺序连接各元素
        gst::Element::link_many(elements).map_err(|_| "audio pipeline linking failed")?;
        // 使用系统时钟
        pipeline.use_clock(Some(&gst::SystemClock::obtain()));
        let failed = Arc::new(AtomicBool::new(false));
        let latency = Arc::new(AtomicBool::new(true));
        let failure = failed.clone();
        let changed = latency.clone();
        // 设置 bus 同步处理器：根据消息类型标记失败或需要重算延迟，并丢弃消息
        pipeline
            .bus()
            .ok_or("audio bus unavailable")?
            .set_sync_handler(move |_, message| {
                match message.view() {
                    gst::MessageView::Error(_)
                    | gst::MessageView::Eos(_)
                    | gst::MessageView::ClockLost(_) => {
                        failure.store(true, Ordering::Release);
                    }
                    gst::MessageView::Latency(_) => {
                        changed.store(true, Ordering::Release);
                    }
                    _ => {}
                }
                gst::BusSyncReply::Drop
            });
        let mut playout = Self {
            pipeline,
            source,
            anchor: (Instant::now(), gst::ClockTime::ZERO),
            failed,
            latency,
        };
        // 将管道切换到 Playing 状态
        playout
            .pipeline
            .set_state(gst::State::Playing)
            .map_err(|_| "audio pipeline start failed")?;
        // 记录时间锚点：当前 Instant 与管道当前运行时间
        playout.anchor = (
            Instant::now(),
            playout
                .pipeline
                .current_running_time()
                .ok_or("audio clock unavailable")?,
        );
        Ok(playout)
    }

    /// 推送一个 RTP 包到管道。
    pub(super) fn push(&self, packet: ReceivedRtp) -> Result<(), &'static str> {
        // 计算包到达时间相对于锚点的偏移；早于锚点的包直接忽略
        let Some(elapsed) = packet.at.checked_duration_since(self.anchor.0) else {
            return Ok(());
        };
        // 把偏移换算成管道时钟时间（PTS）
        let time = self
            .anchor
            .1
            .checked_add(gst::ClockTime::try_from(elapsed).map_err(|_| "audio timestamp overflow")?)
            .ok_or("audio timestamp overflow")?;
        // 用包数据构造 GStreamer buffer，并设置 PTS
        let mut buffer = gst::Buffer::from_slice(packet);
        buffer
            .get_mut()
            .ok_or("audio packet unexpectedly shared")?
            .set_pts(time);
        // 推送到 AppSrc
        self.source
            .push_buffer(buffer)
            .map_err(|_| "audio pipeline rejected packet")?;
        self.check()
    }

    /// 检查管道状态：失败则报错；若需要则重新计算延迟。
    pub(super) fn check(&self) -> Result<(), &'static str> {
        if self.failed.load(Ordering::Acquire) {
            return Err("audio playback failed");
        }
        if self.latency.swap(false, Ordering::AcqRel) {
            self.pipeline
                .recalculate_latency()
                .map_err(|_| "audio latency negotiation failed")?;
        }
        Ok(())
    }
}

impl Drop for Playout {
    fn drop(&mut self) {
        // 析构时把管道切换到 Null 状态，释放资源
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

#[cfg(test)]
#[path = "playout_tests.rs"]
mod tests;