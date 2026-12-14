// 引入父模块（super）的全部内容
use super::*;
// 引入播放器与友好断言
use crate::devices::buffers::Playback;
use pretty_assertions::assert_eq;

// 辅助函数：创建一个处于“活跃”状态（未禁用扬声器）的缓冲区、播放端口与写入器
fn active(rate: u32) -> (Arc<Buffers>, PlaybackPort, PlaybackWriter) {
    let buffers = Arc::new(Buffers::new(rate, rate));
    // 启用扬声器（未禁用）
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ false).unwrap();
    let port = PlaybackPort::new(buffers.clone(), rate);
    let writer = port.writer();
    (buffers, port, writer)
}

// 测试：部分写入会计入样本数，直到设备消费它们为止
#[test]
fn partial_writes_account_for_samples_until_the_device_consumes_them() {
    let (buffers, _, writer) = active(/*rate*/ 48000);
    // 生成 BLOCK + 20 个样本，并转为小端字节序列
    let samples: Vec<_> = (0..BLOCK + 20).map(|i| i as f32 / 512.0).collect();
    let bytes: Vec<_> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
    // 第一次写入应只接受一个完整块的字节数（BLOCK * 4 字节）
    let first = writer.write(&bytes).unwrap();
    assert_eq!(first, BLOCK * 4);
    // 剩余的 20 个样本应被第二次写入接受
    assert_eq!(writer.write(&bytes[first..]).unwrap(), 20 * 4);
    // 校验采样率与已排队样本数
    assert_eq!(
        (writer.rate(), buffers.queued.load(Ordering::Acquire)),
        (48000, (BLOCK + 20) as u32)
    );
    // 通过播放器消费全部样本，应得到与原始样本完全一致的数据
    let mut playback = Playback::default();
    let actual: Vec<_> = (0..samples.len())
        .map(|_| playback.next(&buffers).unwrap())
        .collect();
    assert_eq!(actual, samples);
    // 消费后队列应为空，且再取样本应返回 None
    assert_eq!(buffers.queued.load(Ordering::Acquire), 0);
    assert_eq!(playback.next(&buffers), None);
}

// 测试：抑制（禁用扬声器）会取消正在等待的写入器，且旧的写入器无法恢复
#[test]
fn suppression_cancels_a_full_writer_and_old_writers_cannot_resume() {
    let (buffers, port, writer) = active(/*rate*/ 8000);
    let bytes = vec![0; BLOCK * 4];
    // 先写满若干块（Linux 下写 3 次，其他平台 1 次）使队列达到容量上限
    for _ in 0..if cfg!(target_os = "linux") { 3 } else { 1 } {
        writer.write(&bytes).unwrap();
    }
    // 另起线程尝试继续写入，此时会阻塞等待
    let waiting = std::thread::spawn(move || writer.write(&bytes));
    // 禁用扬声器，应取消正在等待的写入器
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ true).unwrap();
    assert_eq!(waiting.join().unwrap(), Err("speaker writer cancelled"));
    // 获取一个“过期”的写入器，重新启用扬声器后它仍应被取消
    let stale = port.writer();
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ false).unwrap();
    assert_eq!(stale.write(&[0; 4]), Err("speaker writer cancelled"));
    // 播放器不应能取到数据，队列为空
    let mut playback = Playback::default();
    assert_eq!(playback.next(&buffers), None);
    assert_eq!(buffers.queued.load(Ordering::Acquire), 0);
    // 新获取的写入器应能正常写入
    assert_eq!(port.writer().write(&[0; 4]), Ok(4));
}

// 测试：已退役 sink 的失败不会影响下一个扬声器纪元
#[test]
fn retired_sink_failure_cannot_fail_the_next_speaker_epoch() {
    let (buffers, port, writer) = active(/*rate*/ 48_000);
    // 获取扬声器失败门的锁，模拟一次正在进行的纪元切换
    let transition = buffers.speaker_failure_gate.lock().unwrap();
    let (started, ready) = std::sync::mpsc::sync_channel(/*bound*/ 0);
    // 在另一个线程中让旧写入器报告失败
    let failing = std::thread::spawn(move || {
        started.send(()).unwrap();
        writer.fail_if_current();
    });
    ready.recv().unwrap();
    // Hold the same transition gate while retiring the old writer, then let
    // the pending native failure inspect its now-stale epoch.
    // 在退役旧写入器时持有同一个切换门，然后让待处理的
    // 原生失败去检查其现已过期的纪元。
    Buffers::set_disabled(&buffers.speaker, /*disabled*/ true).unwrap();
    drop(transition);
    failing.join().unwrap();
    // 旧纪元的失败不应导致缓冲区失败
    assert!(!buffers.failed.load(Ordering::Acquire));

    // 新纪元中当前写入器报告失败，则应导致缓冲区失败
    buffers.set_speaker_disabled(/*disabled*/ false).unwrap();
    port.writer().fail_if_current();
    assert!(buffers.failed.load(Ordering::Acquire));
}

// 测试：非法样本会导致失败，但消费停滞时会丢弃并恢复
#[test]
fn invalid_samples_fail_but_stalled_consumption_drops_and_resumes() {
    let (buffers, _, writer) = active(/*rate*/ 8000);
    // 写入 NaN 样本应返回“非法扬声器样本”错误
    assert_eq!(
        writer.write(&f32::NAN.to_le_bytes()),
        Err("invalid speaker sample")
    );
    // 写满若干块（Linux 下 3 块，其他平台 1 块）
    let blocks = if cfg!(target_os = "linux") { 3 } else { 1 };
    for _ in 0..blocks {
        writer.write(&vec![0; BLOCK * 4]).unwrap();
    }
    // 队列满时再次写入仍应成功（表示丢弃旧数据并接受新数据）
    assert_eq!(writer.write(&vec![0; BLOCK * 4]), Ok(BLOCK * 4));
    // 排队样本数应仍为写满的块数
    assert_eq!(
        buffers.queued.load(Ordering::Acquire),
        (blocks * BLOCK) as u32
    );
    // 通过播放器消费所有排队样本
    let mut playback = Playback::default();
    for _ in 0..blocks * BLOCK {
        assert!(playback.next(&buffers).is_some());
    }
    // 消费后再次写入应成功，且缓冲区未失败
    assert_eq!(writer.write(&vec![0; BLOCK * 4]), Ok(BLOCK * 4));
    assert!(!buffers.failed.load(Ordering::Acquire));
}