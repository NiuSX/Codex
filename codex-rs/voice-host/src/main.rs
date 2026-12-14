//! Same-build helper lifecycle with privately owned runtime, transport and opt-in local devices.
//! Queued privacy controls take priority over starting another capture batch.
//!
//! 语音宿主的可执行文件入口。

// Non-native helper targets negotiate transport but have no device backend to send audio.
// 非原生目标的 helper 仍会协商传输，但没有设备后端来发送音频。
#[cfg_attr(
    not(any(
        target_os = "macos",
        all(target_os = "linux", target_env = "gnu"),
        all(windows, target_env = "msvc")
    )),
    allow(dead_code)
)]
mod audio_track;
// 在不支持的平台上使用 devices_unavailable.rs 替代 devices 模块
#[cfg_attr(
    not(any(
        target_os = "macos",
        all(target_os = "linux", target_env = "gnu"),
        all(windows, target_env = "msvc")
    )),
    path = "devices_unavailable.rs"
)]
mod devices;
// 其余模块：入站、运行时、服务失败、传输、传输运行时
mod incoming;
mod runtime;
mod service_failure;
mod transport;
mod transport_runtime;

// 标准库：Cell、IO、Write、mpsc 通道、时长
use std::cell::Cell;
use std::io;
use std::io::Write;
use std::sync::mpsc;
use std::time::Duration;

// 引入协议消息、帧编解码、helper 退出阶段与错误类型
use codex_realtime_webrtc::HelperExitStage;
use codex_realtime_webrtc::Message;
use codex_realtime_webrtc::encode_frame;
use codex_realtime_webrtc::read_message;
use service_failure::ServiceFailure;

// 设备服务的轮询间隔（5 毫秒）
const DEVICE_SERVICE_INTERVAL: Duration = Duration::from_millis(/*millis*/ 5);

// 构建版本号：优先使用编译期注入的 STABLE_GIT_COMMIT，否则为 "dev"
const BUILD_COMMIT: &str = match option_env!("STABLE_GIT_COMMIT") {
    Some(commit) => commit,
    None => "dev",
};

// 程序入口
fn main() {
    // 主函数前的进程加固
    codex_process_hardening::pre_main_hardening();
    let mut args = std::env::args_os().skip(/*n*/ 1);
    match (args.next(), args.next()) {
        // 仅接受 --build-commit 参数：打印构建版本号
        (Some(arg), None) if arg == "--build-commit" => println!("{BUILD_COMMIT}"),
        // 无参数：运行 helper 主流程
        (None, None) => {
            let phase = Cell::new(HelperExitStage::ControlSequence);
            if run(&phase, |executor| {
                phase.set(HelperExitStage::Transport);
                executor
                    .block_on(transport::Transport::new())
                    .map_err(io::Error::other)
            })
            .is_err()
            {
                // 失败时按当前阶段对应的退出码退出
                std::process::exit(phase.get().code());
            }
        }
        // 其他参数组合：以退出码 2 退出
        _ => std::process::exit(/*code*/ 2),
    }
}

// helper 主运行逻辑
fn run(
    phase: &Cell<HelperExitStage>,
    start_transport: impl Fn(&tokio::runtime::Runtime) -> io::Result<transport::Transport>,
) -> io::Result<()> {
    // 控制消息通道（容量 1）
    let (sender, receiver) = mpsc::sync_channel(/*bound*/ 1);
    // 启动控制线程：从 stdin 读取消息并转发到通道
    std::thread::Builder::new()
        .name("voice-control".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            loop {
                match read_message(&mut input) {
                    Ok(Some(message)) => {
                        // 通道已满则视为控制队列错误，直接退出
                        if sender.try_send(message).is_err() {
                            std::process::exit(HelperExitStage::ControlQueue.code());
                        }
                    }
                    Ok(None) => break,   // stdin 结束
                    Err(_) => std::process::exit(HelperExitStage::ControlRead.code()),
                }
            }
            drop(sender);
            // Independent of the main worker or a blocked stdout write, including after parent death.
            // 独立于主 worker 或阻塞的 stdout 写入，包括父进程死亡之后。
            std::thread::sleep(Duration::from_secs(/*secs*/ 2));
            std::process::exit(HelperExitStage::ParentGone.code());
        })?;
    // 等待并校验 Hello 消息
    let Ok(hello) = receiver.recv() else {
        return Ok(());
    };
    if hello
        != (Message::Hello {
            protocol: 1,
            build_commit: BUILD_COMMIT.to_owned(),
        })
    {
        return Err(io::Error::other("incompatible voice helper"));
    }
    // 回复 Ready
    phase.set(HelperExitStage::Reply);
    let mut output = io::stdout().lock();
    output.write_all(&encode_frame(&Message::Ready {})?)?;
    output.flush()?;
    // 运行时、传输与设备状态
    let mut runtime = None;
    let executor = tokio::runtime::Runtime::new()?;
    let mut transport: Option<transport::Transport> = None;
    let mut answered = false;
    let mut devices: Option<devices::Devices> = None;
    loop {
        phase.set(HelperExitStage::ControlSequence);
        // 若有设备，则先服务音频（控制优先），否则阻塞等待控制消息
        let message = if let Some(devices) = &mut devices {
            let peer = transport
                .as_mut()
                .ok_or_else(|| io::Error::other("voice peer not started"))?;
            wait_for_control(&receiver, || {
                // Bound one pass to the ingress queue capacity so new media
                // cannot indefinitely postpone a waiting privacy control.
                // 将单次处理限制在入站队列容量内，避免新媒体无限期推迟等待中的隐私控制。
                for _ in 0..64 {
                    phase.set(HelperExitStage::AudioIngress);
                    let Some(packet) = peer.incoming.take().map_err(io::Error::other)? else {
                        break;
                    };
                    phase.set(HelperExitStage::Playout);
                    devices.receive(packet)?;
                }
                phase.set(HelperExitStage::AudioService);
                // 驱动设备服务（处理渲染/采集/发送）
                if let Err(error) = executor.block_on(devices.service(&mut peer.audio)) {
                    // 若为已知的 ServiceFailure，则更新退出阶段
                    if let Some(failure) = error
                        .get_ref()
                        .and_then(|error| error.downcast_ref::<ServiceFailure>())
                    {
                        phase.set(match failure {
                            ServiceFailure::Playout => HelperExitStage::Playout,
                            ServiceFailure::Render => HelperExitStage::Render,
                            ServiceFailure::Capture => HelperExitStage::Capture,
                            ServiceFailure::Device => HelperExitStage::Device,
                            ServiceFailure::Send => HelperExitStage::Send,
                        });
                    }
                    return Err(error);
                }
                Ok(())
            })?
            .ok_or(mpsc::RecvTimeoutError::Disconnected)
        } else {
            receiver
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        };
        // 根据收到的消息构造回复
        let reply = match message {
            Ok(Message::InspectAudio {}) => {
                phase.set(HelperExitStage::InspectAudio);
                // 若已应答且连接已关闭，则报错
                if answered && transport.as_ref().is_none_or(|peer| !*peer.ready.borrow()) {
                    return Err(io::Error::other("voice connection closed"));
                }
                // 取设备音频状态
                Message::AudioState {
                    state: devices
                        .as_ref()
                        .map(devices::Devices::take_state)
                        .transpose()
                        .inspect_err(|_| phase.set(HelperExitStage::Device))?
                        .unwrap_or_default(),
                }
            }
            // 列出设备
            Ok(Message::ListDevices { kind }) => Message::DeviceList {
                devices: devices::list_devices(kind)?,
            },
            // 打开设备（仅当尚未打开、运行时已初始化且已应答）
            Ok(Message::OpenDevices { selection })
                if devices.is_none() && runtime.is_some() && answered =>
            {
                phase.set(HelperExitStage::OpenDevices);
                devices = Some(devices::Devices::open(selection)?);
                Message::DevicesOpened {}
            }
            // 设置音频控制（麦克风静音/扬声器抑制）
            Ok(Message::SetAudioControls { controls }) => {
                phase.set(HelperExitStage::AudioControls);
                let peer = transport
                    .as_ref()
                    .ok_or_else(|| io::Error::other("voice peer not started"))?;
                // 先设置扬声器抑制（入站）
                if controls.speaker_suppressed {
                    peer.incoming
                        .set_suppressed(controls.speaker_suppressed)
                        .map_err(io::Error::other)?;
                }
                // 再设置设备控制
                devices
                    .as_mut()
                    .ok_or_else(|| io::Error::other("audio devices not open"))?
                    .set_controls(controls)?;
                // 取消抑制时再恢复入站
                if !controls.speaker_suppressed {
                    peer.incoming
                        .set_suppressed(controls.speaker_suppressed)
                        .map_err(io::Error::other)?;
                }
                Message::AudioControlsApplied {}
            }
            // 启动传输（仅当尚未启动）
            Ok(Message::StartTransport {}) if transport.is_none() => {
                phase.set(HelperExitStage::Transport);
                let peer = start_transport(&executor)?;
                // 生成并等待 offer SDP
                let sdp = executor.block_on(peer.offer()).map_err(io::Error::other)?;
                transport = Some(peer);
                Message::Offer {
                    sdp: sdp.try_into().map_err(io::Error::other)?,
                }
            }
            // 应用 answer（仅当尚未应答）
            Ok(Message::ApplyAnswer { sdp }) if !answered => {
                phase.set(HelperExitStage::Transport);
                let Some(peer) = transport.as_ref() else {
                    return Err(io::Error::other("voice transport not started"));
                };
                // 应用远端 answer
                let outcome = executor
                    .block_on(peer.apply_answer(sdp.into_sdp()))
                    .map_err(io::Error::other)?;
                if outcome == transport::AnswerOutcome::TimedOut {
                    // The client reaps this helper before considering a fresh negotiation.
                    // 客户端在考虑新一轮协商之前会回收该 helper。
                    output.write_all(&encode_frame(&Message::TransportTimedOut {})?)?;
                    output.flush()?;
                    return Ok(());
                }
                answered = true;
                Message::TransportReady {}
            }
            // 初始化原生运行时
            Ok(Message::InitializeRuntime {}) => {
                phase.set(HelperExitStage::Runtime);
                if runtime.is_some() {
                    return Err(io::Error::other("runtime already initialized"));
                }
                runtime = Some(runtime::Runtime::initialize()?);
                Message::RuntimeReady {}
            }
            // 关闭：释放设备与传输，回复 Closed
            Ok(Message::Close {}) => {
                phase.set(HelperExitStage::Shutdown);
                let _ = devices.take();
                if let Some(mut peer) = transport.take() {
                    executor.block_on(peer.close()).map_err(io::Error::other)?;
                }
                output.write_all(&encode_frame(&Message::Closed {})?)?;
                return output.flush();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            // 收到不应由 helper 处理的消息，视为非法控制序列
            Ok(
                Message::Hello { .. }
                | Message::Ready {}
                | Message::RuntimeReady {}
                | Message::StartTransport {}
                | Message::ApplyAnswer { .. }
                | Message::Offer { .. }
                | Message::TransportReady {}
                | Message::TransportTimedOut {}
                | Message::DeviceList { .. }
                | Message::OpenDevices { .. }
                | Message::DevicesOpened {}
                | Message::AudioControlsApplied {}
                | Message::AudioState { .. }
                | Message::Closed {},
            ) => return Err(io::Error::other("invalid voice control sequence")),
        };
        // 写出回复
        phase.set(HelperExitStage::Reply);
        output.write_all(&encode_frame(&reply)?)?;
        output.flush()?;
    }
}

// Pending privacy controls and shutdown always precede the next capture batch.
// A command arriving after service begins cannot retract an already in-flight packet.
// 待处理的隐私控制与关闭总是先于下一批采集处理。
// 在服务开始之后到达的命令无法撤回已经在途的包。
fn wait_for_control(
    receiver: &mpsc::Receiver<Message>,
    mut service: impl FnMut() -> io::Result<()>,
) -> io::Result<Option<Message>> {
    loop {
        match receiver.recv_timeout(DEVICE_SERVICE_INTERVAL) {
            // 收到控制消息则立即返回
            Ok(message) => return Ok(Some(message)),
            // 通道断开则返回 None
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            // 超时则先执行一次服务回调，再继续等待
            Err(mpsc::RecvTimeoutError::Timeout) => service()?,
        }
    }
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;