//! Real WebSocket handshakes exercising shared routing cookies and their transport boundaries.
//! 真实的 WebSocket 握手，用于验证共享路由 cookie 及其传输边界行为。

use std::sync::Arc;                                    // 原子引用计数

use codex_http_client::HttpClientFactory;              // HTTP 客户端工厂
use codex_http_client::OutboundProxyPolicy;            // 出站代理策略
use codex_http_client::OutboundProxyRoute;             // 出站代理路由
use codex_utils_rustls_provider::ensure_rustls_crypto_provider; // 确保 rustls 加密提供者初始化
use pretty_assertions::assert_eq;                      // 友好的断言输出
use rcgen::CertifiedKey;                               // 证书与密钥对
use rcgen::generate_simple_self_signed;                // 生成自签名证书
use rustls::ClientConfig;                              // TLS 客户端配置
use rustls::RootCertStore;                             // 根证书存储
use rustls::ServerConfig;                              // TLS 服务端配置
use rustls::pki_types::PrivateKeyDer;                  // 私钥类型
use rustls::pki_types::PrivatePkcs8KeyDer;             // PKCS8 格式私钥
use tokio::io::AsyncReadExt;                           // 异步读取扩展
use tokio::io::AsyncWriteExt;                          // 异步写入扩展
use tokio::net::TcpListener;                           // TCP 监听器
use tokio_rustls::TlsAcceptor;                         // TLS 接受器
use tokio_tungstenite::accept_hdr_async;               // 带自定义响应头的 WebSocket 接受
use tokio_tungstenite::tungstenite::Error as WebSocketError; // WebSocket 错误类型
use tokio_tungstenite::tungstenite::client::IntoClientRequest; // 构造客户端请求
use tokio_tungstenite::tungstenite::handshake::server::Request; // 服务端请求类型
use tokio_tungstenite::tungstenite::handshake::server::Response; // 服务端响应类型
use tokio_tungstenite::tungstenite::http::HeaderValue; // HTTP 头值
use tokio_tungstenite::tungstenite::http::StatusCode;  // HTTP 状态码
use tokio_tungstenite::tungstenite::http::header::COOKIE;     // Cookie 头
use tokio_tungstenite::tungstenite::http::header::SET_COOKIE; // Set-Cookie 头
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig; // WebSocket 配置

use crate::AsyncIo;                    // 抽象异步 IO trait
use crate::TcpNodelay;                 // TCP_NODELAY 开关
use crate::WebSocketConnector;         // WebSocket 连接器

// 测试：WebSocket 握手会共享路由 cookie，并遵守 cookie 的作用域规则
#[tokio::test]
async fn websocket_handshakes_share_routing_cookies_and_respect_cookie_scope() {
    ensure_rustls_crypto_provider();
    // 测试用主机名
    let host = "websocket-cookie-test.chatgpt.com";
    let other_host = "other-websocket-cookie-test.chatgpt.com";
    // 为多个主机名生成自签名证书
    let CertifiedKey { cert, signing_key } = generate_simple_self_signed(vec![
        host.to_string(),
        other_host.to_string(),
        "api.openai.com".to_string(),
    ])
    .unwrap();
    // 构建服务端 TLS 配置
    let server_config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(signing_key.serialize_der())),
        )
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(server_config));
    // 构建信任该自签名证书的客户端 TLS 配置
    let mut roots = RootCertStore::empty();
    roots.add(cert.der().clone()).unwrap();
    let tls_config = Arc::new(
        ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );

    // 准备一系列待发起的请求 URL（以及可选的显式 cookie）
    let parent_url = format!("wss://{host}/backend-api/codex/responses");
    let review_url = format!("wss://{host}/backend-api/codex/guardian");
    let requests = [
        (parent_url.clone(), None),                                          // 0: 首次请求，服务器返回路由 cookie
        (review_url.clone(), None),                                          // 1: 应携带上一步获得的 cookie
        (review_url.clone(), Some("explicit=keep")),                         // 2: 显式 cookie 应保留
        (format!("wss://{host}/outside"), None),                             // 3: 路径不匹配，不应携带
        (format!("wss://{other_host}/backend-api/codex/responses"), None),   // 4: 主机不匹配，不应携带
        ("wss://api.openai.com/v1/responses".to_string(), None),             // 5: 不可信主机的 cookie 不应被采用
        ("wss://api.openai.com/v1/responses".to_string(), None),             // 6
        (format!("ws://{host}/backend-api/codex/responses"), None),          // 7: 非安全连接不应携带 Secure cookie
        (review_url.clone(), None),                                          // 8: 收到新的 east 路由 cookie
        (review_url.clone(), None),                                          // 9: 清除 cookie
        (review_url, None),                                                  // 10: 已清除，不应携带
        (parent_url, None),                                                  // 11: 重放父请求捕获的 pin
    ];
    // 服务端对每个请求返回的状态码与 Set-Cookie 头
    let responses: Vec<(StatusCode, Vec<&str>)> = vec![
        (
            StatusCode::SWITCHING_PROTOCOLS,
            vec![
                "__oailb=west; Path=/backend-api; Secure; HttpOnly",
                "__cflb=west; Path=/backend-api; Secure; HttpOnly",
                "chatgpt_session=never-store; Path=/; Secure",
            ],
        ),
        // Even a failed upgrade can refresh a cookie used by the next connection.
        // 即使升级失败，也能刷新下一次连接所用的 cookie。
        (
            StatusCode::FORBIDDEN,
            vec![
                "__oailb=east; Path=/backend-api; Secure",
                "__cflb=east; Path=/backend-api; Secure",
            ],
        ),
        (StatusCode::SWITCHING_PROTOCOLS, vec![]),
        (StatusCode::SWITCHING_PROTOCOLS, vec![]),
        (StatusCode::SWITCHING_PROTOCOLS, vec![]),
        (
            StatusCode::SWITCHING_PROTOCOLS,
            vec!["__oailb=untrusted; Path=/; Secure"],
        ),
        (StatusCode::SWITCHING_PROTOCOLS, vec![]),
        (
            StatusCode::SWITCHING_PROTOCOLS,
            vec!["__oailb=insecure; Path=/backend-api"],
        ),
        (StatusCode::SWITCHING_PROTOCOLS, vec![]),
        (
            StatusCode::SWITCHING_PROTOCOLS,
            vec![
                "__oailb=; Path=/backend-api; Max-Age=0; Secure",
                "__cflb=; Path=/backend-api; Max-Age=0; Secure",
            ],
        ),
        (StatusCode::SWITCHING_PROTOCOLS, vec![]),
    ];
    let mut responses = responses;
    responses.push((StatusCode::SWITCHING_PROTOCOLS, vec![]));
    // 记录期望的状态码序列
    let expected_statuses = responses
        .iter()
        .map(|(status, _)| *status)
        .collect::<Vec<_>>();
    // 标记每个请求是否为安全连接（wss）
    let secure = requests
        .iter()
        .map(|(url, _)| url.starts_with("wss:"))
        .collect::<Vec<_>>();

    // Terminate CONNECT locally so the real TLS/upgrade path can use ChatGPT hostnames without DNS
    // overrides, environment changes, or external traffic.
    // 在本地终止 CONNECT，使真实的 TLS/升级路径可以使用 ChatGPT 主机名，
    // 而无需修改 DNS、环境变量或产生外部流量。
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let mut received_cookies = Vec::new();
        // 依次处理每个请求
        for ((status, cookies), secure) in responses.into_iter().zip(secure) {
            let (mut stream, _) = listener.accept().await.unwrap();
            // 读取 CONNECT 请求直到空行
            let mut connect = Vec::new();
            while !connect.ends_with(b"\r\n\r\n") {
                connect.push(stream.read_u8().await.unwrap());
            }
            // 返回 200 表示隧道建立
            stream
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .unwrap();
            // 若为安全连接，则对目标执行 TLS 握手
            let stream: Box<dyn AsyncIo> = if secure {
                Box::new(acceptor.accept(stream).await.unwrap())
            } else {
                Box::new(stream)
            };
            // 处理 WebSocket 握手，记录请求中的 Cookie 并写入响应头
            let result = accept_hdr_async(stream, |request: &Request, mut response: Response| {
                received_cookies.push(request.headers().get(COOKIE).cloned());
                for cookie in cookies {
                    response
                        .headers_mut()
                        .append(SET_COOKIE, HeaderValue::from_static(cookie));
                }
                if status == StatusCode::SWITCHING_PROTOCOLS {
                    Ok(response)
                } else {
                    *response.status_mut() = status;
                    Err(response.map(|()| None))
                }
            })
            .await;
            if status == StatusCode::SWITCHING_PROTOCOLS {
                drop(result.unwrap());
            } else {
                assert!(matches!(result, Err(WebSocketError::Http(_))));
            }
        }
        received_cookies
    });

    let mut actual_statuses = Vec::new();
    let mut parent_affinity: Option<codex_http_client::ChatGptRoutingAffinity> = None;
    let last_request = requests.len() - 1;
    for (index, (url, explicit_cookie)) in requests.into_iter().enumerate() {
        // Separate connector/factory instances must still see the shared routing cookie.
        // 独立的 connector/factory 实例仍必须能看到共享的路由 cookie。
        let connector = WebSocketConnector {
            http_client_factory: HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault),
            tls_config: Some(Arc::clone(&tls_config)),
            tcp_nodelay: TcpNodelay::Default,
        };
        let mut request = url.into_client_request().unwrap();
        // 若指定了显式 cookie，则写入请求头
        if let Some(cookie) = explicit_cookie {
            request
                .headers_mut()
                .insert(COOKIE, HeaderValue::from_static(cookie));
        }
        // Replay the parent's captured pin after other traffic changed and deleted the shared pin.
        // 在其他流量更改并删除了共享 pin 之后，重放父请求捕获的 pin。
        if index == last_request {
            let pin = parent_affinity
                .as_ref()
                .unwrap()
                .cookie_header(request.uri())
                .unwrap();
            request.headers_mut().insert(COOKIE, pin);
        }
        // 通过代理路由发起连接
        let result = connector
            .connect_with_route(
                request,
                WebSocketConfig::default(),
                std::future::ready(Ok(OutboundProxyRoute::Proxy {
                    url: proxy_url.clone(),
                    no_proxy: None,
                })),
                /*loopback_direct*/ false,
            )
            .await;
        // 根据结果提取状态码，并校验 routing_affinity
        let status = match result {
            Ok((connection, response)) => {
                if index == 0 {
                    parent_affinity = connection.routing_affinity().cloned();
                } else {
                    // All later successful handshakes return no usable routing cookie.
                    // 之后所有成功的握手都不会返回可用的路由 cookie。
                    assert!(connection.routing_affinity().is_none());
                }
                drop(connection);
                response.status()
            }
            Err(WebSocketError::Http(response)) => response.status(),
            Err(error) => panic!("unexpected handshake error: {error}"),
        };
        actual_statuses.push(status);
    }
    // 校验状态码序列
    assert_eq!(actual_statuses, expected_statuses);
    // 校验服务端接收到的每个请求的 Cookie 头
    assert_eq!(
        server
            .await
            .unwrap()
            .into_iter()
            .map(|cookie| cookie.map(|value| {
                let mut parts = value.to_str().unwrap().split("; ").collect::<Vec<_>>();
                parts.sort_unstable();
                HeaderValue::from_str(&parts.join("; ")).unwrap()
            }))
            .collect::<Vec<_>>(),
        [
            None,
            Some("__cflb=west; __oailb=west"),
            Some("explicit=keep"),
            None,
            None,
            None,
            None,
            None,
            Some("__cflb=east; __oailb=east"),
            Some("__cflb=east; __oailb=east"),
            None,
            Some("__cflb=west; __oailb=west"),
        ]
        .map(|cookie| cookie.map(HeaderValue::from_static))
        .to_vec(),
    );
}