//! Owns one WebRTC peer and ordered event channel; the helper runtime bounds their lifetime.
//! Raw upstream errors and data messages are discarded; typed events use the existing sideband.
//! Candidate admission is bounded before an answer can mutate the peer or start ICE work.
//! Remotely opened channels are rejected; only the locally created event channel is used.
//! 拥有一个 WebRTC 对端及有序事件通道；辅助运行时会约束其生命周期。
//! 上游原始错误与数据消息会被丢弃；带类型的事件走已有的 sideband。
//! 候选者准入在 answer 修改 peer 或启动 ICE 工作之前就已受限。
//! 远端打开的通道会被拒绝；只使用本地创建的事件通道。

// 标准库：集合、原子引用计数、时长
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

// futures 的装箱 Future
use futures::future::BoxFuture;
// tokio 的通知、watch 通道、任务句柄与超时
use tokio::sync::Notify;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;
// webrtc 的数据通道、数据通道事件、PeerConnection 及相关类型
use webrtc::data_channel::DataChannel;
use webrtc::data_channel::DataChannelEvent;
use webrtc::peer_connection::PeerConnection;
use webrtc::peer_connection::PeerConnectionBuilder;
use webrtc::peer_connection::PeerConnectionEventHandler;
use webrtc::peer_connection::RTCIceCandidateInit;
use webrtc::peer_connection::RTCIceGatheringState;
use webrtc::peer_connection::RTCSessionDescription;

// 协商/等待的最长时间（15 秒）
const WAIT: Duration = Duration::from_secs(/*secs*/ 15);
// 远端候选者数量上限
const MAX_REMOTE_CANDIDATES: usize = 32;
// 本模块使用的 Result 别名，错误为静态字符串
type Result<T> = std::result::Result<T, &'static str>;

// 事件处理器：持有 ICE 收集完成的通知器
struct Events(Arc<Notify>);

// The upstream trait requires async-trait's boxed-future ABI.
// 上游 trait 要求使用 async-trait 的装箱 Future ABI。
impl PeerConnectionEventHandler for Events {
    // 当远端创建数据通道时被调用：本地主动关闭它（只允许本地创建的事件通道）
    fn on_data_channel<'a, 'async_trait>(
        &'a self,
        channel: Arc<dyn DataChannel>,
    ) -> BoxFuture<'async_trait, ()>
    where
        'a: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            // Locally created channels do not invoke this callback.
            // 本地创建的通道不会触发此回调，因此这里收到的都是远端通道，直接关闭。
            let _ = channel.close().await;
        })
    }

    // 当 ICE 收集状态变化时被调用：收集完成则通知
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

/// answer 应用的结果。
#[derive(Debug, PartialEq)]
pub(crate) enum AnswerOutcome {
    Ready,    // 已就绪
    TimedOut, // 超时
}

/// 传输层：拥有一个 WebRTC 对端、事件通道与相关状态。
pub(crate) struct Transport {
    pub(crate) incoming: crate::incoming::Incoming,   // 入站音频/数据
    pub(crate) audio: crate::audio_track::AudioTrack, // 音频轨道
    connection: Arc<dyn PeerConnection>,              // WebRTC 对端连接
    gathered: Arc<Notify>,                            // ICE 收集完成通知
    observer: JoinHandle<()>,                         // 监听事件通道状态的异步任务
    pub(crate) ready: watch::Receiver<bool>,          // 事件通道是否就绪
}

impl Transport {
    /// 使用默认语音运行时创建 Transport。
    pub(crate) async fn new() -> Result<Self> {
        Self::with_runtime(Arc::new(crate::transport_runtime::VoiceRuntime::default())).await
    }

    /// 使用指定运行时创建 Transport。
    async fn with_runtime(runtime: Arc<dyn webrtc::runtime::Runtime>) -> Result<Self> {
        // 创建音频轨道（本地发送端与音频对象）
        let (media, audio) = crate::audio_track::AudioTrack::new()?;
        // 创建入站通道（接收端与拦截器）
        let (incoming, ingress) = crate::incoming::Incoming::new();
        let gathered = Arc::new(Notify::new());
        // Upstream defaults exhaust checks after 1.4s, including checks sent before
        // a TCP connection exists. Keep probing throughout our negotiation deadline.
        // 上游默认在 1.4 秒后耗尽检查次数（包括 TCP 连接建立前发送的检查）。
        // 因此在整个协商截止时间内持续探测。
        let check_interval = Duration::from_millis(/*millis*/ 200);
        let attempts = u16::try_from(WAIT.as_millis() / check_interval.as_millis())
            .map_err(|_| "invalid voice ICE attempt budget")?;
        let mut settings = webrtc::peer_connection::SettingEngine::default();
        settings.set_ice_connection_attempts(Some(check_interval), Some(attempts));
        // 构建 PeerConnection：拦截器、媒体引擎、运行时、SettingEngine、事件处理器、
        // UDP/TCP 地址、数据通道缓冲区大小等
        let connection: Arc<dyn PeerConnection> = Arc::new(
            PeerConnectionBuilder::new()
                .with_interceptor_registry(rtc::interceptor::Registry::from(ingress))
                .with_media_engine(media)
                .with_runtime(runtime)
                .with_setting_engine(settings)
                .with_handler(Arc::new(Events(gathered.clone())))
                .with_udp_addrs(vec!["0.0.0.0:0", "[::]:0"])
                .with_tcp_addrs(vec!["0.0.0.0:0", "[::]:0"])
                .with_data_channel_send_buffer_limit(/*bytes*/ 64 * 1024)
                .with_sctp_receive_buffer_size(/*size*/ 64 * 1024)
                .build()
                .await
                .map_err(|_| "failed to create voice peer")?,
        );
        // 将音频轨道添加到 PeerConnection
        if connection.add_track(audio.track.clone()).await.is_err() {
            let _ = timeout(Duration::from_secs(/*secs*/ 2), connection.close()).await;
            return Err("failed to attach voice track");
        }
        // 创建本地事件数据通道 "oai-events"
        let channel = match connection
            .create_data_channel("oai-events", /*options*/ None)
            .await
        {
            Ok(channel) => channel,
            Err(_) => {
                let _ = timeout(Duration::from_secs(/*secs*/ 2), connection.close()).await;
                return Err("failed to create voice event channel");
            }
        };
        // 创建 watch 通道用于发布事件通道的就绪状态
        let (sender, ready) = watch::channel(false);
        // 启动观察任务，监听数据通道事件并更新就绪状态
        let observer = tokio::spawn(async move {
            while let Some(event) = channel.poll().await {
                match event {
                    DataChannelEvent::OnOpen => {
                        sender.send_replace(true);
                    }
                    DataChannelEvent::OnError
                    | DataChannelEvent::OnClosing
                    | DataChannelEvent::OnClose => break,
                    DataChannelEvent::OnMessage(_)
                    | DataChannelEvent::OnBufferedAmountLow
                    | DataChannelEvent::OnBufferedAmountHigh => {}
                }
            }
            sender.send_replace(false);
        });
        Ok(Self {
            incoming,
            audio,
            connection,
            gathered,
            observer,
            ready,
        })
    }

    /// 生成 offer 并等待 ICE 候选收集完成，返回 SDP 字符串。
    pub(crate) async fn offer(&self) -> Result<String> {
        timeout(WAIT, async {
            let offer = self
                .connection
                .create_offer(/*options*/ None)
                .await
                .map_err(|_| "failed to create voice offer")?;
            self.connection
                .set_local_description(offer)
                .await
                .map_err(|_| "failed to set voice offer")?;
            // 等待 ICE 候选收集完成
            self.gathered.notified().await;
            self.connection
                .local_description()
                .await
                .map(|offer| offer.sdp)
                .ok_or("missing voice offer")
        })
        .await
        .map_err(|_| "timed out gathering voice candidates")?
    }

    /// 应用远端 answer SDP，返回协商结果。
    pub(crate) async fn apply_answer(&self, sdp: String) -> Result<AnswerOutcome> {
        // 解析 answer SDP
        let answer = RTCSessionDescription::answer(sdp).map_err(|_| "invalid voice answer")?;
        let parsed = answer.unmarshal().map_err(|_| "invalid voice answer")?;
        let mut seen = HashSet::new();
        let mut candidates = Vec::new();
        // Count all occurrences, including duplicates and other components/media sections.
        // set_remote_description itself installs ICE candidates, so validate before that call.
        // 统计所有出现次数（包括重复项、其他组件与媒体段）。
        // set_remote_description 本身会安装 ICE 候选，因此必须在该调用之前完成校验。
        for (index, attribute) in parsed
            .media_descriptions
            .iter()
            .flat_map(|media| &media.attributes)
            .filter(|attribute| attribute.key == "candidate")
            .enumerate()
        {
            // 超过候选上限则拒绝
            if index >= MAX_REMOTE_CANDIDATES {
                return Err("too many voice candidates");
            }
            let candidate = attribute
                .value
                .as_deref()
                .ok_or("invalid voice candidate")?;
            // 解析候选，失败则视为非法
            let parsed = rtc::ice::candidate::unmarshal_candidate(candidate)
                .map_err(|_| "invalid voice candidate")?;
            // 只取 component 为 1 且未重复的候选
            if parsed.component() == 1 && seen.insert(candidate) {
                candidates.push(RTCIceCandidateInit {
                    candidate: format!("candidate:{candidate}"),
                    ..Default::default()
                });
            }
        }
        timeout(WAIT, async {
            // 设置远端描述
            self.connection
                .set_remote_description(answer)
                .await
                .map_err(|_| "failed to apply voice answer")?;
            // The async driver requires explicit candidates to start TCP dialing,
            // even when they were bundled in the non-trickle answer.
            // 异步驱动需要显式添加候选才能开始 TCP 拨号，即使它们已包含在非 trickle 的 answer 中。
            for candidate in candidates {
                self.connection
                    .add_ice_candidate(candidate)
                    .await
                    .map_err(|_| "failed to apply voice candidate")?;
            }
            // 等待事件通道就绪
            self.ready
                .clone()
                .wait_for(|ready| *ready)
                .await
                .map(|_| ())
                .map_err(|_| "voice event channel closed")
        })
        .await
        .map_or(Ok(AnswerOutcome::TimedOut), |result| {
            result.map(|()| AnswerOutcome::Ready)
        })
    }

    /// 关闭 Transport：中止观察任务并关闭 PeerConnection。
    pub(crate) async fn close(&mut self) -> Result<()> {
        self.observer.abort();
        let _ = (&mut self.observer).await;
        timeout(Duration::from_secs(/*secs*/ 2), self.connection.close())
            .await
            .map_err(|_| "timed out closing voice peer")?
            .map_err(|_| "failed to close voice peer")
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        // 中止观察任务
        self.observer.abort();
        // The helper owns the runtime: destroying it cancels all remaining peer tasks.
        // 辅助运行时会拥有运行时：销毁它会取消所有剩余的 peer 任务。
    }
}

#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;