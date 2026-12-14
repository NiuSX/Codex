// 引入父模块（super）的全部内容
use super::*;
// 友好断言
use pretty_assertions::assert_eq;
// RTP 头与 sansio 协议 trait
use rtc::rtp::header::Header;
use rtc::sansio::Protocol;

// 辅助函数：创建一对入站通道与拦截器（未抑制）
fn pair() -> (Incoming, Ingress) {
    let (incoming, ingress) = Incoming::new();
    incoming.set_suppressed(/*suppressed*/ false).unwrap();
    (incoming, ingress)
}

// 辅助函数：构造一个指定大小、指定到达时间的 RTP 测试包
fn packet(size: usize, at: Instant) -> TaggedPacket {
    TaggedPacket {
        now: at,
        transport: Default::default(),
        message: Packet::Rtp(rtc::rtp::Packet {
            header: Header {
                version: 2,
                payload_type: 111,
                ssrc: 7,
                ..Default::default()
            },
            // 载荷大小为总大小减去 RTP 头（12 字节）
            payload: vec![5; size - 12].into(),
        }),
    }
}

// 测试：到达时间与 RTP 字节经过适配器后保持不变，且不产生上游拷贝
#[test]
fn arrival_and_rtp_bytes_survive_the_adapter_without_an_upstream_copy() {
    let (mut incoming, mut ingress) = pair();
    // 到达时间设为 20ms 前
    let at = Instant::now() - Duration::from_millis(/*millis*/ 20);
    let input = packet(/*size*/ 32, at);
    // 计算期望的序列化 RTP 字节
    let Packet::Rtp(expected) = &input.message else {
        panic!()
    };
    let expected = expected.marshal().unwrap();
    // 送入拦截器处理
    ingress.handle_read(input).unwrap();
    // 取出入站包，校验到达时间与原始字节一致
    let received = incoming.take().unwrap().unwrap();
    assert_eq!((received.at, received.as_ref()), (at, expected.as_ref()));
    // 上游不应再有可读数据
    assert!(ingress.poll_read().is_none());
}

// 测试：包数或字节预算耗尽时丢弃音频，随后又能接受新的包
#[test]
fn exhausted_packet_or_byte_budget_drops_audio_then_accepts_fresh_packets() {
    for size in [32, PACKET_BYTES] {
        let (mut incoming, mut ingress) = pair();
        // 计算在不超过包数与字节上限的情况下可容纳的包数
        let count = PACKETS.min(BYTES / size);
        let mut held = Vec::new();
        // 填满预算
        for _ in 0..count {
            ingress.handle_read(packet(size, Instant::now())).unwrap();
            held.push(incoming.take().unwrap().unwrap());
        }
        // 释放一个包，再补一个，保持预算用满
        drop(held.pop());
        ingress.handle_read(packet(size, Instant::now())).unwrap();
        held.push(incoming.take().unwrap().unwrap());
        // 预算已耗尽：再送入的包应被丢弃
        ingress.handle_read(packet(size, Instant::now())).unwrap();
        assert!(incoming.take().unwrap().is_none());
        // 丢弃不应导致失败状态
        assert!(!incoming.state.failed.load(Ordering::Acquire));
        // 释放全部已持有的包后，应能重新接受新包
        drop(held);
        ingress.handle_read(packet(size, Instant::now())).unwrap();
        assert!(incoming.take().unwrap().is_some());
        // 许可应完全恢复
        assert_eq!(
            (
                incoming.state.packets.available_permits(),
                incoming.state.bytes.available_permits()
            ),
            (PACKETS, BYTES)
        );
    }
}

// 测试：过旧的扬声器包会被丢弃，且不会污染后续的新音频
#[test]
fn old_speaker_packets_are_discarded_without_poisoning_fresh_audio() {
    let (mut incoming, mut ingress) = pair();
    ingress
        .handle_read(packet(/*size*/ 32, Instant::now()))
        .unwrap();
    // 取出刚入队的包，把到达时间改到 2 秒前，模拟旧包
    let mut queued = incoming.receiver.try_recv().unwrap();
    queued.at -= Duration::from_secs(/*secs*/ 2);
    ingress.sender.try_send(queued).unwrap();
    // 旧包应被丢弃
    assert!(incoming.take().unwrap().is_none());
    // 新包应能正常接收
    ingress
        .handle_read(packet(/*size*/ 32, Instant::now()))
        .unwrap();
    assert!(incoming.take().unwrap().is_some());
}

// 测试：抑制会丢弃已排队与在途的旧纪元包
#[test]
fn suppression_discards_queued_and_in_flight_old_epochs() {
    let (mut incoming, mut ingress) = pair();
    // 先送入一个包
    ingress
        .handle_read(packet(/*size*/ 32, Instant::now()))
        .unwrap();
    // 开启抑制
    incoming.set_suppressed(/*suppressed*/ true).unwrap();
    // 抑制期间再送入一个包
    ingress
        .handle_read(packet(/*size*/ 32, Instant::now()))
        .unwrap();
    // 取消抑制
    incoming.set_suppressed(/*suppressed*/ false).unwrap();
    // 旧纪元的包都应被丢弃
    assert!(incoming.take().unwrap().is_none());
    // 新包应能正常接收
    ingress
        .handle_read(packet(/*size*/ 32, Instant::now()))
        .unwrap();
    assert!(incoming.take().unwrap().is_some());
}

// 测试：非法流与超大包会失败，且不返回任何媒体
#[test]
fn invalid_stream_and_oversize_packets_fail_without_returning_media() {
    for size in [32, PACKET_BYTES + 1] {
        let (mut incoming, mut ingress) = pair();
        let mut input = packet(size, Instant::now());
        // 对第一个用例，把载荷类型改为非法的 96
        if size == 32
            && let Packet::Rtp(packet) = &mut input.message
        {
            packet.header.payload_type = 96;
        }
        ingress.handle_read(input).unwrap();
        // 两种情况都应返回“入站音频失败”，且不产出媒体
        assert_eq!(incoming.take().err(), Some("incoming audio failed"));
    }
}