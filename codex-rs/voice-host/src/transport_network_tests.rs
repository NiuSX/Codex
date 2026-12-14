//! Exercises real ICE recovery after initial packet loss and slow TCP connection setup.
//! All other runtime behavior, including inbound TCP limits, remains unchanged.
//! 验证在初始丢包与 TCP 连接建立缓慢之后的真实 ICE 恢复能力。
//! 其他所有运行时行为（包括入站 TCP 限制）保持不变。

// 标准库：Future、IO、散布读取缓冲、套接字地址、Pin、原子引用计数、一次性初始化、任务上下文、轮询、时长、时间戳
use std::future::Future;
use std::io;
use std::io::IoSliceMut;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::OnceLock;
use std::task::Context;
use std::task::Poll;
use std::time::Duration;
use std::time::Instant;

// futures 的装箱 Future
use futures::future::BoxFuture;
// webrtc 运行时的各项抽象：定时器、TCP 监听器、TCP 流、UDP 套接字、任务句柄、接收元数据、运行时 trait、发送描述
use webrtc::runtime::AsyncInterval;
use webrtc::runtime::AsyncTcpListener;
use webrtc::runtime::AsyncTcpStream;
use webrtc::runtime::AsyncUdpSocket;
use webrtc::runtime::JoinHandle;
use webrtc::runtime::RecvMeta;
use webrtc::runtime::Runtime;
use webrtc::runtime::Transmit;

// 引入被包装的基础语音运行时（提供入站 TCP 限制等能力）
use crate::transport_runtime::VoiceRuntime;

// 初始网络中断持续时长（3 秒）
const INITIAL_OUTAGE: Duration = Duration::from_secs(/*secs*/ 3);

/// 模拟延迟/丢包网络的运行时：包装 VoiceRuntime，
/// 在初始阶段丢弃 UDP 数据报，并让 TCP 连接建立延迟。
#[derive(Debug, Default)]
pub(super) struct DelayedNetwork {
    inner: VoiceRuntime,                 // 底层真实运行时
    first_send: Arc<OnceLock<Instant>>,  // 记录第一次发送的时间（用于判断是否处于初始中断期）
}

// 为 DelayedNetwork 实现 webrtc 的 Runtime trait
impl Runtime for DelayedNetwork {
    // 派生异步任务：直接委托给内部运行时
    fn spawn(&self, future: BoxFuture<'static, ()>) -> Box<dyn JoinHandle> {
        self.inner.spawn(future)
    }

    // 派生反应器任务：直接委托给内部运行时
    fn spawn_reactor(
        &self,
        reactor_pool_size: usize,
        future: BoxFuture<'static, ()>,
    ) -> Box<dyn JoinHandle> {
        self.inner.spawn_reactor(reactor_pool_size, future)
    }

    // 包装 UDP 套接字：用 LossyUdp 包裹以模拟初始丢包
    fn wrap_udp_socket(&self, socket: std::net::UdpSocket) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        Ok(Arc::new(LossyUdp {
            inner: self.inner.wrap_udp_socket(socket)?,
            first_send: self.first_send.clone(),
        }))
    }

    // 包装 TCP 监听器：直接委托给内部运行时（保持入站 TCP 限制不变）
    fn wrap_tcp_listener(
        &self,
        listener: std::net::TcpListener,
    ) -> io::Result<Arc<dyn AsyncTcpListener>> {
        self.inner.wrap_tcp_listener(listener)
    }

    // 建立 TCP 连接：先睡眠 INITIAL_OUTAGE 模拟慢连接，再真正建立连接
    fn connect_tcp(
        &self,
        remote_addr: SocketAddr,
    ) -> BoxFuture<'_, io::Result<Arc<dyn AsyncTcpStream>>> {
        Box::pin(async move {
            self.inner.sleep(INITIAL_OUTAGE).await;
            self.inner.connect_tcp(remote_addr).await
        })
    }

    // 解析主机名：直接委托给内部运行时
    fn resolve_host<'a>(&'a self, host: &'a str) -> BoxFuture<'a, io::Result<Vec<SocketAddr>>> {
        self.inner.resolve_host(host)
    }

    // 睡眠：直接委托给内部运行时
    fn sleep(&self, duration: Duration) -> BoxFuture<'static, ()> {
        self.inner.sleep(duration)
    }

    // 周期性定时器：直接委托给内部运行时
    fn interval(&self, period: Duration) -> Box<dyn AsyncInterval> {
        self.inner.interval(period)
    }

    // 阻塞运行 Future：直接委托给内部运行时
    fn block_on(&self, future: Pin<Box<dyn Future<Output = ()> + '_>>) {
        self.inner.block_on(future);
    }

    // 让出执行权：直接委托给内部运行时
    fn yield_now(&self) -> BoxFuture<'static, ()> {
        self.inner.yield_now()
    }

    // 运行时名称：直接委托给内部运行时
    fn name(&self) -> &'static str {
        self.inner.name()
    }
}

/// 有损 UDP 套接字：在初始中断期内丢弃发送的数据报，之后恢复正常发送。
#[derive(Debug)]
struct LossyUdp {
    inner: Arc<dyn AsyncUdpSocket>,      // 底层真实 UDP 套接字
    first_send: Arc<OnceLock<Instant>>,  // 第一次发送的时间
}

impl AsyncUdpSocket for LossyUdp {
    // 返回本地地址：直接委托
    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }

    // 返回最大 GSO 分段数：直接委托
    fn max_gso_segments(&self) -> usize {
        self.inner.max_gso_segments()
    }

    // 返回最大 GRO 分段数：直接委托
    fn max_gro_segments(&self) -> usize {
        self.inner.max_gro_segments()
    }

    // 发送数据报：若处于初始中断期，则报告成功但实际丢弃
    fn poll_send(&self, cx: &mut Context<'_>, transmit: &Transmit<'_>) -> Poll<io::Result<usize>> {
        // 若第一次发送尚未记录则记录当前时间；若距第一次发送不足 INITIAL_OUTAGE 则丢弃
        if self.first_send.get_or_init(Instant::now).elapsed() < INITIAL_OUTAGE {
            // Report success but discard the datagram, like loss after leaving the socket.
            // 报告成功但丢弃该数据报，模拟数据报离开套接字后丢失的效果。
            Poll::Ready(Ok(transmit.contents.len()))
        } else {
            // 中断期结束，正常发送
            self.inner.poll_send(cx, transmit)
        }
    }

    // 接收数据报：直接委托给底层套接字
    fn poll_recv(
        &self,
        cx: &mut Context<'_>,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        self.inner.poll_recv(cx, bufs, meta)
    }
}