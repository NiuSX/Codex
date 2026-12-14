#![cfg(test)] // 仅在测试时编译整个文件。

//! Exercises the SPIFFE wire protocol and the existing WIF exchange over real local sockets.
//! 通过真实本地套接字演练 SPIFFE 线协议和现有的 WIF 交换。

use std::convert::Infallible; // 引入不可发生错误的类型。
use std::path::Path; // 引入路径类型。
use std::sync::Arc; // 引入原子引用计数指针类型。
use std::sync::Mutex; // 引入互斥锁类型。
use std::time::Duration; // 引入时间间隔类型。

use base64::Engine; // 引入 Base64 编码引擎 trait。
use hyper::server::conn::http2; // 引入 HTTP/2 服务器连接类型。
use hyper::service::service_fn; // 引入服务函数适配器。
use hyper_util::rt::TokioExecutor; // 引入 Tokio 执行器适配器。
use hyper_util::rt::TokioIo; // 引入 Tokio I/O 适配器。
use pretty_assertions::assert_eq; // 引入带友好差异对比的断言宏。
use tokio::net::UnixListener; // 引入 Unix 套接字监听器。
use tokio::task::JoinHandle; // 引入任务句柄类型。
use tokio::task::JoinSet; // 引入任务集合类型。
use tonic::Code; // 引入 gRPC 状态码类型。
use tonic::Request; // 引入 gRPC 请求类型。
use tonic::Response; // 引入 gRPC 响应类型。
use tonic::Status; // 引入 gRPC 状态类型。
use tonic::codegen::BoxFuture; // 引入装箱 future 类型别名。
use tonic::server::UnaryService; // 引入一元服务 trait。
use wiremock::Mock; // 引入 HTTP 模拟对象。
use wiremock::MockServer; // 引入 HTTP 模拟服务器。
use wiremock::matchers::method; // 引入 HTTP 方法匹配器。

use crate::AssertionSource; // 引入断言来源类型。
use crate::SpiffeWorkloadApi; // 引入 SPIFFE 工作负载 API 类型。
use crate::WorkloadIdentityError; // 引入工作负载身份错误类型。

const ID: &str = "spiffe://example.org/workload"; // 定义测试用 SPIFFE ID。
const AUDIENCE: &str = "codex-test"; // 定义测试用受众。

// Minimal server-side messages for the standard SPIFFE Workload API contract.
// 标准 SPIFFE 工作负载 API 契约的最小服务端消息定义。
#[derive(Clone, PartialEq, Eq, prost::Message)] // 派生克隆、相等比较和 protobuf 消息能力。
struct JwtRequest { // 定义 JWT SVID 请求消息。
    #[prost(string, repeated, tag = "1")] // 字段标签为字符串且可重复。
    audience: Vec<String>, // 受众列表。
    #[prost(string, tag = "2")] // 字段标签为字符串。
    spiffe_id: String, // SPIFFE ID。
}

#[derive(Clone, PartialEq, Eq, prost::Message)] // 派生克隆、相等比较和 protobuf 消息能力。
struct JwtResponse { // 定义 JWT SVID 响应消息。
    #[prost(message, repeated, tag = "1")] // 字段标签为消息且可重复。
    svids: Vec<JwtSvid>, // SVID 列表。
}

#[derive(Clone, PartialEq, Eq, prost::Message)] // 派生克隆、相等比较和 protobuf 消息能力。
struct JwtSvid { // 定义单个 JWT SVID 消息。
    #[prost(string, tag = "1")] // 字段标签为字符串。
    spiffe_id: String, // SPIFFE ID。
    #[prost(string, tag = "2")] // 字段标签为字符串。
    svid: String, // SVID 令牌。
}

#[derive(Clone)] // 派生克隆能力。
struct WorkloadApiService { // 定义工作负载 API 服务结构体。
    requests: Arc<Mutex<Vec<JwtRequest>>>, // 记录收到的请求。
    response: Arc<Mutex<Result<JwtResponse, Status>>>, // 待返回的响应。
}

impl UnaryService<JwtRequest> for WorkloadApiService { // 为一元服务实现请求处理。
    type Response = JwtResponse; // 响应类型。
    type Future = BoxFuture<Response<Self::Response>, Status>; // 返回的 future 类型。

    fn call(&mut self, request: Request<JwtRequest>) -> Self::Future { // 处理一次请求。
        assert_eq!( // 断言请求带有 SPIFFE 元数据头。
            request.metadata().get("workload.spiffe.io").unwrap(), // 读取元数据头。
            "true" // 期望值为 true。
        );
        self.requests.lock().unwrap().push(request.into_inner()); // 记录请求体。
        let response = self.response.lock().unwrap().clone(); // 克隆待返回的响应。
        Box::pin(async move { response.map(Response::new) }) // 异步返回响应。
    }
}

struct WorkloadApiServer { // 定义工作负载 API 测试服务器。
    service: WorkloadApiService, // 服务实例。
    task: JoinHandle<()>, // 后台任务句柄。
}

impl WorkloadApiServer { // 为测试服务器实现方法。
    fn start(path: &Path, response: Result<JwtResponse, Status>) -> Self { // 定义启动服务器的函数。
        let listener = UnixListener::bind(path).unwrap(); // 绑定 Unix 套接字。
        let service = WorkloadApiService { // 创建服务实例。
            requests: Arc::default(), // 初始化请求记录。
            response: Arc::new(Mutex::new(response)), // 初始化待返回响应。
        };
        let handler = service.clone(); // 克隆服务供任务使用。
        let task = tokio::spawn(async move { // 启动后台任务。
            let mut connections = JoinSet::new(); // 创建连接任务集合。
            while let Ok((stream, _)) = listener.accept().await { // 循环接受连接。
                let handler = handler.clone(); // 克隆服务引用。
                connections.spawn(async move { // 为每个连接生成任务。
                    let service = // 构造 hyper 服务。
                        service_fn(move |request: hyper::Request<hyper::body::Incoming>| { // 服务函数。
                            assert_eq!(request.uri().path(), "/SpiffeWorkloadAPI/FetchJWTSVID"); // 断言请求路径。
                            let handler = handler.clone(); // 克隆服务引用。
                            async move {
                                let codec = tonic_prost::ProstCodec::default(); // 创建 protobuf 编解码器。
                                let mut grpc = tonic::server::Grpc::new(codec); // 创建 gRPC 服务端。
                                Ok::<_, Infallible>(grpc.unary(handler, request).await) // 处理一元调用。
                            }
                        });
                    let _ = http2::Builder::new(TokioExecutor::new()) // 创建 HTTP/2 构建器。
                        .serve_connection(TokioIo::new(stream), service) // 服务该连接。
                        .await;
                });
            }
        });
        Self { service, task } // 返回服务器实例。
    }
}

impl Drop for WorkloadApiServer { // 为测试服务器实现析构逻辑。
    fn drop(&mut self) { // 析构时执行。
        self.task.abort(); // 中止后台任务。
    }
}

fn jwt(header: serde_json::Value, claims: serde_json::Value) -> String { // 定义构造 JWT 的辅助函数。
    let encode = |value| { // 定义 JSON 的 Base64URL 编码闭包。
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(&value).unwrap()) // 序列化并编码。
    };
    format!("{}.{}.c2lnbmF0dXJl", encode(header), encode(claims)) // 拼接为 JWT 字符串。
}

fn svid(subject: &str, audience: &str, label: &str) -> JwtSvid { // 定义构造 SVID 的辅助函数。
    JwtSvid { // 返回 SVID 消息。
        spiffe_id: subject.to_owned(), // 设置 SPIFFE ID。
        svid: jwt( // 构造 JWT 令牌。
            serde_json::json!({"alg": "ES256", "typ": "JWT", "kid": "key-one"}), // JWT 头部。
            serde_json::json!({ // JWT 声明。
                "sub": subject, "aud": [audience], "exp": 4102444800_i64, "jti": label, // 主题、受众、过期时间、标识。
            }),
        ),
    }
}

fn source(path: &Path, spiffe_id: Option<&str>) -> AssertionSource { // 定义构造 SPIFFE 断言来源的辅助函数。
    let endpoint = url::Url::from_file_path(path) // 将路径转为文件 URL。
        .unwrap()
        .to_string()
        .replacen("file:", "unix:", 1); // 替换为 unix 方案。
    AssertionSource::Spiffe( // 构造 SPIFFE 断言来源。
        SpiffeWorkloadApi::new(&endpoint, AUDIENCE.to_owned(), spiffe_id.map(str::to_owned)) // 构造工作负载 API。
            .unwrap(),
    )
}

#[tokio::test] // 标记为异步测试函数。
async fn exchanges_and_refreshes_after_agent_restart_without_an_assertion_file() { // 测试代理重启后无需断言文件即可交换和刷新。
    let directory = tempfile::tempdir().unwrap(); // 创建临时目录。
    let socket = directory.path().join("agent socket"); // 计算套接字路径。
    let first_svid = svid(ID, AUDIENCE, "first"); // 构造第一个 SVID。
    let second_svid = svid(ID, AUDIENCE, "second"); // 构造第二个 SVID。
    let mut api = WorkloadApiServer::start( // 启动工作负载 API 服务器。
        &socket, // 套接字路径。
        Ok(JwtResponse { // 返回第一个 SVID。
            svids: vec![first_svid.clone()], // SVID 列表。
        }),
    );
    let tokens = MockServer::start().await; // 启动令牌模拟服务器。
    Mock::given(method("POST")) // 匹配 POST 请求。
        .respond_with(super::success("access-token", /*expires_in*/ 600)) // 返回成功响应。
        .expect(2) // 期望请求两次。
        .mount(&tokens) // 挂载模拟。
        .await;
    let exchange = Arc::new(super::make_exchange(source(&socket, Some(ID)), &tokens)); // 构造身份交换。
    let initial = exchange.resolve().await.unwrap(); // 执行初始交换。
    assert_eq!(initial, exchange.resolve().await.unwrap()); // 断言再次解析命中缓存。
    assert_eq!( // 断言请求内容正确。
        api.service.requests.lock().unwrap().as_slice(), // 获取记录的请求。
        &[JwtRequest { // 期望的请求。
            audience: vec![AUDIENCE.to_owned()], // 受众。
            spiffe_id: ID.to_owned(), // SPIFFE ID。
        }]
    );

    api.task.abort(); // 中止当前服务器任务。
    assert!((&mut api.task).await.unwrap_err().is_cancelled()); // 断言任务已取消。
    std::fs::remove_file(&socket).unwrap(); // 删除旧套接字文件。
    api = WorkloadApiServer::start( // 重新启动工作负载 API 服务器。
        &socket, // 套接字路径。
        Ok(JwtResponse { // 返回第二个 SVID。
            svids: vec![second_svid.clone()], // SVID 列表。
        }),
    );
    let mut refreshes = JoinSet::new(); // 创建刷新任务集合。
    for _ in 0..12 { // 启动 12 个并发刷新。
        let exchange = Arc::clone(&exchange); // 克隆交换引用。
        let version = initial.version(); // 获取初始令牌版本。
        refreshes.spawn(async move { exchange.refresh(version).await }); // 生成刷新任务。
    }
    while let Some(result) = refreshes.join_next().await { // 等待所有刷新任务。
        assert!(result.unwrap().unwrap().version() > initial.version()); // 断言版本已更新。
    }
    assert_eq!(api.service.requests.lock().unwrap().len(), 1); // 断言重启后只请求一次。
    let assertions: Vec<String> = tokens // 提取令牌请求中的断言。
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| {
            url::form_urlencoded::parse(&request.body) // 解析表单请求体。
                .find(|(key, _)| key == "assertion") // 找到断言字段。
                .unwrap()
                .1
                .into_owned()
        })
        .collect();
    assert_eq!(assertions, vec![first_svid.svid, second_svid.svid]); // 断言两次请求分别使用新旧 SVID。
}

#[tokio::test] // 标记为异步测试函数。
async fn exchanges_jwt_svids_without_optional_key_ids() { // 测试交换缺少可选密钥 ID 的 JWT SVID。
    let directory = tempfile::tempdir().unwrap(); // 创建临时目录。
    let socket = directory.path().join("agent.sock"); // 计算套接字路径。
    let api = WorkloadApiServer::start(&socket, Ok(JwtResponse { svids: vec![] })); // 启动工作负载 API 服务器。
    let tokens = MockServer::start().await; // 启动令牌模拟服务器。
    Mock::given(method("POST")) // 匹配 POST 请求。
        .respond_with(super::success("access-token", /*expires_in*/ 600)) // 返回成功响应。
        .mount(&tokens) // 挂载模拟。
        .await;
    let mut expected_assertions = Vec::new(); // 创建期望断言列表。
    for audience in [serde_json::json!(AUDIENCE), serde_json::json!([AUDIENCE])] { // 遍历两种受众格式。
        let token = jwt( // 构造 JWT 令牌。
            serde_json::json!({"alg": "ES256", "typ": "JWT"}), // 无 kid 的头部。
            serde_json::json!({"sub": ID, "aud": audience, "exp": 4102444800_i64}), // 声明。
        );
        *api.service.response.lock().unwrap() = Ok(JwtResponse { // 设置服务器响应。
            svids: vec![JwtSvid { // SVID 列表。
                spiffe_id: ID.to_owned(), // SPIFFE ID。
                svid: token.clone(), // 令牌。
            }],
        });
        for identity in [None, Some(ID)] { // 遍历未指定和指定 SPIFFE ID 两种情况。
            super::make_exchange(source(&socket, identity), &tokens) // 构造身份交换。
                .resolve()
                .await
                .unwrap();
            expected_assertions.push(token.clone()); // 记录期望断言。
        }
    }
    let assertions: Vec<String> = tokens // 提取令牌请求中的断言。
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| {
            url::form_urlencoded::parse(&request.body) // 解析表单请求体。
                .find(|(key, _)| key == "assertion") // 找到断言字段。
                .unwrap()
                .1
                .into_owned()
        })
        .collect();
    assert_eq!(assertions, expected_assertions); // 断言请求断言与期望一致。
}

#[tokio::test] // 标记为异步测试函数。
async fn refuses_ambiguous_or_mismatched_identities_and_redacts_agent_errors() { // 测试拒绝歧义或不匹配身份并脱敏代理错误。
    let directory = tempfile::tempdir().unwrap(); // 创建临时目录。
    let socket = directory.path().join("agent.sock"); // 计算套接字路径。
    let sole_svid = svid(ID, AUDIENCE, "one"); // 构造唯一 SVID。
    let api = WorkloadApiServer::start( // 启动工作负载 API 服务器。
        &socket, // 套接字路径。
        Ok(JwtResponse { // 返回唯一 SVID。
            svids: vec![sole_svid.clone()], // SVID 列表。
        }),
    );
    let selected_source = source(&socket, Some(ID)); // 构造指定 SPIFFE ID 的来源。
    let default_source = source(&socket, /*spiffe_id*/ None); // 构造未指定 SPIFFE ID 的来源。
    assert_eq!(default_source.acquire().await.unwrap(), sole_svid.svid); // 断言未指定时取唯一 SVID。
    for svids in [ // 遍历无效 SVID 组合。
        vec![], // 空列表。
        vec![svid(ID, "other-audience", "one")], // 受众不匹配。
        vec![svid("spiffe://example.org/other", AUDIENCE, "one")], // 身份不匹配。
    ] {
        *api.service.response.lock().unwrap() = Ok(JwtResponse { svids }); // 设置服务器响应。
        assert!(matches!( // 断言返回无效断言错误。
            selected_source.acquire().await, // 获取断言。
            Err(WorkloadIdentityError::InvalidAssertion) // 期望的错误类型。
        ));
    }
    *api.service.response.lock().unwrap() = Ok(JwtResponse { // 设置包含两个 SVID 的响应。
        svids: vec![svid(ID, AUDIENCE, "one"), svid(ID, AUDIENCE, "two")], // SVID 列表。
    });
    assert!(matches!( // 断言未指定时因歧义被拒绝。
        default_source.acquire().await, // 获取断言。
        Err(WorkloadIdentityError::AmbiguousSpiffeIdentity) // 期望的错误类型。
    ));
    for code in [ // 遍历 gRPC 错误码。
        Code::PermissionDenied, // 权限拒绝。
        Code::InvalidArgument, // 参数无效。
        Code::Unavailable, // 服务不可用。
    ] {
        *api.service.response.lock().unwrap() = Err(Status::new(code, "sensitive-agent-response")); // 设置错误响应。
        let error = selected_source.acquire().await.unwrap_err(); // 获取错误。
        assert!(matches!(error, WorkloadIdentityError::SpiffeRejected(actual) if actual == code)); // 断言错误码匹配。
        assert_eq!(error.is_transient(), code == Code::Unavailable); // 断言仅不可用错误可重试。
        assert!(!format!("{error:?} {error}").contains("sensitive-agent-response")); // 断言错误信息已脱敏。
    }
}

#[tokio::test] // 标记为异步测试函数。
async fn bounds_a_stalled_workload_api_connection() { // 测试对停滞的工作负载 API 连接设置上限。
    let directory = tempfile::tempdir().unwrap(); // 创建临时目录。
    let socket = directory.path().join("agent.sock"); // 计算套接字路径。
    let listener = UnixListener::bind(&socket).unwrap(); // 绑定 Unix 套接字。
    let source = source(&socket, /*spiffe_id*/ None); // 构造断言来源。
    let fetch = tokio::spawn(async move { source.acquire().await }); // 启动获取断言的异步任务。
    let (_connection, _) = listener.accept().await.unwrap(); // 接受连接但不作响应。
    tokio::time::pause(); // 暂停虚拟时间。
    tokio::time::advance(Duration::from_secs(11)).await; // 快进 11 秒以触发超时。
    assert!(matches!( // 断言返回 SPIFFE 不可用错误。
        fetch.await.unwrap(), // 等待获取断言结果。
        Err(WorkloadIdentityError::SpiffeUnavailable) // 期望的错误类型。
    ));
}