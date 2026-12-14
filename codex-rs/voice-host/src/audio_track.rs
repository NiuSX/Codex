//! A single Opus RTP track. Muted capture sends generated silence to keep the peer alive;
//! elapsed time advances in whole packets so capture jitter and mute transitions preserve
//! the receiver's 20 ms source grid without inventing packet loss.
//! 单个 Opus RTP 轨道。静音采集发送生成的静音以保持对端存活；
//! 经过的时间以整包为单位推进，因此采集抖动与静音切换能够保持
//! 接收端的 20 毫秒源网格，而不会凭空制造丢包。

// 标准库：原子引用计数、时长、时间戳
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

// RTC 媒体样本与 RTP 发送端编解码参数、编码参数、编解码类型
use rtc::media::Sample;
use rtc::rtp_transceiver::rtp_sender::RTCRtpCodec;
use rtc::rtp_transceiver::rtp_sender::RTCRtpCodecParameters;
use rtc::rtp_transceiver::rtp_sender::RTCRtpCodingParameters;
use rtc::rtp_transceiver::rtp_sender::RTCRtpEncodingParameters;
use rtc::rtp_transceiver::rtp_sender::RtpCodecKind;
// webrtc 媒体流轨道与静态样本轨道、媒体引擎
use webrtc::media_stream::MediaStreamTrack;
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::peer_connection::MediaEngine;

// Opus 载荷类型
pub(crate) const OPUS_PAYLOAD_TYPE: u8 = 111;
// 发送超时（100 毫秒）
pub(crate) const SEND_TIMEOUT: Duration = Duration::from_millis(/*millis*/ 100);

/// 编码后的音频：数据与对应时间戳。
pub(crate) struct EncodedAudio {
    pub(crate) data: Vec<u8>,
    pub(crate) at: Instant,
}

/// 音频轨道：封装一个静态样本轨道，维护 SSRC、末端时间与静音包缓存。
pub(crate) struct AudioTrack {
    pub(crate) track: Arc<TrackLocalStaticSample>,
    ssrc: u32,
    end: Option<Instant>,
    silence: Option<Vec<u8>>,
}

impl AudioTrack {
    /// 创建媒体引擎与音频轨道，并注册 Opus 编解码器。
    pub(crate) fn new() -> Result<(MediaEngine, Self), &'static str> {
        let ssrc = rand::random();
        let codec = RTCRtpCodec {
            mime_type: "audio/opus".into(),
            clock_rate: 48_000,
            channels: 2,
            sdp_fmtp_line: "minptime=10;useinbandfec=1".into(),
            rtcp_feedback: vec![],
        };
        let mut media = MediaEngine::default();
        // 注册 Opus 编解码器
        media
            .register_codec(
                RTCRtpCodecParameters {
                    rtp_codec: codec.clone(),
                    payload_type: OPUS_PAYLOAD_TYPE,
                },
                RtpCodecKind::Audio,
            )
            .map_err(|_| "failed to register voice codec")?;
        // 创建静态样本轨道
        let track = TrackLocalStaticSample::new(MediaStreamTrack::new(
            "realtime".into(),
            format!("audio-{ssrc}"),
            "microphone".into(),
            RtpCodecKind::Audio,
            vec![RTCRtpEncodingParameters {
                rtp_coding_parameters: RTCRtpCodingParameters {
                    ssrc: Some(ssrc),
                    ..Default::default()
                },
                codec,
                active: true,
                ..Default::default()
            }],
        ))
        .map_err(|_| "failed to create voice track")?;
        Ok((
            media,
            Self {
                track: Arc::new(track),
                ssrc,
                end: None,
                silence: None,
            },
        ))
    }

    /// Send only synthetic silence while muted, never a device or processing buffer.
    /// Reuse the encoded packet and pace it by the same RTP clock as live capture.
    /// 静音期间只发送合成的静音，绝不使用设备或处理缓冲区。
    /// 复用已编码的包，并按与实时采集相同的 RTP 时钟进行节拍控制。
    #[cfg(any(
        target_os = "macos",
        all(target_os = "linux", target_env = "gnu"),
        all(windows, target_env = "msvc")
    ))]
    pub(crate) async fn send_muted_silence(&mut self, at: Instant) -> Result<(), &'static str> {
        // 若该时间戳早于当前末端则忽略
        if self.end.is_some_and(|end| at < end) {
            return Ok(());
        }
        // 惰性编码一个静音包并缓存
        if self.silence.is_none() {
            let mut encoder = opus::Encoder::new(
                /*sample_rate*/ 48_000,
                opus::Channels::Mono,
                opus::Application::Voip,
            )
            .map_err(|_| "failed to create voice silence encoder")?;
            let mut data = vec![0; 1275];
            let len = encoder
                .encode_float(&[0.0; 960], &mut data)
                .map_err(|_| "failed to encode voice silence")?;
            data.truncate(len);
            self.silence = Some(data);
        }
        // 复用缓存的静音包发送
        self.send(EncodedAudio {
            data: self
                .silence
                .as_ref()
                .ok_or("voice silence unavailable")?
                .clone(),
            at,
        })
        .await
    }

    /// 发送一个编码音频帧，必要时以空包推进 RTP 时钟。
    pub(crate) async fn send(&mut self, frame: EncodedAudio) -> Result<(), &'static str> {
        tokio::time::timeout(SEND_TIMEOUT, async {
            let duration = Duration::from_millis(/*millis*/ 20);
            // 计算距上次末端经过的时间
            let elapsed = self
                .end
                .map(|end| frame.at.saturating_duration_since(end))
                .unwrap_or_default();
            // RTP counts audio samples, not callback wall-clock jitter. Skipping
            // fractional packets changes the source grid and causes receivers
            // that assemble fixed-duration frames to reject subsequent audio.
            // RTP 计数的是音频样本，而不是回调的墙钟抖动。跳过零碎的包
            // 会改变源网格，导致按固定时长组帧的接收端拒绝后续音频。
            let skipped = Duration::from_millis(
                (elapsed.as_millis() / duration.as_millis() * duration.as_millis()) as u64,
            );
            // 用空样本包补齐跳过的整包时间（每次最多 1 小时）
            let mut gap = skipped;
            while !gap.is_zero() {
                let duration = gap.min(Duration::from_secs(/*secs*/ 3600));
                self.track
                    .write_sample(
                        self.ssrc,
                        /*payload_type*/ OPUS_PAYLOAD_TYPE,
                        &Sample {
                            // write_sample truncates floating-point seconds to RTP ticks.
                            // Bias empty gaps by 1 ns to keep whole packets exact.
                            // write_sample 会把浮点秒截断为 RTP 刻度。
                            // 为空间隙加 1 纳秒偏置，使整包时间保持精确。
                            duration: duration + Duration::from_nanos(/*nanos*/ 1),
                            ..Default::default()
                        },
                        &[],
                    )
                    .await
                    .map_err(|_| "failed to advance voice clock")?;
                gap -= duration;
            }
            // 写入实际的音频样本
            self.track
                .write_sample(
                    self.ssrc,
                    /*payload_type*/ OPUS_PAYLOAD_TYPE,
                    &Sample {
                        data: frame.data.into(),
                        duration,
                        ..Default::default()
                    },
                    &[],
                )
                .await
                .map_err(|_| "failed to send voice audio")?;
            // 更新末端时间
            self.end = Some(self.end.unwrap_or(frame.at) + skipped + duration);
            Ok(())
        })
        .await
        .map_err(|_| "voice audio sender stalled")?
    }
}

#[cfg(test)]
#[path = "audio_track_tests.rs"]
mod tests;