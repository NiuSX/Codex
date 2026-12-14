//! Verify control-first capture servicing and the real parent-loss watchdog during blocked startup.
//! 验证“控制优先”的采集服务顺序，以及阻塞启动期间真实的父进程丢失看门狗。

// 引入父模块（super）的全部内容
use super::*;
// 标准库：子进程标准 IO 配置
use std::process::Stdio;

// 友好断言
use pretty_assertions::assert_eq;
// tokio 的异步读取/写入扩展，以及异步命令与超时
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::timeout;

// 子进程在启动阻塞时向 stderr 写入的标记
const STARTUP_BLOCKED: &[u8] = b"voice startup blocked\n";
// 用于标识“看门狗测试子进程”的环境变量
const CHILD_ENV: &str = "CODEX_VOICE_WATCHDOG_TEST_CHILD";

// 测试：排队中的隐私控制消息与 Close 应优先于采集服务被处理
#[test]
fn queued_privacy_controls_and_close_precede_capture_service() {
    // 分别测试“设置音频控制”与“关闭”两种消息
    for message in [
        Message::SetAudioControls {
            controls: codex_realtime_webrtc::AudioControls {
                microphone_muted: true,
                speaker_suppressed: true,
            },
        },
        Message::Close {},
    ] {
        let expected = encode_frame(&message).unwrap();
        // 创建一个有界通道（容量 1），并推入该消息
        let (sender, receiver) = mpsc::sync_channel(/*bound*/ 1);
        sender.send(message).unwrap();
        // 等待控制消息被取出：若先处理采集则 panic
        let next = wait_for_control(&receiver, || panic!("capture preceded queued control"))
            .unwrap()
            .unwrap();
        // 取出的消息应与推入的消息编码一致
        assert_eq!(encode_frame(&next).unwrap(), expected);
        // 丢弃发送端，模拟父进程丢失
        drop(sender);
        // 父进程丢失后，等待控制消息应返回 None（表示通道已关闭）
        assert!(
            wait_for_control(&receiver, || panic!("capture after parent loss"))
                .unwrap()
                .is_none()
        );
    }
}

// 测试：空闲服务在进入下一批处理之前会重新检查控制消息
#[test]
fn idle_service_rechecks_controls_before_another_batch() {
    let (sender, receiver) = mpsc::sync_channel(/*bound*/ 1);
    let mut services = 0;
    // 在服务回调中发送一条 Close 消息，并统计服务调用次数
    let next = wait_for_control(&receiver, || {
        services += 1;
        sender.send(Message::Close {}).unwrap();
        Ok(())
    })
    .unwrap()
    .unwrap();
    // 应取到 Close 消息，且服务回调只被调用一次
    assert_eq!(next, Message::Close {});
    assert_eq!(services, 1);
}

// 测试：阻塞启动的子进程 fixture（仅在被父测试以子进程方式拉起时执行）
#[test]
#[ignore = "subprocess fixture for the parent-loss watchdog test"]
fn blocked_startup_fixture() {
    // 只有在设置了子进程环境变量时才真正运行
    if std::env::var_os(CHILD_ENV).as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }
    // 运行 helper，并在传输启动时阻塞：向 stderr 写入标记后永久 park
    run(&Cell::new(HelperExitStage::Transport), |_| {
        io::stderr().write_all(STARTUP_BLOCKED)?;
        io::stderr().flush()?;
        loop {
            std::thread::park();
        }
    })
    .unwrap();
}

// 测试：当传输启动被阻塞时，父进程管道丢失会终止 helper 子进程
#[tokio::test]
async fn parent_pipe_loss_terminates_helper_with_blocked_transport_startup() {
    // 整个测试最长 10 秒
    timeout(Duration::from_secs(/*secs*/ 10), async {
        // 以子进程方式重新运行当前测试可执行文件，并只执行 blocked_startup_fixture
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::blocked_startup_fixture",
                "--ignored",
                "--nocapture",
            ])
            .env(CHILD_ENV, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        // 向子进程发送 Hello 帧
        input
            .write_all(
                &encode_frame(&Message::Hello {
                    protocol: 1,
                    build_commit: BUILD_COMMIT.to_owned(),
                })
                .unwrap(),
            )
            .await
            .unwrap();
        let expected = encode_frame(&Message::Ready {}).unwrap();
        let mut prefix = Vec::new();
        // libtest writes a short harness prefix before the helper's framed output.
        // libtest 会在 helper 的帧输出之前写入一小段测试框架前缀。
        while !prefix.ends_with(&expected) {
            assert!(prefix.len() < 512, "missing helper ready frame");
            prefix.push(child.stdout.as_mut().unwrap().read_u8().await.unwrap());
        }
        // 收到 Ready 后，发送 StartTransport 命令
        input
            .write_all(&encode_frame(&Message::StartTransport {}).unwrap())
            .await
            .unwrap();
        // 等待子进程在 stderr 上写入“启动阻塞”标记
        let mut marker = vec![0; STARTUP_BLOCKED.len()];
        child
            .stderr
            .as_mut()
            .unwrap()
            .read_exact(&mut marker)
            .await
            .unwrap();
        assert_eq!(marker, STARTUP_BLOCKED);
        // 此时子进程应仍在运行（未退出）
        assert!(child.try_wait().unwrap().is_none());
        // 关闭父进程的 stdin，模拟父进程管道丢失
        drop(input);
        // 等待子进程退出并收集输出
        let output = child.wait_with_output().await.unwrap();
        // 子进程应以 ParentGone 阶段对应的退出码退出
        assert_eq!(
            output.status.code(),
            Some(HelperExitStage::ParentGone.code())
        );
        // 退出时 stdout 与 stderr 均应为空
        assert_eq!((output.stdout, output.stderr), (vec![], vec![]));
    })
    .await
    .unwrap();
}