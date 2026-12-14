// 引入父模块（super）的全部内容
use super::*;
// 友好断言
use pretty_assertions::assert_eq;

// 测试：时间戳抖动不应累积，而静音会推进时钟
#[tokio::test]
async fn timestamp_jitter_does_not_accumulate_but_mute_advances_the_clock() {
    // 创建音频轨道（只使用发送端）
    let (_, mut track) = AudioTrack::new().unwrap();
    let start = Instant::now();
    // Empty samples exercise the real packetizer without requiring a bound network peer.
    // 空样本会走真实的打包器，但无需绑定网络对端。
    for tick in 0..500 {
        // 每 20ms 发送一次，并叠加 0~1ms 的抖动
        let at = start + Duration::from_millis(tick * 20 + tick % 2);
        track.send(EncodedAudio { data: vec![], at }).await.unwrap();
    }
    // 500 个包 * 20ms = 10 秒，抖动不应累积到结束时间上
    assert_eq!(track.end, Some(start + Duration::from_millis(10_000)));
    // 在 30 秒处发送一个包，时钟应推进到 30.020 秒（而非抖动偏移）
    let at = start + Duration::from_millis(30_007);
    track.send(EncodedAudio { data: vec![], at }).await.unwrap();
    assert_eq!(track.end, Some(start + Duration::from_millis(30_020)));
}