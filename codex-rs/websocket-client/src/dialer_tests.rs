// 引入标准库相关类型
use std::net::SocketAddr;        // 套接字地址
use std::process::Command;       // 用于启动子进程（部分测试通过子进程验证环境变量行为）
use std::sync::Arc;              // 原子引用计数
use std::time::Duration;         // 时长类型

// 引入 codex_http_client 中的 HTTP 客户端工厂、代理策略与代理路由
use codex_http_client::HttpClientFactory;
use codex_http_client::OutboundProxyPolicy;
use codex_http_client::OutboundProxyRoute;
// 确保 rustls 加密提供者已初始化
use codex_utils_rustls_provider::ensure_rustls_crypto_provider;
// futures 的 Sink/Stream 扩展方法
use futures::SinkExt;
use futures::StreamExt;
// 断言库，失败时输出更友好的差异
use pretty_assertions::assert_eq;
// rcgen 用于生成自签名测试证书
use rcgen::CertifiedKey;
use rcgen::generate_simple_self_signed;
// rustls 的客户端/服务端配置及相关证书类型
use rustls::ClientConfig;
use rustls::RootCertStore;
use rustls::ServerConfig;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::PrivateKeyDer;
use rustls::pki_types::PrivatePkcs8KeyDer;
// tokio 的异步 IO 读写扩展
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
// tokio 的 TCP 监听器、异步互斥锁、任务句柄
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
// tokio-rustls 的 TLS 接受器
use tokio_rustls::TlsAcceptor;
// tungstenite 相关：可能带 TLS 的流、WebSocket 握手、消息类型、客户端请求构造、配置、代理方案
use tokio_tungstenite::MaybeTlsStream;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::proxy::ProxyScheme;

// 引入本模块上层（super）的所有内容，以及被测的 AsyncIo、WebSocketConnection、WebSocketConnector、WebSocketTlsMode
use super::*;
use crate::AsyncIo;
use crate::WebSocketConnection;
use crate::WebSocketConnector;
use crate::WebSocketTlsMode;

// 测试：公共连接器使用工厂，并对外暴露 Stream 与 Sink 能力
#[tokio::test]
async fn public_connector_uses_factory_and_exposes_stream_and_sink() {
    // 启动一个回显 WebSocket 服务器（无 TLS）
    let (target_addr, target_task) = start_echo_websocket_server(/*acceptor*/ None).await;
    // 构造客户端请求，指向本地回显服务器
    let request = format!("ws://localhost:{}/v1/responses", target_addr.port())
        .into_client_request()
        .expect("websocket request should build");
    // 使用默认代理策略创建 HTTP 工厂，再创建 WebSocket 连接器
    let factory = HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault);
    let connector = WebSocketConnector::new(&factory).expect("connector should build");

    // 建立连接
    let (mut websocket, _) = connector
        .connect(request, WebSocketConfig::default())
        .await
        .expect("websocket handshake should succeed");
    // 默认未启用 TCP_NODELAY
    assert!(!websocket_tcp_nodelay(&websocket));
    let expected = Message::Text("hello".into());
    // 发送消息
    websocket
        .send(expected.clone())
        .await
        .expect("websocket should send");
    // 接收回显消息并校验
    let actual = websocket
        .next()
        .await
        .expect("websocket should receive a message")
        .expect("websocket message should be valid");
    assert_eq!(actual, expected);

    // 等待服务器任务结束
    target_task.await.expect("target task should finish");
}

// 测试：请求启用 TCP_NODELAY 时，连接器会正确设置
#[tokio::test]
async fn public_connector_enables_tcp_nodelay_when_requested() {
    let (target_addr, target_task) = start_echo_websocket_server(/*acceptor*/ None).await;
    let request = format!("ws://localhost:{}/v1/responses", target_addr.port())
        .into_client_request()
        .expect("websocket request should build");
    let factory = HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault);
    // 通过 with_tcp_nodelay 启用 TCP_NODELAY
    let connector = WebSocketConnector::new(&factory)
        .expect("connector should build")
        .with_tcp_nodelay();

    let (mut websocket, _) = connector
        .connect(request, WebSocketConfig::default())
        .await
        .expect("websocket handshake should succeed");
    // 校验 TCP_NODELAY 已启用
    assert!(websocket_tcp_nodelay(&websocket));
    let expected = Message::Text("latency-sensitive".into());
    websocket
        .send(expected.clone())
        .await
        .expect("websocket should send");
    assert_eq!(
        websocket
            .next()
            .await
            .expect("websocket should receive a message")
            .expect("websocket message should be valid"),
        expected
    );

    target_task.await.expect("target task should finish");
}

// 测试：在子进程中验证 Tungstenite 默认 TLS 模式会忽略无效的自定义 CA
#[tokio::test]
async fn tungstenite_default_tls_mode_ignores_invalid_custom_ca_in_a_subprocess() {
    let (target_addr, target_task) = start_echo_websocket_server(/*acceptor*/ None).await;
    let target_url = format!("ws://127.0.0.1:{}/v1/responses", target_addr.port());
    // 获取当前测试可执行文件路径，用于 fork 子进程
    let executable = std::env::current_exe().expect("test executable should be available");
    let output = tokio::task::spawn_blocking(move || {
        let mut command = Command::new(executable);
        // 只运行指定的子进程探测测试
        command.args([
            "--exact",
            "dialer::tests::tungstenite_default_tls_mode_subprocess_probe",
            "--nocapture",
        ]);
        // 清除可能干扰的代理与证书相关环境变量
        for key in [
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
            "NO_PROXY",
            "no_proxy",
            "SSL_CERT_FILE",
        ] {
            command.env_remove(key);
        }
        // 设置一个不存在的自定义 CA 路径，并传入目标 URL
        command
            .env(
                "CODEX_CA_CERTIFICATE",
                "/codex-websocket-client-nonexistent-custom-ca.pem",
            )
            .env("CODEX_WEBSOCKET_DEFAULT_TLS_PROBE_URL", target_url)
            .output()
            .expect("WebSocket default-TLS subprocess should run")
    })
    .await
    .expect("WebSocket default-TLS subprocess should join");

    // 断言子进程成功（说明无效 CA 被忽略）
    assert!(
        output.status.success(),
        "WebSocket default-TLS subprocess failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    target_task.await.expect("target task should finish");
}

// 子进程探测测试：验证 Tungstenite 默认 TLS 模式忽略自定义 CA
#[tokio::test]
async fn tungstenite_default_tls_mode_subprocess_probe() {
    // 仅当父测试注入了探测 URL 时才执行
    let Ok(url) = std::env::var("CODEX_WEBSOCKET_DEFAULT_TLS_PROBE_URL") else {
        return;
    };
    let factory = HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault);
    // 显式 Codex TLS 模式应因无效 CA 而失败
    assert!(
        WebSocketConnector::new(&factory).is_err(),
        "explicit Codex TLS should reject the invalid custom CA"
    );
    // 使用 Tungstenite 默认 TLS 模式应能成功创建连接器
    let connector =
        WebSocketConnector::new_with_tls_mode(&factory, WebSocketTlsMode::TungsteniteDefault)
            .expect("Tungstenite-default TLS should ignore custom CA configuration");
    let request = url
        .into_client_request()
        .expect("websocket request should build");
    let (mut websocket, _) = connector
        .connect(request, WebSocketConfig::default())
        .await
        .expect("WebSocket should connect without constructing Codex TLS");
    let expected = Message::Text("Tungstenite default TLS".into());
    websocket
        .send(expected.clone())
        .await
        .expect("WebSocket should send");
    assert_eq!(
        websocket
            .next()
            .await
            .expect("WebSocket should receive a message")
            .expect("WebSocket message should be valid"),
        expected
    );
}

// 测试：直连路由能建立安全 WebSocket（wss）
#[tokio::test]
async fn direct_route_connects_secure_websocket() {
    // 生成测试用 TLS 客户端配置、服务端接受器与证书
    let (tls_config, acceptor, _) = test_tls_configs();
    let (target_addr, target_task) = start_tls_websocket_server(acceptor).await;
    let request = format!("wss://localhost:{}/v1/responses", target_addr.port())
        .into_client_request()
        .expect("websocket request should build");

    // 通过直连路由（Direct）建立连接
    let (inner, _) = connect(
        request,
        WebSocketConfig::default(),
        Some(tls_config),
        OutboundProxyRoute::Direct,
        TcpNodelay::Enabled,
        /*loopback_direct*/ false,
    )
    .await
    .expect("direct websocket handshake should succeed");
    drop(test_connection(inner));

    target_task.await.expect("target task should finish");
}

// 测试：HTTP 代理能在握手前为安全 WebSocket 建立隧道
#[tokio::test]
async fn http_proxy_tunnels_secure_websocket_before_handshake() {
    assert_proxy_tunnels_secure_websocket(/*proxy_tls*/ false).await;
}

// 测试：HTTPS 代理能在握手前为安全 WebSocket 建立隧道
#[tokio::test]
async fn https_proxy_tunnels_secure_websocket_before_handshake() {
    assert_proxy_tunnels_secure_websocket(/*proxy_tls*/ true).await;
}

// 测试：在子进程中验证环境代理路由会遵循 NO_PROXY
#[tokio::test]
async fn environment_proxy_route_honors_no_proxy_in_a_subprocess() {
    // 127.0.0.1 命中 NO_PROXY，应当直连（不走代理）
    assert_no_proxy_subprocess(
        "127.0.0.1",
        /*expect_proxy*/ false,
        /*proxy_tls*/ false,
    )
    .await;
    // 非匹配域名，应走 HTTP 代理
    assert_no_proxy_subprocess(
        "unrelated.example",
        /*expect_proxy*/ true,
        /*proxy_tls*/ false,
    )
    .await;
    // 非匹配域名，应走 HTTPS 代理
    assert_no_proxy_subprocess(
        "unrelated.example",
        /*expect_proxy*/ true,
        /*proxy_tls*/ true,
    )
    .await;
}

// 子进程探测测试：验证 NO_PROXY 行为
#[tokio::test]
async fn no_proxy_subprocess_probe() {
    // 仅当父测试注入了探测 URL 时执行
    let Ok(url) = std::env::var("CODEX_WEBSOCKET_NO_PROXY_PROBE_URL") else {
        return;
    };
    let proxy_url = std::env::var("CODEX_WEBSOCKET_NO_PROXY_PROBE_PROXY")
        .expect("parent test should provide a proxy URL");
    let no_proxy = std::env::var("NO_PROXY").expect("parent test should provide a no-proxy value");
    let request = url
        .into_client_request()
        .expect("websocket request should build");
    // 如果父测试提供了证书 DER 十六进制，则据此构造信任该证书的客户端配置
    let tls_config =
        if let Ok(certificate_hex) = std::env::var("CODEX_WEBSOCKET_NO_PROXY_PROBE_CA_DER") {
            ensure_rustls_crypto_provider();
            assert_eq!(
                certificate_hex.len() % 2,
                0,
                "encoded certificate should contain complete bytes"
            );
            // 将十六进制字符串解码为字节
            let certificate = (0..certificate_hex.len())
                .step_by(2)
                .map(|index| {
                    u8::from_str_radix(&certificate_hex[index..index + 2], 16)
                        .expect("encoded certificate should contain hexadecimal bytes")
                })
                .collect::<Vec<_>>();
            let mut roots = RootCertStore::empty();
            roots
                .add(CertificateDer::from(certificate))
                .expect("proxy certificate should be trusted");
            Arc::new(
                ClientConfig::builder()
                    .with_root_certificates(roots)
                    .with_no_client_auth(),
            )
        } else {
            test_tls_configs().0
        };
    // 走代理路由建立连接
    let (inner, _) = connect(
        request,
        WebSocketConfig::default(),
        Some(tls_config),
        OutboundProxyRoute::Proxy {
            url: proxy_url,
            no_proxy: Some(no_proxy),
        },
        TcpNodelay::Enabled,
        /*loopback_direct*/ false,
    )
    .await
    .expect("websocket handshake should succeed");
    let mut websocket = test_connection(inner);
    // 发送探测消息并校验回显
    websocket
        .send(Message::Text("probe".into()))
        .await
        .expect("probe should send");
    assert_eq!(
        websocket
            .next()
            .await
            .expect("probe should receive a message")
            .expect("probe message should be valid"),
        Message::Text("probe".into())
    );
}

// 测试：HTTPS 代理默认端口为 443，且显式端口会被保留
#[test]
fn https_proxy_defaults_to_port_443_and_preserves_explicit_port() {
    let default_port = ProxyEndpoint::parse("https://proxy.example")
        .expect("HTTPS proxy without a port should parse");
    let explicit_port = ProxyEndpoint::parse("https://proxy.example:8443")
        .expect("HTTPS proxy with a port should parse");

    // 未指定端口时默认 443
    assert_eq!(
        default_port,
        ProxyEndpoint {
            config: ProxyConfig {
                scheme: ProxyScheme::Http,
                host: "proxy.example".to_string(),
                port: 443,
                auth: None,
            },
            tls: true,
        }
    );
    // 显式指定端口时保留 8443
    assert_eq!(
        explicit_port,
        ProxyEndpoint {
            config: ProxyConfig {
                scheme: ProxyScheme::Http,
                host: "proxy.example".to_string(),
                port: 8443,
                auth: None,
            },
            tls: true,
        }
    );
}

// 测试：Happy Eyeballs 不会等待卡住的首选地址族
#[tokio::test(start_paused = true)]
async fn happy_eyeballs_does_not_wait_for_stalled_preferred_family() {
    let stalled = "[2001:db8::1]:443"
        .parse::<SocketAddr>()
        .expect("stalled address should parse");
    let reachable = "127.0.0.1:443"
        .parse::<SocketAddr>()
        .expect("reachable address should parse");

    // 在 1 秒超时内应能连上可达地址，而不是等待卡住的 IPv6 地址
    let connected = tokio::time::timeout(
        Duration::from_secs(1),
        connect_happy_eyeballs(vec![stalled, reachable], |address| async move {
            if address == stalled {
                // 模拟该地址永远不可达
                std::future::pending::<()>().await;
            }
            Ok(address)
        }),
    )
    .await
    .expect("alternate family should start before timeout")
    .expect("alternate family should connect");

    assert_eq!(connected, reachable);
}

// 测试：loopback 直连模式会丢弃解析出的非回环地址
#[test]
fn loopback_direct_drops_non_loopback_resolved_addresses() {
    let loopback = "127.0.0.1:8080"
        .parse::<SocketAddr>()
        .expect("loopback address should parse");
    let remote = "192.0.2.1:8080"
        .parse::<SocketAddr>()
        .expect("remote address should parse");

    // 只保留回环地址
    assert_eq!(
        loopback_addresses(vec![remote, loopback]).expect("loopback result should remain"),
        vec![loopback]
    );
}

// 测试：localhost 解析结果若不包含回环地址，则应以 PermissionDenied 拒绝
#[test]
fn loopback_direct_rejects_localhost_resolution_without_loopback_addresses() {
    let remote = "192.0.2.1:8080"
        .parse::<SocketAddr>()
        .expect("remote address should parse");

    let error = loopback_addresses(vec![remote])
        .expect_err("localhost resolution without loopback addresses must fail");
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
}

// 测试：路由 TCP 连接仅在请求时启用 TCP_NODELAY
#[tokio::test]
async fn routed_tcp_connections_only_enable_nodelay_when_requested() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener should bind");
    let address = listener
        .local_addr()
        .expect("listener should have an address")
        .to_string();

    // 默认模式：TCP_NODELAY 应关闭
    let default_stream = connect_tcp(address.clone(), TcpNodelay::Default)
        .await
        .expect("default TCP connection should succeed");
    assert!(!default_stream.nodelay().expect("TCP_NODELAY should read"));

    // 启用模式：TCP_NODELAY 应打开
    let low_latency_stream = connect_tcp(address, TcpNodelay::Enabled)
        .await
        .expect("low-latency TCP connection should succeed");
    assert!(
        low_latency_stream
            .nodelay()
            .expect("TCP_NODELAY should read")
    );
}

// 辅助函数：读取 WebSocket 底层 TCP 流的 TCP_NODELAY 状态
fn websocket_tcp_nodelay(websocket: &WebSocketConnection) -> bool {
    // 仅支持默认连接器使用的 Tungstenite 传输
    let Some(ConnectionInner::Left(stream)) = &websocket.inner else {
        panic!("default connector should use Tungstenite's transport");
    };
    let MaybeTlsStream::Plain(stream) = stream.get_ref() else {
        panic!("test websocket should use a plain TCP stream");
    };
    stream.nodelay().expect("TCP_NODELAY should read")
}

// 辅助函数：启动一个回显 WebSocket 服务器（可选 TLS）
async fn start_echo_websocket_server(
    acceptor: Option<TlsAcceptor>,
) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("target listener should bind");
    let address = listener
        .local_addr()
        .expect("target listener should have an address");
    let task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("target should accept");
        // 若提供 TLS 接受器则进行 TLS 握手，否则直接使用 TCP 流
        let stream: Box<dyn AsyncIo> = match acceptor {
            Some(acceptor) => Box::new(
                acceptor
                    .accept(stream)
                    .await
                    .expect("target TLS handshake should succeed"),
            ),
            None => Box::new(stream),
        };
        // 完成 WebSocket 握手
        let mut websocket = accept_async(stream)
            .await
            .expect("target websocket handshake should succeed");
        // 接收一条消息并原样回显
        let message = websocket
            .next()
            .await
            .expect("target should receive a message")
            .expect("target websocket message should be valid");
        websocket
            .send(message)
            .await
            .expect("target should echo the message");
    });
    (address, task)
}

// 辅助函数：在子进程中验证 NO_PROXY 行为
async fn assert_no_proxy_subprocess(no_proxy: &str, expect_proxy: bool, proxy_tls: bool) {
    // 若代理使用 TLS，则同时为目标和代理准备 TLS 接受器与证书
    let (target_acceptor, proxy_acceptor, certificate) = if proxy_tls {
        let (_, acceptor, certificate) = test_tls_configs();
        (Some(acceptor.clone()), Some(acceptor), Some(certificate))
    } else {
        (None, None, None)
    };
    let (target_addr, target_task) = start_echo_websocket_server(target_acceptor).await;
    let proxy_listener = Arc::new(
        TcpListener::bind("127.0.0.1:0")
            .await
            .expect("proxy listener should bind"),
    );
    let proxy_addr = proxy_listener
        .local_addr()
        .expect("proxy listener should have an address");
    // 如果需要走代理，则启动一个简易的 CONNECT 代理
    let proxy_task = if expect_proxy {
        let proxy_listener = Arc::clone(&proxy_listener);
        Some(tokio::spawn(async move {
            let (client, _) = proxy_listener.accept().await.expect("proxy should accept");
            let mut client: Box<dyn AsyncIo> = match proxy_acceptor {
                Some(acceptor) => Box::new(
                    acceptor
                        .accept(client)
                        .await
                        .expect("proxy TLS handshake should succeed"),
                ),
                None => Box::new(client),
            };
            // 读取 CONNECT 请求直到空行
            let mut request = Vec::new();
            let mut byte = [0_u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                client
                    .read_exact(&mut byte)
                    .await
                    .expect("proxy should read CONNECT request");
                request.push(byte[0]);
            }
            // 连接目标并返回 200 表示隧道建立
            let mut target = tokio::net::TcpStream::connect(target_addr)
                .await
                .expect("proxy should connect to target");
            client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .expect("proxy should acknowledge CONNECT");
            // 双向转发数据
            let _ = tokio::io::copy_bidirectional(&mut client, &mut target).await;
            String::from_utf8(request).expect("CONNECT request should be UTF-8")
        }))
    } else {
        None
    };
    let executable = std::env::current_exe().expect("test executable should be available");
    let target_scheme = if proxy_tls { "wss" } else { "ws" };
    let proxy_scheme = if proxy_tls { "https" } else { "http" };
    let target_host = if proxy_tls { "localhost" } else { "127.0.0.1" };
    let target_url = format!(
        "{target_scheme}://{target_host}:{}/v1/responses",
        target_addr.port()
    );
    let proxy_url = format!("{proxy_scheme}://localhost:{}", proxy_addr.port());
    let no_proxy = no_proxy.to_string();
    // 在阻塞线程中启动子进程运行探测测试
    let output = tokio::task::spawn_blocking(move || {
        let mut command = Command::new(executable);
        command.args([
            "--exact",
            "dialer::tests::no_proxy_subprocess_probe",
            "--nocapture",
        ]);
        // 清除可能干扰的代理环境变量
        for key in [
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
            "NO_PROXY",
            "no_proxy",
        ] {
            command.env_remove(key);
        }
        // 设置代理、NO_PROXY、探测 URL 等环境变量
        command
            .env(
                if proxy_tls {
                    "HTTPS_PROXY"
                } else {
                    "HTTP_PROXY"
                },
                &proxy_url,
            )
            .env("NO_PROXY", no_proxy)
            .env("CODEX_WEBSOCKET_NO_PROXY_PROBE_URL", target_url)
            .env("CODEX_WEBSOCKET_NO_PROXY_PROBE_PROXY", proxy_url);
        command.env_remove("CODEX_WEBSOCKET_NO_PROXY_PROBE_CA_DER");
        // 若有证书，则以十六进制形式传给子进程
        if let Some(certificate) = certificate {
            let certificate_hex = certificate
                .as_ref()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            command.env("CODEX_WEBSOCKET_NO_PROXY_PROBE_CA_DER", certificate_hex);
        }
        command
            .output()
            .expect("WebSocket no-proxy subprocess should run")
    })
    .await
    .expect("WebSocket no-proxy subprocess should join");
    // 断言子进程成功
    assert!(
        output.status.success(),
        "WebSocket no-proxy subprocess failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    target_task.await.expect("target task should finish");
    // In the bypass case no task services the proxy listener, so the successful child connection
    // above also proves that the matching NO_PROXY value selected the target directly.
    // 在绕过代理的情况下，没有任务处理代理监听器，因此子进程连接成功本身就证明 NO_PROXY 生效并直连了目标。
    if let Some(proxy_task) = proxy_task {
        let request = proxy_task.await.expect("proxy task should finish");
        // 校验代理收到的 CONNECT 请求行
        let expected_request_line =
            format!("CONNECT {target_host}:{} HTTP/1.1", target_addr.port());
        assert_eq!(request.lines().next(), Some(expected_request_line.as_str()));
    }
}

// 辅助函数：验证代理能为安全 WebSocket 建立隧道（HTTP 或 HTTPS 代理）
async fn assert_proxy_tunnels_secure_websocket(proxy_tls: bool) {
    let (tls_config, acceptor, _) = test_tls_configs();
    let (target_addr, target_task) = start_tls_websocket_server(acceptor.clone()).await;

    let proxy_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("proxy listener should bind");
    let proxy_addr = proxy_listener
        .local_addr()
        .expect("proxy listener should have an address");
    // 用于记录代理收到的 CONNECT 请求
    let connect_request = Arc::new(Mutex::new(None));
    let proxy_connect_request = Arc::clone(&connect_request);
    let proxy_task = tokio::spawn(async move {
        let (client, _) = proxy_listener.accept().await.expect("proxy should accept");
        let mut client: Box<dyn AsyncIo> = if proxy_tls {
            Box::new(
                acceptor
                    .accept(client)
                    .await
                    .expect("proxy TLS handshake should succeed"),
            )
        } else {
            Box::new(client)
        };
        // 读取 CONNECT 请求
        let mut request = Vec::new();
        let mut byte = [0_u8; 1];
        while !request.ends_with(b"\r\n\r\n") {
            client
                .read_exact(&mut byte)
                .await
                .expect("proxy should read CONNECT request");
            request.push(byte[0]);
        }
        *proxy_connect_request.lock().await =
            Some(String::from_utf8(request).expect("CONNECT request should contain valid UTF-8"));

        // 连接目标并建立隧道
        let mut target = tokio::net::TcpStream::connect(target_addr)
            .await
            .expect("proxy should connect to target");
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await
            .expect("proxy should acknowledge CONNECT");
        let _ = tokio::io::copy_bidirectional(&mut client, &mut target).await;
    });

    let target_authority = format!("localhost:{}", target_addr.port());
    let proxy_scheme = if proxy_tls { "https" } else { "http" };
    let request = format!("wss://{target_authority}/v1/responses")
        .into_client_request()
        .expect("websocket request should build");
    // 通过代理路由建立安全 WebSocket 连接
    let (inner, _) = connect(
        request,
        WebSocketConfig::default(),
        Some(tls_config),
        OutboundProxyRoute::Proxy {
            url: format!("{proxy_scheme}://localhost:{}", proxy_addr.port()),
            no_proxy: None,
        },
        TcpNodelay::Enabled,
        /*loopback_direct*/ false,
    )
    .await
    .expect("proxied websocket handshake should succeed");
    drop(test_connection(inner));

    target_task.await.expect("target task should finish");
    proxy_task.await.expect("proxy task should finish");
    let request = connect_request
        .lock()
        .await
        .clone()
        .expect("proxy should record CONNECT request");
    // 校验代理收到的 CONNECT 请求行
    let expected_request_line = format!("CONNECT {target_authority} HTTP/1.1");
    assert_eq!(request.lines().next(), Some(expected_request_line.as_str()));
}

// 辅助函数：启动一个 TLS WebSocket 服务器（握手后立即关闭）
async fn start_tls_websocket_server(acceptor: TlsAcceptor) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("target listener should bind");
    let address = listener
        .local_addr()
        .expect("target listener should have an address");
    let task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("target should accept");
        let stream = acceptor
            .accept(stream)
            .await
            .expect("target TLS handshake should succeed");
        let mut websocket = accept_async(stream)
            .await
            .expect("target websocket handshake should succeed");
        let _ = websocket.close(None).await;
    });
    (address, task)
}

// 辅助函数：生成测试用的 TLS 客户端配置、服务端接受器与自签名证书
fn test_tls_configs() -> (Arc<ClientConfig>, TlsAcceptor, CertificateDer<'static>) {
    ensure_rustls_crypto_provider();
    // 为 localhost 生成自签名证书与私钥
    let CertifiedKey { cert, signing_key } =
        generate_simple_self_signed(vec!["localhost".to_string()])
            .expect("test certificate should generate");
    let certificate = cert.der().clone();
    let private_key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(signing_key.serialize_der()));
    // 构建服务端 TLS 配置
    let server_config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], private_key)
        .expect("test server config should build");

    // 构建信任该自签名证书的客户端 TLS 配置
    let mut roots = RootCertStore::empty();
    roots
        .add(certificate.clone())
        .expect("test certificate should be trusted");
    let client_config = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();

    (
        Arc::new(client_config),
        TlsAcceptor::from(Arc::new(server_config)),
        certificate,
    )
}

// 辅助函数：用给定的底层连接构造 WebSocketConnection（使用不受管理的网络策略）
fn test_connection(inner: ConnectionInner) -> WebSocketConnection {
    let policy = codex_http_client::NetworkPolicy::unmanaged();
    let lease = policy
        .acquire(&url::Url::parse("wss://localhost/").unwrap())
        .unwrap();
    WebSocketConnection::new(inner, lease)
}