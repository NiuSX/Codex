//! Proxy-aware WebSocket connection setup shared by Codex API clients, reusing the HTTP factory's
//! ChatGPT cookie store for secure handshakes.
//!
//! 支持代理感知的 WebSocket 连接建立。

// 引入拨号器模块（负责实际的网络连接建立）
mod dialer;

// 标准库：IO 错误、IP 地址类型、Pin、原子引用计数、任务上下文与轮询结果
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Context;
use std::task::Poll;

// 引入 codex_http_client 中与网络策略、代理路由、TLS 配置相关的类型
use codex_http_client::BuildCustomCaTransportError;
use codex_http_client::HttpClientFactory;
use codex_http_client::NetworkPermit;
use codex_http_client::NetworkPolicyDenied;
use codex_http_client::OutboundProxyRoute;
use codex_http_client::build_rustls_client_config_with_custom_ca;
use futures::FutureExt;
use futures::Sink;
use futures::Stream;
use futures::future::BoxFuture;
use futures::future::Either;
use rustls::ClientConfig;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::net::TcpStream;
use tokio_tungstenite::MaybeTlsStream;
use tokio_tungstenite::WebSocketStream as TungsteniteStream;
use tokio_tungstenite::tungstenite::Error as WebSocketError;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::client::Request;
use tokio_tungstenite::tungstenite::handshake::client::Response;
use tokio_tungstenite::tungstenite::http::Uri;
use tokio_tungstenite::tungstenite::http::header::COOKIE;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

/// Recovers a deterministic policy denial from Tungstenite's I/O error boundary.
/// Callers must preserve this distinction when deciding whether to retry.
/// 从 Tungstenite 的 I/O 错误边界中还原出确定的网络策略拒绝错误。
/// 调用方在决定是否重试时必须保留这一区分。
pub fn network_policy_denial(error: &WebSocketError) -> Option<NetworkPolicyDenied> {
    match error {
        // 若底层是 IO 错误，尝试从中向下转型出 NetworkPolicyDenied
        WebSocketError::Io(error) => error
            .get_ref()?
            .downcast_ref::<NetworkPolicyDenied>()
            .copied(),
        _ => None,
    }
}

/// Connects WebSockets using the outbound proxy policy resolved by application configuration.
///
/// Construct this from the effective [`HttpClientFactory`] rather than selecting proxy behavior at
/// individual call sites. Each connection resolves its destination through that factory before
/// opening a socket.
/// 使用由应用配置解析出的出站代理策略来连接 WebSocket。
/// 应基于有效的 HttpClientFactory 构造本对象，而不是在各个调用点自行选择代理行为。
/// 每个连接在打开套接字之前都会通过该工厂解析其目标地址。
#[derive(Clone)]
pub struct WebSocketConnector {
    http_client_factory: HttpClientFactory,   // HTTP 客户端工厂（提供代理、策略、cookie 等能力）
    tls_config: Option<Arc<ClientConfig>>,    // 可选的 TLS 配置
    tcp_nodelay: TcpNodelay,                  // TCP Nagle 算法开关
}

/// Selects the TLS configuration used for WebSocket connections.
/// 选择 WebSocket 连接所使用的 TLS 配置。
#[derive(Clone)]
pub enum WebSocketTlsMode {
    /// Build an explicit TLS configuration from native roots and configured Codex custom CAs.
    /// 基于系统根证书和配置的 Codex 自定义 CA 构建显式 TLS 配置。
    ExplicitCodexTls,
    /// Use an existing Rustls configuration.
    /// 使用已有的 Rustls 配置。
    Rustls(Arc<ClientConfig>),
    /// Let Tungstenite build its default TLS configuration when the target requires TLS.
    /// 当目标需要 TLS 时，让 Tungstenite 构建其默认的 TLS 配置。
    TungsteniteDefault,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TcpNodelay {
    Default,  // 使用系统默认（启用 Nagle 算法）
    Enabled,  // 禁用 Nagle 算法（降低延迟）
}

impl WebSocketConnector {
    /// Creates a connector using native roots and any configured Codex custom CA bundle.
    /// 使用系统根证书及已配置的 Codex 自定义 CA 包创建一个连接器。
    pub fn new(
        http_client_factory: &HttpClientFactory,
    ) -> Result<Self, BuildCustomCaTransportError> {
        Self::new_with_tls_mode(http_client_factory, WebSocketTlsMode::ExplicitCodexTls)
    }

    /// Creates a connector with the selected WebSocket TLS configuration.
    ///
    /// With [`WebSocketTlsMode::TungsteniteDefault`], HTTPS proxy connections still build Codex
    /// TLS configuration when they establish their proxy tunnel.
    /// 使用选定的 WebSocket TLS 配置创建连接器。
    /// 在 TungsteniteDefault 模式下，当 HTTPS 代理连接建立代理隧道时，仍会构建 Codex 的 TLS 配置。
    pub fn new_with_tls_mode(
        http_client_factory: &HttpClientFactory,
        tls_mode: WebSocketTlsMode,
    ) -> Result<Self, BuildCustomCaTransportError> {
        // 根据 TLS 模式决定是否构建 TLS 配置
        let tls_config = match tls_mode {
            WebSocketTlsMode::ExplicitCodexTls => {
                Some(build_rustls_client_config_with_custom_ca()?)
            }
            WebSocketTlsMode::Rustls(config) => Some(config),
            WebSocketTlsMode::TungsteniteDefault => None,
        };
        Ok(Self {
            http_client_factory: http_client_factory.clone(),
            tls_config,
            tcp_nodelay: TcpNodelay::Default,
        })
    }

    /// Disables Nagle's algorithm for latency-sensitive WebSocket connections.
    /// 为对延迟敏感的 WebSocket 连接禁用 Nagle 算法。
    pub fn with_tcp_nodelay(mut self) -> Self {
        self.tcp_nodelay = TcpNodelay::Enabled;
        self
    }

    /// Reuse the TLS/proxy configuration with a captured credential's account policy.
    /// 复用当前的 TLS/代理配置，但绑定到某个已捕获凭据的账户策略。
    pub fn with_account_binding(&self, policy: &codex_http_client::NetworkPolicy) -> Option<Self> {
        let policy = self
            .http_client_factory
            .network_policy()
            .clone()
            .with_account_binding(policy)?;
        Some(Self {
            http_client_factory: self.http_client_factory.clone().with_network_policy(policy),
            tls_config: self.tls_config.clone(),
            tcp_nodelay: self.tcp_nodelay,
        })
    }

    /// Connects a WebSocket after resolving the request destination through the configured proxy
    /// policy.
    /// 在通过已配置的代理策略解析请求目标之后，建立 WebSocket 连接。
    pub async fn connect(
        &self,
        request: Request,
        config: WebSocketConfig,
    ) -> Result<(WebSocketConnection, Response), WebSocketError> {
        // 异步解析该请求 URI 应走的代理路由
        let route = self
            .http_client_factory
            .resolve_proxy_route_async(request.uri().to_string());
        self.connect_with_route(request, config, route, /*loopback_direct*/ false)
            .await
    }

    /// Connects to a validated loopback destination without consulting proxy settings.
    /// Application destination policy still applies before dialing.
    /// 连接到经过校验的回环目标，且不查询代理设置。
    /// 拨号前仍会应用应用层的目标策略。
    pub async fn connect_loopback_direct(
        &self,
        request: Request,
        config: WebSocketConfig,
    ) -> Result<(WebSocketConnection, Response), WebSocketError> {
        // 校验目标必须是回环地址，否则直接拒绝
        if !is_loopback_destination(request.uri()) {
            return Err(WebSocketError::Io(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "direct WebSocket connections require a loopback destination",
            )));
        }
        self.connect_with_route(
            request,
            config,
            std::future::ready(Ok(OutboundProxyRoute::Direct)), // 强制直连
            /*loopback_direct*/ true,
        )
        .await
    }

    // Build the boxed dial future here so proxy routes and callers share its poll code.
    // 在此构建装箱的拨号 Future，使代理路由与调用方共享同一套轮询代码。
    fn dial(
        &self,
        request: Request,
        config: WebSocketConfig,
        proxy_route: OutboundProxyRoute,
        loopback_direct: bool,
    ) -> BoxFuture<'static, Result<(ConnectionInner, Response), WebSocketError>> {
        // 委托给 dialer 模块完成实际连接
        dialer::connect(
            request,
            config,
            self.tls_config.clone(),
            proxy_route,
            self.tcp_nodelay,
            loopback_direct,
        )
        .boxed()
    }

    // 核心连接逻辑：获取网络许可，注入 cookie，拨号，存储响应 cookie，返回连接
    async fn connect_with_route(
        &self,
        mut request: Request,
        config: WebSocketConfig,
        route: impl std::future::Future<Output = io::Result<OutboundProxyRoute>>,
        loopback_direct: bool,
    ) -> Result<(WebSocketConnection, Response), WebSocketError> {
        let uri = request.uri().clone();
        // 将 URI 解析为 URL，失败则视为无效 WebSocket URL
        let url = url::Url::parse(&uri.to_string()).map_err(|_| {
            WebSocketError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid WebSocket URL",
            ))
        })?;
        // 向网络策略申请该目标地址的网络许可（许可被撤销时会通知）
        let permit = self
            .http_client_factory
            .network_policy()
            .acquire(&url)
            .map_err(policy_error)?;
        let connect = async {
            // 如果请求头没有 COOKIE，则从 HTTP 工厂的 ChatGPT cookie 存储中补充
            if !request.headers().contains_key(COOKIE)
                && let Some(cookies) = self.http_client_factory.chatgpt_cookie_header(&uri)
            {
                request.headers_mut().insert(COOKIE, cookies);
            }
            // 等待代理路由解析完成
            let proxy_route = route.await.map_err(WebSocketError::Io)?;
            // 执行实际拨号
            let result = self
                .dial(request, config, proxy_route, loopback_direct)
                .await;
            // Like HTTP responses, rejected upgrades can also refresh infrastructure cookies.
            // 与 HTTP 响应类似，被拒绝的升级响应也可能刷新基础设施 cookie。
            match &result {
                Ok((_, response)) => self
                    .http_client_factory
                    .store_chatgpt_response_cookies(&uri, response.headers()),
                Err(WebSocketError::Http(response)) => self
                    .http_client_factory
                    .store_chatgpt_response_cookies(&uri, response.headers()),
                Err(_) => {}
            }
            // 从响应头中解析路由亲和性信息
            result.map(|(inner, response)| {
                let routing_affinity = codex_http_client::ChatGptRoutingAffinity::from_response(
                    &uri,
                    response.headers(),
                );
                (inner, response, routing_affinity)
            })
        };
        // 在许可的作用域内执行连接逻辑
        let (inner, response, routing_affinity) =
            permit.run(connect).await.map_err(policy_error)??;
        // 构造连接对象并绑定路由亲和性
        let mut connection = WebSocketConnection::new(inner, permit);
        connection.routing_affinity = routing_affinity;
        Ok((connection, response))
    }
}

// 判断 URI 是否指向回环地址（localhost、127.0.0.1、::1 等）
fn is_loopback_destination(uri: &Uri) -> bool {
    let Some(host) = uri.host() else {
        return false;
    };
    // 去除 IPv6 地址外层的方括号
    let ip_address = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    host.eq_ignore_ascii_case("localhost")
        || ip_address
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// An established WebSocket independent of its direct, proxy, and TLS transport layers.
///
/// This implements [`Stream`] and [`Sink`] so protocol clients can process Tungstenite messages
/// without knowing which concrete network stream route selection produced. Independent revocation
/// waits preserve both task wakers when the stream and sink are split.
/// 一个已建立的 WebSocket 连接，与直连、代理、TLS 等具体传输层无关。
/// 它实现了 Stream 和 Sink，使协议客户端无需关心底层具体的网络流路由。
/// 独立的撤销等待机制在 stream 与 sink 被拆分时仍能保留各自的 waker。
pub struct WebSocketConnection {
    routing_affinity: Option<codex_http_client::ChatGptRoutingAffinity>, // 路由亲和性
    inner: Option<ConnectionInner>,                                      // 底层 WebSocket 流
    permit: NetworkPermit,                                              // 网络许可
    read_revoked: BoxFuture<'static, ()>,                               // 读取方向的撤销通知
    write_revoked: BoxFuture<'static, ()>,                              // 写入方向的撤销通知
    read_terminated: bool,                                              // 读取端是否已终止
}

// 连接方向（读 / 写）
enum ConnectionDirection {
    Read,
    Write,
}

impl std::fmt::Debug for WebSocketConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebSocketConnection")
            .finish_non_exhaustive()
    }
}

impl WebSocketConnection {
    fn new(inner: ConnectionInner, permit: NetworkPermit) -> Self {
        // 为读、写方向各克隆一份许可，以支持独立撤销
        let read_permit = permit.clone();
        let write_permit = permit.clone();
        Self {
            routing_affinity: None,
            inner: Some(inner),
            permit,
            read_revoked: async move { read_permit.revoked().await }.boxed(),
            write_revoked: async move { write_permit.revoked().await }.boxed(),
            read_terminated: false,
        }
    }

    /// The scoped routing cookie from this connection's handshake, never account cookies.
    /// 本次连接握手产生的、作用域限定的路由 cookie，绝不含账户 cookie。
    pub fn routing_affinity(&self) -> Option<&codex_http_client::ChatGptRoutingAffinity> {
        self.routing_affinity.as_ref()
    }

    // 检查网络策略是否被撤销（针对指定方向）
    fn poll_policy(
        &mut self,
        context: &mut Context<'_>,
        direction: ConnectionDirection,
    ) -> Result<(), WebSocketError> {
        let revoked = match direction {
            ConnectionDirection::Read => &mut self.read_revoked,
            ConnectionDirection::Write => &mut self.write_revoked,
        };
        // 若许可检查失败，或撤销通知已就绪，则丢弃底层连接并返回拒绝错误
        if self.permit.check().is_err() || revoked.poll_unpin(context).is_ready() {
            self.inner = None;
            return Err(policy_error(NetworkPolicyDenied::Revoked));
        }
        Ok(())
    }
}

// 将网络策略拒绝错误包装成 WebSocket 的 IO 错误（PermissionDenied）
fn policy_error(denied: NetworkPolicyDenied) -> WebSocketError {
    WebSocketError::Io(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        denied,
    ))
}

impl Stream for WebSocketConnection {
    type Item = Result<Message, WebSocketError>;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let connection = self.get_mut();
        // 读取端已终止则直接返回 None
        if connection.read_terminated {
            return Poll::Ready(None);
        }
        // 检查读取方向的策略
        if let Err(error) = connection.poll_policy(context, ConnectionDirection::Read) {
            connection.read_terminated = true;
            return Poll::Ready(Some(Err(error)));
        }
        // 从底层流读取下一条消息
        let next = match &mut connection.inner {
            Some(stream) => Pin::new(stream).poll_next(context),
            None => Poll::Ready(None),
        };
        // 若流已结束，标记读取端终止
        if matches!(&next, Poll::Ready(None)) {
            connection.read_terminated = true;
        }
        next
    }
}

impl Sink<Message> for WebSocketConnection {
    type Error = WebSocketError;

    fn poll_ready(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Result<(), Self::Error>> {
        let connection = self.get_mut();
        // 写入前检查写入方向的策略
        connection.poll_policy(context, ConnectionDirection::Write)?;
        match &mut connection.inner {
            Some(stream) => Pin::new(stream).poll_ready(context),
            None => Poll::Ready(Err(WebSocketError::ConnectionClosed)),
        }
    }

    fn start_send(self: Pin<&mut Self>, message: Message) -> Result<(), Self::Error> {
        let connection = self.get_mut();
        // 发送前再次检查许可是否有效
        if let Err(error) = connection.permit.check() {
            connection.inner = None;
            return Err(policy_error(error));
        }
        match &mut connection.inner {
            Some(stream) => Pin::new(stream).start_send(message),
            None => Err(WebSocketError::ConnectionClosed),
        }
    }

    fn poll_flush(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Result<(), Self::Error>> {
        let connection = self.get_mut();
        connection.poll_policy(context, ConnectionDirection::Write)?;
        match &mut connection.inner {
            Some(stream) => Pin::new(stream).poll_flush(context),
            None => Poll::Ready(Err(WebSocketError::ConnectionClosed)),
        }
    }

    fn poll_close(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Result<(), Self::Error>> {
        let connection = self.get_mut();
        connection.poll_policy(context, ConnectionDirection::Write)?;
        match &mut connection.inner {
            Some(stream) => Pin::new(stream).poll_close(context),
            None => Poll::Ready(Ok(())),
        }
    }
}

// 底层连接类型：要么是直接基于 TcpStream 的流，要么是基于可代理的异步 IO 的流
pub(crate) type ConnectionInner = Either<
    TungsteniteStream<MaybeTlsStream<TcpStream>>,
    TungsteniteStream<MaybeTlsStream<Box<dyn AsyncIo>>>,
>;

/// Async network I/O carried through optional proxy and target TLS handshakes.
/// 经过可选代理与目标 TLS 握手后承载的异步网络 I/O。
pub(crate) trait AsyncIo: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T> AsyncIo for T where T: AsyncRead + AsyncWrite + Send + Unpin {}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;