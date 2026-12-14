use std::path::PathBuf; // 引入拥有所有权的路径类型。
use std::sync::Arc; // 引入原子引用计数指针类型。
use std::sync::atomic::AtomicUsize; // 引入原子无符号计数类型。
use std::sync::atomic::Ordering; // 引入原子内存序枚举。
use std::time::Duration; // 引入时间间隔类型。

use codex_http_client::HttpClientFactory; // 引入 HTTP 客户端工厂。
use codex_http_client::OutboundProxyPolicy; // 引入出站代理策略类型。
use pretty_assertions::assert_eq; // 引入带友好差异对比的断言宏。
use tempfile::TempDir; // 引入临时目录类型。
use url::Url; // 引入 URL 类型。
use wiremock::Mock; // 引入 HTTP 模拟对象。
use wiremock::MockServer; // 引入 HTTP 模拟服务器。
use wiremock::ResponseTemplate; // 引入响应模板类型。
use wiremock::matchers::header; // 引入请求头匹配器。
use wiremock::matchers::method; // 引入 HTTP 方法匹配器。
use wiremock::matchers::path; // 引入请求路径匹配器。

use super::ACCESS_TOKEN_TYPE; // 引入访问令牌类型常量。
use super::JWT_BEARER_GRANT_TYPE; // 引入 JWT Bearer 授权类型常量。
use super::WorkloadIdentityExchange; // 引入工作负载身份交换类型。
use super::WorkloadIdentityToken; // 引入工作负载身份令牌类型。
use crate::ApiTokenMetadata; // 引入 API 令牌元数据。
use crate::AssertionSource; // 引入断言来源类型。
use crate::ChatgptTokenMetadata; // 引入 ChatGPT 令牌元数据。
use crate::WorkloadIdentityConfig; // 引入工作负载身份配置。
use crate::WorkloadIdentityError; // 引入工作负载身份错误类型。
use crate::WorkloadIdentityMetadata; // 引入工作负载身份元数据枚举。

fn assertion_file(assertion: &str) -> (TempDir, PathBuf) { // 定义创建断言文件的辅助函数。
    let temp_dir = TempDir::new().expect("tempdir"); // 创建临时目录。
    let path = temp_dir.path().join("identity-token"); // 计算断言文件路径。
    std::fs::write(&path, assertion).expect("write assertion"); // 写入断言内容。
    (temp_dir, path) // 返回临时目录句柄和文件路径。
}

fn make_exchange( // 定义构造工作负载身份交换的辅助函数。
    source: impl Into<AssertionSource>, // 断言来源。
    server: &MockServer, // 模拟服务器。
) -> WorkloadIdentityExchange { // 返回身份交换实例。
    WorkloadIdentityExchange::new( // 构造身份交换。
        WorkloadIdentityConfig::new( // 构造身份配置。
            "idpm_rule_one".to_string(), // 联邦规则 ID。
            source, // 断言来源。
            /*workload_identity_context*/ None, // 无工作负载上下文。
        )
        .expect("valid config"), // 断言配置有效。
        Url::parse(&format!("{}/oauth/token", server.uri())).expect("valid token URL"), // 构造令牌 URL。
        HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault), // 创建默认代理策略的 HTTP 客户端工厂。
    )
    .expect("valid exchange") // 断言交换构造成功。
}

#[cfg(unix)] // 仅在 Unix 平台编译。
#[path = "spiffe_tests.rs"] // 指定 SPIFFE 测试模块文件路径。
mod spiffe_tests; // 声明 SPIFFE 测试模块。

fn success_body(access_token: &str, expires_in: u64) -> serde_json::Value { // 定义构造 ChatGPT 成功响应体的辅助函数。
    serde_json::json!({ // 构造 JSON 值。
        "access_token": access_token, // 访问令牌。
        "issued_token_type": ACCESS_TOKEN_TYPE, // 签发的令牌类型。
        "token_type": "Bearer", // 令牌类型为 Bearer。
        "expires_in": expires_in, // 过期秒数。
        "scope": "openid profile email chatgpt.workspace.feature.allow-codex-local-access.access", // 授权范围。
        "chatgpt_account_id": "workspace-one", // 工作区账户 ID。
        "chatgpt_account_user_id": "membership-one", // 工作区成员 ID。
        "user_id": "user-one", // 用户 ID。
        "chatgpt_plan_type": "enterprise" // 套餐类型为企业版。
    })
}

fn success(access_token: &str, expires_in: u64) -> ResponseTemplate { // 定义构造成功响应的辅助函数。
    ResponseTemplate::new(200).set_body_json(success_body(access_token, expires_in)) // 返回 200 及成功响应体。
}

fn api_success_body(access_token: &str) -> serde_json::Value { // 定义构造 API 成功响应体的辅助函数。
    serde_json::json!({ // 构造 JSON 值。
        "access_token": access_token, // 访问令牌。
        "issued_token_type": ACCESS_TOKEN_TYPE, // 签发的令牌类型。
        "token_type": "Bearer", // 令牌类型为 Bearer。
        "expires_in": 600, // 过期秒数。
        "wif_product": "api", // 产品类型为 API。
        "api_organization_id": "org-one", // API 组织 ID。
        "api_project_id": "proj-one", // API 项目 ID。
        "user_id": "service-account-one" // 服务账户 ID。
    })
}

#[tokio::test] // 标记为异步测试函数。
async fn exchange_sends_same_contract_for_both_products_and_caches_valid_response() { // 测试两种产品使用同一契约并缓存有效响应。
    for product in [None, Some("chatgpt"), Some("api")] { // 遍历三种产品类型。
        let (mut body, metadata) = if product == Some("api") { // 如果是 API 产品。
            (
                api_success_body("sensitive-access-token"), // API 成功响应体。
                WorkloadIdentityMetadata::Api(ApiTokenMetadata { // API 令牌元数据。
                    api_organization_id: "org-one".to_string(), // API 组织 ID。
                    api_project_id: "proj-one".to_string(), // API 项目 ID。
                    user_id: "service-account-one".to_string(), // 服务账户 ID。
                }),
            )
        } else { // 否则为 ChatGPT 产品。
            (
                success_body("sensitive-access-token", /*expires_in*/ 600), // ChatGPT 成功响应体。
                WorkloadIdentityMetadata::Chatgpt(ChatgptTokenMetadata { // ChatGPT 令牌元数据。
                    chatgpt_account_id: "workspace-one".to_string(), // 工作区账户 ID。
                    chatgpt_account_user_id: "membership-one".to_string(), // 工作区成员 ID。
                    chatgpt_plan_type: Some("enterprise".to_string()), // 套餐类型为企业版。
                    scope: "openid profile email chatgpt.workspace.feature.allow-codex-local-access.access"
                        .to_string(), // 授权范围。
                    user_id: "user-one".to_string(), // 用户 ID。
                }),
            )
        };
        if let Some(product) = product { // 如果指定了产品类型。
            body["wif_product"] = product.into(); // 在响应体中写入产品类型。
        }
        let server = MockServer::start().await; // 启动模拟服务器。
        Mock::given(method("POST")) // 匹配 POST 请求。
            .and(path("/oauth/token")) // 匹配令牌路径。
            .and(header("content-type", "application/x-www-form-urlencoded")) // 匹配表单内容类型。
            .respond_with(ResponseTemplate::new(200).set_body_json(body)) // 返回 200 及响应体。
            .mount(&server) // 挂载模拟。
            .await;
        let (_temp_dir, assertion_path) = assertion_file("assertion-one\n"); // 创建断言文件。
        let exchange = make_exchange(assertion_path, &server); // 构造身份交换。

        let expected = WorkloadIdentityToken { // 构造期望的令牌。
            access_token: "sensitive-access-token".to_string(), // 访问令牌。
            expires_in: 600, // 过期秒数。
            metadata, // 令牌元数据。
            version: 1, // 令牌版本。
        };
        assert_eq!(exchange.resolve().await.expect("exchange"), expected); // 断言首次交换得到期望令牌。
        assert_eq!(exchange.resolve().await.expect("cached token"), expected); // 断言再次解析命中缓存。
        assert!(!format!("{expected:?}").contains("sensitive-access-token")); // 断言调试输出不泄露敏感令牌。

        let requests = server.received_requests().await.expect("requests"); // 获取已接收请求。
        assert_eq!(requests.len(), 1); // 断言只发送了一次请求。
        assert_eq!( // 断言请求体表单字段。
            url::form_urlencoded::parse(&requests[0].body) // 解析表单请求体。
                .into_owned() // 转为拥有所有权的键值对。
                .collect::<Vec<_>>(), // 收集为向量。
            vec![ // 期望的表单字段。
                ("grant_type".to_string(), JWT_BEARER_GRANT_TYPE.to_string()), // 授权类型。
                ("assertion".to_string(), "assertion-one".to_string()), // 断言内容。
                (
                    "federation_rule_id".to_string(),
                    "idpm_rule_one".to_string()
                ), // 联邦规则 ID。
            ]
        );
    }
}

#[tokio::test] // 标记为异步测试函数。
async fn exchange_rejects_unknown_products_and_incomplete_api_identity() { // 测试拒绝未知产品和缺失 API 身份字段。
    let mut invalid_responses = Vec::new(); // 创建无效响应列表。
    for product in [serde_json::json!("unknown"), serde_json::Value::Null] { // 遍历未知产品类型。
        let mut body = success_body("access-one", /*expires_in*/ 600); // 构造基础成功响应体。
        body["wif_product"] = product; // 写入未知产品类型。
        invalid_responses.push(body); // 加入无效响应列表。
    }
    for field in [ // 遍历 API 身份必需字段。
        "wif_product", // 产品类型。
        "api_organization_id", // API 组织 ID。
        "api_project_id", // API 项目 ID。
        "user_id", // 用户 ID。
    ] {
        let mut body = api_success_body("access-one"); // 构造 API 成功响应体。
        body.as_object_mut().expect("response object").remove(field); // 删除该字段。
        invalid_responses.push(body); // 加入无效响应列表。
        let mut body = api_success_body("access-one"); // 构造 API 成功响应体。
        body[field] = " ".into(); // 将该字段设为空白字符串。
        invalid_responses.push(body); // 加入无效响应列表。
    }
    let (_temp_dir, assertion_path) = assertion_file("assertion-one"); // 创建断言文件。
    for body in invalid_responses { // 遍历每个无效响应。
        let server = MockServer::start().await; // 启动模拟服务器。
        Mock::given(method("POST")) // 匹配 POST 请求。
            .and(path("/oauth/token")) // 匹配令牌路径。
            .respond_with(ResponseTemplate::new(200).set_body_json(body)) // 返回无效响应体。
            .expect(1) // 期望只请求一次。
            .mount(&server) // 挂载模拟。
            .await;
        let exchange = make_exchange(assertion_path.clone(), &server); // 构造身份交换。
        assert!(matches!( // 断言返回无效交换响应错误。
            exchange.resolve().await, // 执行身份交换。
            Err(WorkloadIdentityError::InvalidExchangeResponse) // 期望的错误类型。
        ));
    }
}

#[tokio::test] // 标记为异步测试函数。
async fn exchange_forwards_optional_workload_context_without_parsing() { // 测试原样转发可选工作负载上下文。
    let server = MockServer::start().await; // 启动模拟服务器。
    Mock::given(method("POST")) // 匹配 POST 请求。
        .and(path("/oauth/token")) // 匹配令牌路径。
        .and(header("content-type", "application/x-www-form-urlencoded")) // 匹配表单内容类型。
        .respond_with(success("sensitive-access-token", /*expires_in*/ 600)) // 返回成功响应。
        .mount(&server) // 挂载模拟。
        .await;
    let (_temp_dir, assertion_path) = assertion_file("assertion-one"); // 创建断言文件。
    let context = "server-validates-this-raw-value"; // 定义原始工作负载上下文。
    let config = WorkloadIdentityConfig::new( // 构造身份配置。
        "idpm_rule_one".to_string(), // 联邦规则 ID。
        assertion_path, // 断言来源。
        /*workload_identity_context*/ Some(context.to_string()), // 设置工作负载上下文。
    )
    .expect("valid config"); // 断言配置有效。
    let exchange = WorkloadIdentityExchange::new( // 构造身份交换。
        config, // 身份配置。
        Url::parse(&format!("{}/oauth/token", server.uri())).expect("valid token URL"), // 构造令牌 URL。
        HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault), // 创建默认代理策略的 HTTP 客户端工厂。
    )
    .expect("valid exchange"); // 断言交换构造成功。

    exchange.resolve().await.expect("exchange"); // 执行身份交换。

    let requests = server.received_requests().await.expect("requests"); // 获取已接收请求。
    assert_eq!(requests.len(), 1); // 断言只发送了一次请求。
    assert_eq!( // 断言请求体包含工作负载上下文。
        url::form_urlencoded::parse(&requests[0].body) // 解析表单请求体。
            .into_owned() // 转为拥有所有权的键值对。
            .collect::<Vec<_>>(), // 收集为向量。
        vec![ // 期望的表单字段。
            ("grant_type".to_string(), JWT_BEARER_GRANT_TYPE.to_string()), // 授权类型。
            ("assertion".to_string(), "assertion-one".to_string()), // 断言内容。
            (
                "federation_rule_id".to_string(),
                "idpm_rule_one".to_string()
            ), // 联邦规则 ID。
            ("workload_identity_context".to_string(), context.to_string()), // 工作负载上下文。
        ]
    );
}

#[tokio::test] // 标记为异步测试函数。
async fn concurrent_resolve_and_rejected_token_refresh_are_single_flight() { // 测试并发解析和被拒令牌刷新均为单飞。
    let server = MockServer::start().await; // 启动模拟服务器。
    let calls = Arc::new(AtomicUsize::new(0)); // 创建请求计数。
    Mock::given(method("POST")) // 匹配 POST 请求。
        .respond_with({ // 设置动态响应。
            let calls = Arc::clone(&calls); // 克隆计数引用。
            move |_request: &wiremock::Request| { // 闭包接收请求。
                let call = calls.fetch_add(1, Ordering::SeqCst) + 1; // 原子递增计数并取得当前序号。
                success(&format!("access-{call}"), /*expires_in*/ 600) // 返回带序号的令牌。
                    .set_delay(Duration::from_millis(50)) // 延迟 50 毫秒以制造并发。
            }
        })
        .mount(&server) // 挂载模拟。
        .await;
    let (_temp_dir, assertion_path) = assertion_file("assertion-one"); // 创建断言文件。
    let exchange = Arc::new(make_exchange(assertion_path.clone(), &server)); // 以原子引用封装身份交换。

    let resolves = (0..8) // 启动 8 个并发解析任务。
        .map(|_| {
            let exchange = Arc::clone(&exchange); // 克隆交换引用。
            tokio::spawn(async move { exchange.resolve().await }) // 生成异步任务。
        })
        .collect::<Vec<_>>();
    let mut initial = None; // 初始化令牌变量。
    for resolve in resolves { // 等待所有解析任务。
        let token = resolve.await.expect("join resolve").expect("resolve"); // 获取令牌。
        assert_eq!(token.access_token, "access-1"); // 断言所有任务共享首个令牌。
        initial = Some(token); // 记录令牌。
    }
    tokio::fs::write(&assertion_path, "assertion-two\n") // 轮换断言文件内容。
        .await
        .expect("rotate assertion");
    let version = initial.expect("initial token").version(); // 获取初始令牌版本。
    let refreshes = (0..8) // 启动 8 个并发刷新任务。
        .map(|_| {
            let exchange = Arc::clone(&exchange); // 克隆交换引用。
            tokio::spawn(async move { exchange.refresh(version).await }) // 生成异步任务。
        })
        .collect::<Vec<_>>();
    for refresh in refreshes { // 等待所有刷新任务。
        assert_eq!( // 断言所有任务共享第二个令牌。
            refresh
                .await
                .expect("join refresh")
                .expect("refresh")
                .access_token,
            "access-2"
        );
    }

    assert_eq!(calls.load(Ordering::SeqCst), 2); // 断言总共只请求了两次。
    assert_eq!( // 断言两次请求使用了轮换前后的断言。
        server
            .received_requests()
            .await
            .expect("requests")
            .iter()
            .map(|request| { // 提取每个请求的断言字段。
                url::form_urlencoded::parse(&request.body)
                    .find(|(name, _)| name == "assertion")
                    .map(|(_, value)| value.into_owned())
                    .expect("assertion field")
            })
            .collect::<Vec<_>>(),
        vec!["assertion-one", "assertion-two"]
    );
}

#[tokio::test] // 标记为异步测试函数。
async fn rejected_token_waiting_on_proactive_fallback_still_forces_refresh() { // 测试等待主动刷新回退的被拒令牌仍强制刷新。
    let server = MockServer::start().await; // 启动模拟服务器。
    let calls = Arc::new(AtomicUsize::new(0)); // 创建请求计数。
    Mock::given(method("POST")) // 匹配 POST 请求。
        .respond_with({ // 设置动态响应。
            let calls = Arc::clone(&calls); // 克隆计数引用。
            move |_request: &wiremock::Request| match calls.fetch_add(1, Ordering::SeqCst) { // 按调用序号分支。
                0 => success("access-one", /*expires_in*/ 600), // 首次成功。
                1 => ResponseTemplate::new(503).set_delay(Duration::from_millis(200)), // 第二次返回 503 并延迟。
                2.. => success("access-three", /*expires_in*/ 600), // 之后成功返回新令牌。
            }
        })
        .mount(&server) // 挂载模拟。
        .await;
    let (_temp_dir, assertion_path) = assertion_file("assertion-one"); // 创建断言文件。
    let exchange = Arc::new(make_exchange(assertion_path, &server)); // 以原子引用封装身份交换。
    let initial = exchange.resolve().await.expect("initial exchange"); // 执行初始交换。
    exchange
        .state
        .lock()
        .await
        .cached
        .as_mut()
        .expect("cached token")
        .refresh_at = std::time::Instant::now(); // 将刷新时间设为当前以触发主动刷新。

    let proactive = tokio::spawn({ // 启动主动刷新任务。
        let exchange = Arc::clone(&exchange); // 克隆交换引用。
        async move { exchange.resolve().await } // 异步解析。
    });
    tokio::time::timeout(Duration::from_secs(1), async { // 等待主动交换开始。
        while calls.load(Ordering::SeqCst) < 2 { // 直到请求计数达到 2。
            tokio::task::yield_now().await; // 让出执行权。
        }
    })
    .await
    .expect("proactive exchange started");

    let forced = exchange.refresh(initial.version()); // 发起强制刷新。
    tokio::pin!(forced); // 固定 future 以便复用。
    assert!( // 断言强制刷新会等待主动交换。
        tokio::time::timeout(Duration::from_millis(20), forced.as_mut()) // 限时等待强制刷新。
            .await
            .is_err(),
        "forced refresh should wait for the proactive exchange"
    );
    let fallback = proactive // 等待主动刷新任务。
        .await
        .expect("join proactive refresh")
        .expect("cached fallback");
    assert_eq!(fallback.access_token, initial.access_token); // 断言回退使用仍有效的旧令牌。

    let refreshed = forced.await.expect("forced refresh"); // 等待强制刷新完成。
    assert_eq!(refreshed.access_token, "access-three"); // 断言强制刷新得到新令牌。
    assert_ne!(refreshed.version(), initial.version()); // 断言令牌版本已变化。
    assert_eq!(calls.load(Ordering::SeqCst), 3); // 断言总共请求了三次。
}

#[tokio::test] // 标记为异步测试函数。
async fn transient_proactive_refresh_failure_uses_still_valid_token() { // 测试主动刷新临时失败时使用仍有效的令牌。
    let server = MockServer::start().await; // 启动模拟服务器。
    let calls = Arc::new(AtomicUsize::new(0)); // 创建请求计数。
    Mock::given(method("POST")) // 匹配 POST 请求。
        .respond_with({ // 设置动态响应。
            let calls = Arc::clone(&calls); // 克隆计数引用。
            move |_request: &wiremock::Request| { // 闭包接收请求。
                if calls.fetch_add(1, Ordering::SeqCst) == 0 { // 首次调用成功。
                    success("access-one", /*expires_in*/ 4) // 返回短有效期令牌。
                } else { // 后续调用失败。
                    ResponseTemplate::new(503).set_body_string("sensitive server detail") // 返回 503 及敏感详情。
                }
            }
        })
        .mount(&server) // 挂载模拟。
        .await;
    let (_temp_dir, assertion_path) = assertion_file("assertion-one"); // 创建断言文件。
    let exchange = make_exchange(assertion_path, &server); // 构造身份交换。
    let initial = exchange.resolve().await.expect("initial exchange"); // 执行初始交换。
    exchange
        .state
        .lock()
        .await
        .cached
        .as_mut()
        .expect("cached token")
        .refresh_at = std::time::Instant::now(); // 将刷新时间设为当前以触发主动刷新。

    let fallback = exchange.resolve().await.expect("cached fallback"); // 主动刷新失败后回退到缓存令牌。
    assert_eq!(fallback.access_token, initial.access_token); // 断言回退使用旧令牌。
    assert_eq!(fallback.version(), initial.version()); // 断言令牌版本未变。
    assert_eq!(exchange.resolve().await.expect("delayed retry"), fallback); // 断言延迟重试仍返回缓存令牌。
    assert_eq!(calls.load(Ordering::SeqCst), 2); // 断言总共请求了两次。
}

#[test] // 标记为测试函数。
fn configuration_requires_an_absolute_file_and_secure_token_url() { // 测试配置要求绝对路径文件和安全的令牌 URL。
    assert!(matches!( // 断言相对路径被拒绝。
        WorkloadIdentityConfig::new( // 构造身份配置。
            "idpm_rule_one".to_string(), // 联邦规则 ID。
            PathBuf::from("relative.jwt"), // 相对路径断言文件。
            /*workload_identity_context*/ None, // 无工作负载上下文。
        ),
        Err(WorkloadIdentityError::AssertionFileMustBeAbsolute) // 期望的错误类型。
    ));

    let (_temp_dir, assertion_path) = assertion_file("assertion-one"); // 创建断言文件。
    let config = WorkloadIdentityConfig::new( // 构造身份配置。
        "idpm_rule_one".to_string(), // 联邦规则 ID。
        assertion_path, // 绝对路径断言文件。
        /*workload_identity_context*/ None, // 无工作负载上下文。
    )
    .expect("valid config"); // 断言配置有效。
    assert!(matches!( // 断言非 HTTPS 的令牌 URL 被拒绝。
        WorkloadIdentityExchange::new( // 构造身份交换。
            config, // 身份配置。
            Url::parse("http://auth.example.com/oauth/token").expect("parse URL"), // 非 HTTPS URL。
            HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault), // 创建默认代理策略的 HTTP 客户端工厂。
        ),
        Err(WorkloadIdentityError::InvalidTokenUrl) // 期望的错误类型。
    ));
}

#[tokio::test] // 标记为异步测试函数。
async fn exchange_rejects_oversized_assertions_and_incomplete_responses() { // 测试拒绝超大断言和不完整响应。
    let server = MockServer::start().await; // 启动模拟服务器。
    Mock::given(method("POST")) // 匹配 POST 请求。
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ // 返回缺少字段的响应体。
            "access_token": "access-one", // 访问令牌。
            "issued_token_type": ACCESS_TOKEN_TYPE, // 签发的令牌类型。
            "token_type": "Bearer", // 令牌类型为 Bearer。
            "expires_in": 600, // 过期秒数。
            "scope": "openid", // 授权范围。
            "chatgpt_account_id": "workspace-one", // 工作区账户 ID。
            "user_id": "user-one" // 用户 ID。
        })))
        .mount(&server) // 挂载模拟。
        .await;
    let (_temp_dir, assertion_path) = assertion_file(&"x".repeat(16 * 1024 + 1)); // 创建超过上限的断言文件。
    let exchange = make_exchange(assertion_path.clone(), &server); // 构造身份交换。
    assert!(matches!( // 断言超大断言被拒绝。
        exchange.resolve().await, // 执行身份交换。
        Err(WorkloadIdentityError::AssertionTooLarge) // 期望的错误类型。
    ));

    tokio::fs::write(&assertion_path, "valid-assertion") // 替换为有效断言。
        .await
        .expect("replace assertion");
    assert!(matches!( // 断言不完整响应被拒绝。
        exchange.resolve().await, // 执行身份交换。
        Err(WorkloadIdentityError::InvalidExchangeResponse) // 期望的错误类型。
    ));
}

#[tokio::test] // 标记为异步测试函数。
async fn managed_exchange_denies_before_reading_assertion_or_sending() { // 测试受管交换在读取断言或发送前即拒绝。
    let server = MockServer::start().await; // 启动模拟服务器。
    let (_home, assertion_path) = assertion_file("assertion"); // 创建断言文件。
    std::fs::remove_file(&assertion_path).unwrap(); // 删除断言文件以证明不会读取。
    let controller = codex_http_client::NetworkPolicyController::default(); // 创建默认网络策略控制器。
    let exchange = WorkloadIdentityExchange::new( // 构造带网络策略的身份交换。
        WorkloadIdentityConfig::new( // 构造身份配置。
            "rule".into(), // 联邦规则 ID。
            assertion_path, // 断言来源。
            /*workload_identity_context*/ None, // 无工作负载上下文。
        )
        .unwrap(),
        Url::parse(&format!("{}/oauth/token", server.uri())).unwrap(), // 构造令牌 URL。
        HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault) // 创建默认代理策略的 HTTP 客户端工厂。
            .with_network_policy(controller.policy()), // 附加网络策略。
    )
    .unwrap();
    assert!(matches!( // 断言未发布策略时被拒绝。
        exchange.resolve().await, // 执行身份交换。
        Err(WorkloadIdentityError::Policy(
            codex_http_client::NetworkPolicyDenied::Unavailable // 期望的策略不可用错误。
        ))
    ));
    assert!(server.received_requests().await.unwrap().is_empty()); // 断言没有发出请求。
    controller.publish( // 发布受限目的地策略。
        controller.policy().revision(), // 当前策略版本。
        codex_http_client::DestinationPolicy::Restricted {
            allowed_hosts: Default::default(), // 允许主机为空。
        },
    );
    assert!(matches!( // 断言受限策略下目的地被拒绝。
        exchange.resolve().await, // 执行身份交换。
        Err(WorkloadIdentityError::Policy(
            codex_http_client::NetworkPolicyDenied::Destination // 期望的目的地拒绝错误。
        ))
    ));
    assert!(server.received_requests().await.unwrap().is_empty()); // 断言没有发出请求。
}

#[tokio::test] // 标记为异步测试函数。
async fn managed_exchange_revokes_an_active_token_response() { // 测试受管交换会撤销进行中的令牌响应。
    let server = MockServer::start().await; // 启动模拟服务器。
    Mock::given(method("POST")) // 匹配 POST 请求。
        .respond_with( // 设置延迟响应。
            success("token", /*expires_in*/ 600).set_delay(Duration::from_secs(/*secs*/ 30)), // 延迟 30 秒的成功响应。
        )
        .expect(/*r*/ 1) // 期望只请求一次。
        .mount(&server) // 挂载模拟。
        .await;
    let (_home, assertion_path) = assertion_file("assertion"); // 创建断言文件。
    let controller = codex_http_client::NetworkPolicyController::default(); // 创建默认网络策略控制器。
    controller.publish( // 发布不受限目的地策略。
        controller.policy().revision(), // 当前策略版本。
        codex_http_client::DestinationPolicy::Unrestricted, // 不受限策略。
    );
    let exchange = WorkloadIdentityExchange::new( // 构造带网络策略的身份交换。
        WorkloadIdentityConfig::new( // 构造身份配置。
            "rule".into(), // 联邦规则 ID。
            assertion_path, // 断言来源。
            /*workload_identity_context*/ None, // 无工作负载上下文。
        )
        .unwrap(),
        Url::parse(&format!("{}/oauth/token", server.uri())).unwrap(), // 构造令牌 URL。
        HttpClientFactory::new(OutboundProxyPolicy::ReqwestDefault) // 创建默认代理策略的 HTTP 客户端工厂。
            .with_network_policy(controller.policy()), // 附加网络策略。
    )
    .unwrap();
    let revoke = async { // 定义撤销任务。
        while server.received_requests().await.unwrap().is_empty() { // 等待请求发出。
            tokio::time::sleep(Duration::from_millis(/*millis*/ 10)).await; // 短暂休眠。
        }
        controller.publish( // 发布受限目的地策略以撤销。
            controller.policy().revision(), // 当前策略版本。
            codex_http_client::DestinationPolicy::Restricted {
                allowed_hosts: Default::default(), // 允许主机为空。
            },
        );
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(/*secs*/ 5), async { // 限时并发执行交换与撤销。
        tokio::join!(exchange.resolve(), revoke) // 并发执行两个任务。
    })
    .await
    .unwrap();
    assert!(matches!( // 断言进行中的响应被撤销。
        result, // 身份交换结果。
        Err(WorkloadIdentityError::Policy(
            codex_http_client::NetworkPolicyDenied::Revoked // 期望的撤销错误。
        ))
    ));
}