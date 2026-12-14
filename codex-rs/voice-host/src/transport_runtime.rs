//! Bounds retained inbound TCP streams across one peer's listeners before authentication.
//! Weak references reuse slots after stream ownership ends; other Tokio I/O stays unchanged.
//! 在认证之前，限制单个对端的所有监听器所保留的入站 TCP 流数量。
//! 通过弱引用在流所有权结束后复用槽位；其他 Tokio I/O 行为保持不变。

// 标准库：Future、IO、套接字地址、Pin、原子引用计数、互斥锁、弱引用、时长
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::Weak;
use std::time::Duration;

// futures 的装箱 Future
use futures::future::BoxFuture;
// webrtc 运行时的各项抽象：定时器、TCP 监听器、TCP 流、UDP 套接字、任务句柄、运行时 trait、Tokio 运行时实现
use webrtc::runtime::AsyncInterval;
use webrtc::runtime::AsyncTcpListener;
use webrtc::runtime::AsyncTcpStream;
use webrtc::runtime::AsyncUdpSocket;
use webrtc::runtime::JoinHandle;
use webrtc::runtime::Runtime;
use webrtc::runtime::TokioRuntime;

// 入站 TCP 流数量上限
const MAX_INBOUND_STREAMS: usize = 32;
// 已接受流的集合类型：以弱引用保存，避免延长流的生命周期
type AcceptedStreams = Arc<Mutex<Vec<Weak<dyn AsyncTcpStream>>>>;

/// 语音运行时：在 Tokio 运行时之上增加入站流准入限制。
#[derive(Debug, Default)]
pub(crate) struct VoiceRuntime {
    accepted: AcceptedStreams,
}

// 为 VoiceRuntime 实现 webrtc 的 Runtime trait
impl Runtime for VoiceRuntime {
    // 派生一个异步任务
    fn spawn(&self, future: BoxFuture<'static, ()>) -> Box<dyn JoinHandle> {
        TokioRuntime.spawn(future)
    }

    // 派生一个反应器任务（可指定反应器池大小）
    fn spawn_reactor(
        &self,
        reactor_pool_size: usize,
        future: BoxFuture<'static, ()>,
    ) -> Box<dyn JoinHandle> {
        TokioRuntime.spawn_reactor(reactor_pool_size, future)
    }

    // 包装 UDP 套接字（直接委托给 Tokio 运行时）
    fn wrap_udp_socket(&self, socket: std::net::UdpSocket) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        TokioRuntime.wrap_udp_socket(socket)
    }

    // 包装 TCP 监听器：用 LimitedListener 包裹以施加准入限制
    fn wrap_tcp_listener(
        &self,
        listener: std::net::TcpListener,
    ) -> io::Result<Arc<dyn AsyncTcpListener>> {
        Ok(Arc::new(LimitedListener {
            inner: TokioRuntime.wrap_tcp_listener(listener)?,
            accepted: self.accepted.clone(),
        }))
    }

    // 建立 TCP 连接（直接委托给 Tokio 运行时）
    fn connect_tcp(
        &self,
        remote_addr: SocketAddr,
    ) -> BoxFuture<'_, io::Result<Arc<dyn AsyncTcpStream>>> {
        TokioRuntime.connect_tcp(remote_addr)
    }

    // 解析主机名（直接委托给 Tokio 运行时）
    fn resolve_host<'a>(&'a self, host: &'a str) -> BoxFuture<'a, io::Result<Vec<SocketAddr>>> {
        TokioRuntime.resolve_host(host)
    }

    // 睡眠（直接委托给 Tokio 运行时）
    fn sleep(&self, duration: Duration) -> BoxFuture<'static, ()> {
        TokioRuntime.sleep(duration)
    }

    // 创建周期性定时器（直接委托给 Tokio 运行时）
    fn interval(&self, period: Duration) -> Box<dyn AsyncInterval> {
        TokioRuntime.interval(period)
    }

    // 阻塞运行一个 Future（直接委托给 Tokio 运行时）
    fn block_on(&self, future: Pin<Box<dyn Future<Output = ()> + '_>>) {
        TokioRuntime.block_on(future);
    }

    // 让出执行权（直接委托给 Tokio 运行时）
    fn yield_now(&self) -> BoxFuture<'static, ()> {
        TokioRuntime.yield_now()
    }

    // 运行时名称（直接委托给 Tokio 运行时）
    fn name(&self) -> &'static str {
        TokioRuntime.name()
    }
}

/// 带准入限制的 TCP 监听器：在 accept 时检查并维护已接受流的弱引用集合。
#[derive(Debug)]
struct LimitedListener {
    inner: Arc<dyn AsyncTcpListener>,   // 底层真实的 TCP 监听器
    accepted: AcceptedStreams,          // 共享的已接受流弱引用集合
}

impl AsyncTcpListener for LimitedListener {
    // 接受一个新连接，并执行准入检查
    fn accept(&self) -> BoxFuture<'_, io::Result<(Arc<dyn AsyncTcpStream>, SocketAddr)>> {
        Box::pin(async move {
            // 先由底层监听器接受连接
            let (stream, address) = self.inner.accept().await?;
            let mut accepted = self
                .accepted
                .lock()
                .map_err(|_| io::Error::other("voice TCP admission unavailable"))?;
            // 清理已失效（强引用计数为 0）的弱引用，从而复用槽位
            accepted.retain(|stream| stream.strong_count() > 0);
            // 若已达到上限，则拒绝该连接
            if accepted.len() >= MAX_INBOUND_STREAMS {
                return Err(io::Error::other("voice TCP connection limit reached"));
            }
            // 记录新接受流的弱引用
            accepted.push(Arc::downgrade(&stream));
            Ok((stream, address))
        })
    }

    // 返回监听器的本地地址
    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }
}

#[cfg(test)]
#[path = "transport_runtime_tests.rs"]
mod tests;