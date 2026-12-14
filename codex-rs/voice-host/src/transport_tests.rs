// 引入外部文件 transport_network_tests.rs 作为子模块 network
#[path = "transport_network_tests.rs"]
mod network;

// 引入父模块（super）的全部内容
use super::*;
// 友好断言
use pretty_assertions::assert_eq;
// 异步通道
use tokio::sync::mpsc;
// WebRTC 数据通道状态枚举
use webrtc::data_channel::RTCDataChannelState;

// 远程事件处理器：将收到的数据通道通过 mpsc 发送，并在 ICE 收集完成时通知
struct RemoteEvents(mpsc::Sender<Arc<dyn DataChannel>>, Arc<Notify>);

// 为 RemoteEvents 实现 PeerConnectionEventHandler
impl PeerConnectionEventHandler for RemoteEvents {
    // 当对端创建数据通道时被调用：把通道发送给测试端
    fn on_data_channel<'a, 'async_trait>(
        &'a self,
        channel: Arc<dyn DataChannel>,
    ) -> BoxFuture<'async_trait, ()>
    where
        'a: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.0.try_send(channel).unwrap();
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
                self.1.notify_one();
            }
        })
    }
}

// 测试：在 UDP 与 TCP 上协商出真实的有序数据通道
#[tokio::test]
async fn negotiates_real_ordered_channel_over_udp_and_tcp() {
    // 使用默认运行时
    check_negotiation(Arc::new(crate::transport_runtime::VoiceRuntime::default())).await;
}

// 测试：在早期丢包与 TCP 连接缓慢的情况下仍能完成协商
#[tokio::test]
async fn negotiates_after_early_packet_loss_and_slow_tcp_connect() {
    // 使用注入延迟/丢包的模拟网络运行时
    check_negotiation(Arc::new(network::DelayedNetwork::default())).await;
}

// 辅助函数：分别在 UDP 与 TCP 下执行一次完整的协商流程并验证结果
async fn check_negotiation(runtime: Arc<dyn webrtc::runtime::Runtime>) {
    // 分别以 UDP（tcp=false）和 TCP（tcp=true）两种传输方式测试
    for tcp in [false, true] {
        // 整个流程最长 30 秒
        timeout(Duration::from_secs(/*secs*/ 30), async {
            // 用于接收对端创建的数据通道
            let (sender, mut channels) = mpsc::channel(/*buffer*/ 1);
            // ICE 收集完成的通知
            let gathered = Arc::new(Notify::new());
            // 配置 SettingEngine（lite 模式）
            let mut settings = webrtc::peer_connection::SettingEngine::default();
            settings.set_lite(/*lite*/ true);
            // 创建音频轨道（本地发送端与远端接收端）
            let (media, mut remote_audio) = crate::audio_track::AudioTrack::new().unwrap();
            // 构建对端 PeerConnection：媒体引擎、SettingEngine、事件处理器
            let builder = PeerConnectionBuilder::new()
                .with_media_engine(media)
                .with_setting_engine(settings)
                .with_handler(Arc::new(RemoteEvents(sender, gathered.clone())));
            // 根据 tcp 标志选择 TCP 或 UDP 传输地址
            let remote = if tcp {
                builder.with_tcp_addrs(vec!["0.0.0.0:0"])
            } else {
                builder.with_udp_addrs(vec!["0.0.0.0:0"])
            }
            .build()
            .await
            .unwrap();
            // 对端添加音频轨道
            remote.add_track(remote_audio.track.clone()).await.unwrap();
            // 创建本地 Transport（使用指定的运行时）
            let mut local = Transport::with_runtime(runtime.clone()).await.unwrap();
            // 本地生成 offer，并转换为 RTCSessionDescription
            let offer = RTCSessionDescription::offer(local.offer().await.unwrap()).unwrap();
            // 对端设置远端描述（offer）
            remote.set_remote_description(offer).await.unwrap();
            // 对端生成 answer
            let answer = remote.create_answer(/*options*/ None).await.unwrap();
            // 对端设置本地描述（answer）
            remote.set_local_description(answer).await.unwrap();
            // 等待 ICE 收集完成
            gathered.notified().await;
            // 取出对端本地描述中的 SDP
            let mut answer = remote.local_description().await.unwrap().sdp;
            // 收集 SDP 中的所有 candidate 行
            let candidates: Vec<_> = answer
                .lines()
                .filter(|line| line.starts_with("a=candidate:"))
                .map(str::to_owned)
                .collect();
            // Normal generated UDP/TCP answers still connect at the admission boundary.
            // 正常生成的 UDP/TCP answer 仍能在准入边界处连接。
            assert!(!candidates.is_empty() && candidates.len() <= MAX_REMOTE_CANDIDATES);
            // 用重复的 candidate 把 answer 填充到最大数量，验证仍能处理
            for _ in candidates.len()..MAX_REMOTE_CANDIDATES {
                answer.push_str(&format!("{}\r\n", candidates[0]));
            }
            // 本地应用 answer
            let outcome = local
                .apply_answer(answer)
                .await
                .unwrap_or_else(|error| panic!("tcp={tcp}: {error}"));
            assert_eq!(outcome, super::AnswerOutcome::Ready);
            // 等待对端创建的数据通道
            let channel = channels.recv().await.unwrap();
            // 校验通道标签为 "oai-events"，且为有序通道
            assert_eq!(
                (
                    channel.label().await.unwrap(),
                    channel.ordered().await.unwrap()
                ),
                ("oai-events".into(), true)
            );
            // 对端再创建一个非预期的通道，本地应将其关闭
            let unexpected = remote
                .create_data_channel("unexpected", /*options*/ None)
                .await
                .unwrap();
            loop {
                match unexpected.poll().await {
                    Some(DataChannelEvent::OnClose) => break,  // 已关闭则退出循环
                    Some(
                        DataChannelEvent::OnOpen
                        | DataChannelEvent::OnClosing
                        | DataChannelEvent::OnBufferedAmountLow
                        | DataChannelEvent::OnBufferedAmountHigh,
                    ) => {}                                    // 其他事件忽略
                    event => panic!("unexpected channel did not close: {event:?}"),
                }
            }
            // 校验通道状态为 Open，且本地 ready 为 true
            assert_eq!(
                (channel.ready_state().await.unwrap(), *local.ready.borrow()),
                (RTCDataChannelState::Open, true)
            );
            // 通过通道发送一条文本消息
            channel.send_text("synthetic sideband event").await.unwrap();
            // 取消音频抑制，准备接收音频
            local.incoming.set_suppressed(/*suppressed*/ false).unwrap();
            let sent = std::time::Instant::now();
            // 对端发送一段编码音频
            remote_audio
                .send(crate::audio_track::EncodedAudio {
                    data: vec![0xf8, 0xff, 0xfe],
                    at: sent,
                })
                .await
                .unwrap();
            // 本地轮询接收音频
            let received = loop {
                if let Some(packet) = local.incoming.take().unwrap() {
                    break packet;
                }
                tokio::time::sleep(Duration::from_millis(/*millis*/ 5)).await;
            };
            // 校验收到的时间戳不早于发送时间
            assert!(received.at >= sent);
            // 校验收到的音频数据尾部与发送内容一致
            assert_eq!(
                &received.as_ref()[received.as_ref().len() - 3..],
                &[0xf8, 0xff, 0xfe]
            );
            // 关闭本地 Transport，并断言 ready 观察者已失效
            local.close().await.unwrap();
            assert!(local.ready.has_changed().is_err());
            // 关闭对端
            remote.close().await.unwrap();
        })
        .await
        .unwrap();
    }
}

// 测试：在修改 peer 状态之前，拒绝过多或非法的 candidate
#[tokio::test]
async fn rejects_excess_or_invalid_candidates_before_mutating_peer() {
    let mut peer = Transport::new().await.unwrap();
    let offer = peer.offer().await.unwrap();
    // 提取 offer 中除 candidate 之外的所有行作为头部
    let header = offer
        .lines()
        .filter(|line| !line.starts_with("a=candidate:"))
        .map(|line| format!("{line}\r\n"))
        .collect::<String>();
    // 分别针对 udp 与 tcp 构造超量 candidate 的 answer
    for transport in ["udp", "tcp"] {
        let mut answer = header.clone();
        // 构造 MAX_REMOTE_CANDIDATES + 1 个 candidate（超过上限）
        for index in 0..=MAX_REMOTE_CANDIDATES {
            let suffix = if transport == "tcp" {
                " tcptype passive"
            } else {
                ""
            };
            answer.push_str(&format!(
                "a=candidate:{index} 1 {transport} 1 192.0.2.1 9 typ host{suffix}\r\n"
            ));
        }
        // 应返回“候选过多”错误
        assert_eq!(
            peer.apply_answer(answer).await,
            Err("too many voice candidates")
        );
        // 且 peer 的远端描述不应被修改
        assert!(peer.connection.remote_description().await.is_none());
    }
    // The budget is global, before duplicate/component/inactive-media filtering.
    // 该配额是全局的，且在去重/组件/非活跃媒体过滤之前生效。
    let candidate = "a=candidate:duplicate 2 udp 1 192.0.2.1 9 typ host\r\n";
    let answer = format!(
        "{header}{}m=application 0 UDP/DTLS/SCTP webrtc-datachannel\r\na=inactive\r\n{}",
        candidate.repeat(16),
        candidate.repeat(17),
    );
    // 即使 candidate 重复，总数超限也应报错
    assert_eq!(
        peer.apply_answer(answer).await,
        Err("too many voice candidates")
    );
    assert!(peer.connection.remote_description().await.is_none());
    // 构造一个格式非法的 candidate
    let answer = format!("{header}{candidate}a=candidate:synthetic-secret-invalid\r\n");
    // 应返回“候选非法”错误
    assert_eq!(
        peer.apply_answer(answer).await,
        Err("invalid voice candidate")
    );
    // peer 的远端描述仍不应被修改
    assert!(peer.connection.remote_description().await.is_none());
    // 关闭 peer
    peer.close().await.unwrap();
}

// 测试：非法的 answer 会被脱敏处理，且 peer 仍能正常关闭
#[tokio::test]
async fn invalid_answer_is_redacted_and_peer_can_close() {
    let mut peer = Transport::new().await.unwrap();
    peer.offer().await.unwrap();
    // 应用一个明显非法的 SDP，应返回脱敏后的错误
    assert_eq!(
        peer.apply_answer("synthetic-secret-invalid-sdp".into())
            .await,
        Err("invalid voice answer")
    );
    // peer 仍可正常关闭
    peer.close().await.unwrap();
}