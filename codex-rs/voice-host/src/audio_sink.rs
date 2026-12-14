//! Forward decoded PCM directly to the bounded, epoch-owned CPAL queue.
//! CPAL paces playback; a second audio ring can overwrite late speech with silence.
//! Native resets outside an owner-initiated teardown fail the session closed.
//! 将解码后的 PCM 直接转发到有界的、由纪元拥有的 CPAL 队列。
//! 由 CPAL 控制播放节拍；额外的音频环可能用静音覆盖迟到的语音。
//! 在所有者发起的拆除之外发生的原生重置会将会话置为失败（关闭）。

// 引入播放写入器、GStreamer BaseSink 子类 prelude、音频 prelude、glib、gst 与音频模块
use super::playback::PlaybackWriter;
use audio::gst_base::subclass::prelude::*;
use audio::prelude::*;
use gst::glib;
use gstreamer as gst;
use gstreamer_audio as audio;
use std::sync::OnceLock;

mod imp {
    use super::*;
    // Sink 的私有实现：持有播放写入器（一次性设置）
    #[derive(Default)]
    pub struct Sink {
        pub(super) writer: OnceLock<PlaybackWriter>,
    }
    // 注册 GObject 子类，父类型为 BaseSink
    #[glib::object_subclass]
    impl ObjectSubclass for Sink {
        const NAME: &'static str = "CodexPrivateAudioSink";
        type Type = super::Sink;
        type ParentType = audio::gst_base::BaseSink;
    }
    impl ObjectImpl for Sink {}
    impl GstObjectImpl for Sink {}
    // 元素实现：元数据与 pad 模板
    impl ElementImpl for Sink {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static META: OnceLock<gst::subclass::ElementMetadata> = OnceLock::new();
            Some(META.get_or_init(|| {
                gst::subclass::ElementMetadata::new(
                    "Private audio",
                    "Sink/Audio",
                    "Owned speaker output",
                    "OpenAI",
                )
            }))
        }
        fn pad_templates() -> &'static [gst::PadTemplate] {
            static PADS: OnceLock<Vec<gst::PadTemplate>> = OnceLock::new();
            PADS.get_or_init(|| {
                // sink pad 接受 F32LE、交织、单声道、8000~384000Hz 的原始音频
                gst::PadTemplate::new(
                    "sink",
                    gst::PadDirection::Sink,
                    gst::PadPresence::Always,
                    &gst::Caps::builder("audio/x-raw")
                        .field("format", "F32LE")
                        .field("layout", "interleaved")
                        .field("channels", 1i32)
                        .field(
                            "rate",
                            gst::IntRange::<i32>::new(/*min*/ 8000, /*max*/ 384000),
                        )
                        .build(),
                )
                .into_iter()
                .collect()
            })
        }
    }
    // BaseSink 实现：设置 caps 与渲染
    impl BaseSinkImpl for Sink {
        fn set_caps(&self, caps: &gst::Caps) -> Result<(), gst::LoggableError> {
            // 必须已绑定写入器
            let writer = self
                .writer
                .get()
                .ok_or_else(|| gst::loggable_error!(gst::CAT_RUST, "speaker not bound"))?;
            let info = audio::AudioInfo::from_caps(caps)
                .map_err(|_| gst::loggable_error!(gst::CAT_RUST, "invalid speaker caps"))?;
            // 校验格式：采样率匹配、单声道、F32LE、交织
            if info.rate() != writer.rate()
                || info.channels() != 1
                || info.format() != audio::AudioFormat::F32le
                || info.layout() != audio::AudioLayout::Interleaved
            {
                return Err(gst::loggable_error!(
                    gst::CAT_RUST,
                    "unsupported speaker format"
                ));
            }
            Ok(())
        }
        fn render(&self, buffer: &gst::Buffer) -> Result<gst::FlowSuccess, gst::FlowError> {
            let writer = self.writer.get().ok_or(gst::FlowError::Error)?;
            (|| {
                // 读取缓冲区字节并循环写入，直到全部写完
                let map = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                let mut bytes = map.as_slice();
                while !bytes.is_empty() {
                    let written = writer.write(bytes).map_err(|_| gst::FlowError::Error)?;
                    bytes = &bytes[written..];
                }
                Ok(gst::FlowSuccess::Ok)
            })()
            // 写入失败时，若仍属当前纪元则标记失败
            .inspect_err(|_| writer.fail_if_current())
        }
        fn unlock(&self) -> Result<(), gst::ErrorMessage> {
            // Flushes cancel blocked writes. Owner-initiated teardown retires
            // this writer's epoch first, so it cannot fail the next session.
            // flush 会取消被阻塞的写入。所有者发起的拆除会先退役此写入器的纪元，
            // 因此它不会让下一个会话失败。
            if let Some(writer) = self.writer.get() {
                writer.fail_if_current();
            }
            self.parent_unlock()
        }
    }
}

// 定义 Sink 包装类型，继承 BaseSink、Element、Object
glib::wrapper! {
    pub struct Sink(ObjectSubclass<imp::Sink>) @extends audio::gst_base::BaseSink, gst::Element, gst::Object;
}

impl Sink {
    // 用给定写入器创建 Sink，并关闭同步与异步相关行为
    pub(super) fn new(writer: PlaybackWriter) -> Self {
        let sink: Self = glib::Object::new();
        assert!(sink.imp().writer.set(writer).is_ok());
        sink.set_sync(false);
        sink.set_async(false);
        sink.set_enable_last_sample(false);
        sink
    }
}

#[cfg(test)]
#[path = "audio_sink_tests.rs"]
mod tests;