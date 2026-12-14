// 标准库：双端队列、Future、IO、套接字地址、原子引用计数、时长
use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

// 引入出站代理路由（以及 Windows 专用的代理 TLS 与代理连接辅助函数）
use codex_http_client::OutboundProxyRoute;
#[cfg(windows)]
use codex_http_client::WindowsProxyTls;
use codex_http_client::build_rustls_client_config_with_custom_ca;
#[cfg(windows)]
use codex_http_client::connect_windows_proxy;
// futures 的 Stream 扩展与无序 Future 集合
use futures::StreamExt;
use futures::stream::FuturesUnordered;
// rustls 客户端配置与服务器名类型
use rustls::ClientConfig;
use rustls::pki_types::ServerName;
// tokio 的 TCP 流与时间相关工具
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio::time::sleep_until;
// tokio-rustls 的 TLS 连接器
use tokio_rustls::TlsConnector;
// tungstenite 的 TLS 连接器、客户端握手辅助函数、代理连接辅助函数与错误类型
use tokio_tungstenite::Connector;
use tokio_tungstenite::client_async_tls_with_config;
use tokio_tungstenite::connect_async_tls_with_config;
use tokio_tungstenite::proxy::connect_via_proxy;
use tokio_tungstenite::tungstenite::Error as WebSocketError;
use tokio_tungstenite::tungstenite::error::TlsError;
use tokio_tungstenite::tungstenite::error::UrlError;
use tokio_tungstenite::tungstenite::handshake::client::Request;
use tokio_tungstenite::tungstenite::handshake::client::Response;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::proxy::ProxyConfig;
#[cfg(windows)]
use tokio_tungstenite::tungstenite::proxy::ProxyScheme;

// 引入本模块上层定义的抽象 IO、底层连接类型与 TCP_NODELAY 开关
use crate::AsyncIo;
use crate::ConnectionInner;
use crate::TcpNodelay;

// Happy Eyeballs 算法中，备用地址族的启动延迟
const HAPPY_EYEBALLS_DELAY: Duration = Duration::from_millis(250);

/// 建立 WebSocket 连接（考虑代理、TLS、TCP_NODELAY 与回环直连等选项）。
pub(crate) async fn connect(
    request: Request,
    config: WebSocketConfig,
    tls_config: Option<Arc<ClientConfig>>,
    proxy_route: OutboundProxyRoute,
    tcp_nodelay: TcpNodelay,
    loopback_direct: bool,
) -> Result<(ConnectionInner, Response), WebSocketError> {
    // 是否禁用 Nagle 算法
    let disable_nagle = tcp_nodelay == TcpNodelay::Enabled;
    // 根据代理路由决定后续连接方式；若走默认传输则直接返回
    let proxy_url = match proxy_route {
        OutboundProxyRoute::TransportDefault => {
            // The workspace enables tokio-tungstenite's `proxy` feature, so its default dialer
            // resolves HTTP_PROXY, HTTPS_PROXY, ALL_PROXY, and NO_PROXY before opening the socket.
            // 工作区启用了 tokio-tungstenite 的 proxy 特性，其默认拨号器会在打开套接字前解析
            // HTTP_PROXY、HTTPS_PROXY、ALL_PROXY 与 NO_PROXY 等环境变量。
            let (stream, response) = connect_async_tls_with_config(
                request,
                Some(config),
                disable_nagle,
                tls_config.map(Connector::Rustls),
            )
            .await?;
            return Ok((ConnectionInner::Left(stream), response));
        }
        OutboundProxyRoute::Direct => None,                    // 直连，无代理
        OutboundProxyRoute::Proxy {
            url,
            no_proxy: None,
        } => Some(url),                                        // 明确走代理
        // Use the explicit CONNECT path so it can retry a proxy 407.
        // 使用显式的 CONNECT 路径，以便在代理返回 407 时进行重试（仅 Windows 且条件匹配时）。
        #[cfg(windows)]
        OutboundProxyRoute::Proxy {
            url,
            no_proxy: Some(_),
        } if matches!(
            (ProxyConfig::from_env(request.uri()), ProxyConfig::parse(&url)),
            (Ok(Some(selected)), Ok(route))
                if selected.scheme == ProxyScheme::Http
                    && selected.auth.is_none()
                    && selected == route
        ) =>
        {
            Some(url)
        }
        OutboundProxyRoute::Proxy {
            url,
            no_proxy: Some(_),
        } => {
            // Let Tungstenite apply its complete NO_PROXY semantics. Its environment parser does
            // not accept HTTPS proxy URLs, but that error occurs only after it decides the target
            // is not bypassed, so retry that case through the explicit TLS-to-proxy path below.
            // 让 Tungstenite 应用完整的 NO_PROXY 语义。其环境解析器不接受 HTTPS 代理 URL，
            // 但该错误只在判定目标未被绕过之后才会出现，因此对这种情况改走下方显式的 TLS 到代理路径重试。
            match connect_async_tls_with_config(
                request.clone(),
                Some(config),
                disable_nagle,
                tls_config.clone().map(Connector::Rustls),
            )
            .await
            {
                Ok((stream, response)) => {
                    return Ok((ConnectionInner::Left(stream), response));
                }
                Err(WebSocketError::Url(UrlError::UnsupportedProxyScheme)) => Some(url),
                Err(error) => return Err(error),
            }
        }
    };

    // 根据 proxy_url 是否存在，分别建立直连流或经代理的流
    let stream: Box<dyn AsyncIo> = match proxy_url {
        None => {
            // 直连：解析主机与端口后建立 TCP 连接
            let host = websocket_host(&request)?;
            let port = websocket_port(&request)?;
            let address = host_port(host, port);
            let stream = if loopback_direct {
                // 回环直连模式：仅允许回环地址
                connect_loopback_tcp(address, tcp_nodelay).await
            } else {
                connect_tcp(address, tcp_nodelay).await
            }
            .map_err(WebSocketError::Io)?;
            Box::new(stream)
        }
        Some(url) => {
            // 经代理：先解析代理端点，再建立到代理的 TCP 连接（可能对代理本身使用 TLS）
            let proxy = ProxyEndpoint::parse(&url)?;
            let host = websocket_host(&request)?;
            let port = websocket_port(&request)?;
            let stream = connect_tcp(proxy.config.authority(), tcp_nodelay)
                .await
                .map_err(WebSocketError::Io)?;
            let stream: Box<dyn AsyncIo> = if proxy.tls {
                // 代理使用 HTTPS：需要对代理服务器进行 TLS 握手
                let proxy_tls_config = match &tls_config {
                    Some(tls_config) => Arc::clone(tls_config),
                    None => build_rustls_client_config_with_custom_ca()
                        .map_err(|error| WebSocketError::Io(error.into()))?,
                };
                let server_name = ServerName::try_from(proxy.config.host.clone())
                    .map_err(|_| WebSocketError::Tls(TlsError::InvalidDnsName))?;
                let stream = TlsConnector::from(proxy_tls_config)
                    .connect(server_name, stream)
                    .await
                    .map_err(WebSocketError::Io)?;
                Box::new(stream)
            } else {
                Box::new(stream)
            };
            // 通过代理建立到目标的隧道
            match connect_via_proxy(stream, &proxy.config, host, port).await {
                Ok(stream) => stream,
                #[cfg(windows)]
                Err(WebSocketError::Url(UrlError::ProxyConnect(message)))
                    if proxy.config.scheme == ProxyScheme::Http
                        && proxy.config.auth.is_none()
                        && message == "HTTP CONNECT failed with status 407" =>
                {
                    // Reconnect so curl can authenticate the proxy tunnel.
                    // 重新连接，让 curl 完成代理隧道的认证（仅 Windows）。
                    let target = url::Url::parse(&request.uri().to_string())
                        .map_err(|_| WebSocketError::Url(UrlError::UnsupportedUrlScheme))?;
                    Box::new(
                        connect_windows_proxy(
                            &url,
                            &target,
                            tls_config
                                .clone()
                                .map_or(WindowsProxyTls::Default, WindowsProxyTls::Custom),
                        )
                        .await
                        .map_err(WebSocketError::Io)?,
                    )
                }
                Err(error) => return Err(error),
            }
        }
    };

    // 在已建立的流上完成 WebSocket 客户端握手（可能还有到目标的 TLS）
    let (stream, response) = client_async_tls_with_config(
        request,
        stream,
        Some(config),
        tls_config.map(Connector::Rustls),
    )
    .await?;
    Ok((ConnectionInner::Right(stream), response))
}

/// 代理端点：包含代理配置与其是否使用 TLS。
#[derive(Debug, PartialEq, Eq)]
struct ProxyEndpoint {
    config: ProxyConfig,
    tls: bool,
}

impl ProxyEndpoint {
    /// 解析代理 URL 字符串，得到代理配置与是否启用 TLS。
    fn parse(url: &str) -> Result<Self, WebSocketError> {
        let mut parsed_url = url::Url::parse(url).map_err(|_| invalid_proxy_config())?;
        let tls = parsed_url.scheme() == "https";
        if tls {
            // Capture the HTTPS default before changing schemes: `Url` normalizes default ports,
            // so setting 443 before rewriting to HTTP would discard it and later imply port 80.
            // 在修改协议之前捕获 HTTPS 的默认端口：Url 会规范化默认端口，
            // 若先设置 443 再改写为 HTTP，则 443 会被丢弃，随后错误地隐含为 80 端口。
            let port = parsed_url
                .port_or_known_default()
                .ok_or_else(invalid_proxy_config)?;
            parsed_url
                .set_scheme("http")
                .map_err(|_| invalid_proxy_config())?;
            parsed_url
                .set_port(Some(port))
                .map_err(|_| invalid_proxy_config())?;
        }
        let config = ProxyConfig::parse(parsed_url.as_str()).map_err(|error| match error {
            WebSocketError::Url(UrlError::UnsupportedProxyScheme) => error,
            _ => invalid_proxy_config(),
        })?;
        Ok(Self { config, tls })
    }
}

/// 构造一个代理配置无效的错误（错误信息中的 URL 已脱敏）。
fn invalid_proxy_config() -> WebSocketError {
    WebSocketError::Url(UrlError::InvalidProxyConfig("<redacted>".to_string()))
}

/// 从请求 URI 中提取主机名。
fn websocket_host(request: &Request) -> Result<&str, WebSocketError> {
    request
        .uri()
        .host()
        .ok_or(WebSocketError::Url(UrlError::NoHostName))
}

/// 从请求 URI 中提取端口；未显式指定时按 ws/wss 推断默认端口。
fn websocket_port(request: &Request) -> Result<u16, WebSocketError> {
    request
        .uri()
        .port_u16()
        .or_else(|| match request.uri().scheme_str() {
            Some("ws") => Some(80),
            Some("wss") => Some(443),
            _ => None,
        })
        .ok_or(WebSocketError::Url(UrlError::UnsupportedUrlScheme))
}

/// 将主机与端口拼成地址字符串；IPv6 字面量会自动加上方括号。
fn host_port(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// 解析地址并建立 TCP 连接（使用 Happy Eyeballs 算法）。
async fn connect_tcp(address: String, tcp_nodelay: TcpNodelay) -> io::Result<TcpStream> {
    let addresses = tokio::net::lookup_host(address).await?.collect::<Vec<_>>();
    connect_resolved_tcp(addresses, tcp_nodelay).await
}

/// 解析地址并建立 TCP 连接，但只允许回环地址。
async fn connect_loopback_tcp(address: String, tcp_nodelay: TcpNodelay) -> io::Result<TcpStream> {
    let addresses = tokio::net::lookup_host(address).await?.collect::<Vec<_>>();
    connect_resolved_tcp(loopback_addresses(addresses)?, tcp_nodelay).await
}

/// 对已解析的地址列表建立 TCP 连接，并按需设置 TCP_NODELAY。
async fn connect_resolved_tcp(
    addresses: Vec<SocketAddr>,
    tcp_nodelay: TcpNodelay,
) -> io::Result<TcpStream> {
    let stream = connect_happy_eyeballs(addresses, TcpStream::connect).await?;
    if tcp_nodelay == TcpNodelay::Enabled {
        stream.set_nodelay(/*nodelay*/ true)?;
    }
    Ok(stream)
}

/// 过滤出回环地址；若一个都没有则返回 PermissionDenied 错误。
fn loopback_addresses(addresses: Vec<SocketAddr>) -> io::Result<Vec<SocketAddr>> {
    let loopback_addresses = addresses
        .into_iter()
        .filter(|address| address.ip().is_loopback())
        .collect::<Vec<_>>();
    if loopback_addresses.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "direct WebSocket connections must resolve to a loopback address",
        ));
    }
    Ok(loopback_addresses)
}

/// 实现 Happy Eyeballs 算法的并发连接尝试：
/// 优先尝试第一个地址，之后交替尝试不同地址族，避免等待卡住的地址族。
async fn connect_happy_eyeballs<T, F, Fut>(
    addresses: Vec<SocketAddr>,
    mut connect: F,
) -> io::Result<T>
where
    F: FnMut(SocketAddr) -> Fut,
    Fut: Future<Output = io::Result<T>>,
{
    let mut addresses = addresses.into_iter();
    let Some(first_address) = addresses.next() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "could not resolve to any address",
        ));
    };

    // 按第一个地址的地址族将剩余地址分为“首选族”和“备用族”
    let first_is_ipv4 = first_address.is_ipv4();
    let mut preferred = VecDeque::new();
    let mut alternate = VecDeque::new();
    for address in addresses {
        if address.is_ipv4() == first_is_ipv4 {
            preferred.push_back(address);
        } else {
            alternate.push_back(address);
        }
    }

    // 交错排列两个队列，形成最终尝试顺序
    let mut addresses = VecDeque::new();
    while !preferred.is_empty() || !alternate.is_empty() {
        if let Some(address) = alternate.pop_front() {
            addresses.push_back(address);
        }
        if let Some(address) = preferred.pop_front() {
            addresses.push_back(address);
        }
    }

    // 启动第一个连接尝试，并设置下一个尝试的启动时间
    let mut attempts = FuturesUnordered::new();
    attempts.push(connect(first_address));
    let mut next_attempt_at = Instant::now() + HAPPY_EYEBALLS_DELAY;
    let mut last_error = None;

    loop {
        if addresses.is_empty() {
            // 没有更多地址可尝试，只等待已有尝试的结果
            match attempts.next().await {
                Some(Ok(stream)) => return Ok(stream),
                Some(Err(error)) => {
                    if attempts.is_empty() {
                        return Err(error);
                    }
                    last_error = Some(error);
                }
                None => {
                    return Err(last_error.unwrap_or_else(|| {
                        io::Error::other("connection attempts ended without an error")
                    }));
                }
            }
            continue;
        }

        tokio::select! {
            // 某个尝试完成
            result = attempts.next() => {
                match result {
                    Some(Ok(stream)) => return Ok(stream),
                    Some(Err(error)) => {
                        last_error = Some(error);
                        let address = take_next_address(&mut addresses)?;
                        attempts.push(connect(address));
                        next_attempt_at = Instant::now() + HAPPY_EYEBALLS_DELAY;
                    }
                    None => {
                        let address = take_next_address(&mut addresses)?;
                        attempts.push(connect(address));
                        next_attempt_at = Instant::now() + HAPPY_EYEBALLS_DELAY;
                    }
                }
            }
            // 达到延迟时间，启动下一个地址的尝试
            _ = sleep_until(next_attempt_at) => {
                let address = take_next_address(&mut addresses)?;
                attempts.push(connect(address));
                next_attempt_at = Instant::now() + HAPPY_EYEBALLS_DELAY;
            }
        }
    }
}

/// 从地址队列中取出下一个地址；若队列为空则返回内部错误。
fn take_next_address(addresses: &mut VecDeque<SocketAddr>) -> io::Result<SocketAddr> {
    addresses
        .pop_front()
        .ok_or_else(|| io::Error::other("connection address queue unexpectedly empty"))
}

#[cfg(test)]
#[path = "dialer_tests.rs"]
mod tests;