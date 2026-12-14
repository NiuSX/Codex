use std::fmt; // 引入格式化 trait。
use std::sync::atomic::AtomicU64; // 引入原子无符号 64 位整数类型。
use std::sync::atomic::Ordering; // 引入原子内存序枚举。
use std::time::Duration; // 引入时间间隔类型。
use std::time::Instant; // 引入时间点类型。

use codex_http_client::ClientRouteClass; // 引入客户端路由类别。
use codex_http_client::HttpClient; // 引入 HTTP 客户端类型。
use codex_http_client::HttpClientBuilder; // 引入 HTTP 客户端构建器。
use codex_http_client::HttpClientFactory; // 引入 HTTP 客户端工厂。
use serde::Deserialize; // 引入反序列化 trait。
use tokio::sync::Mutex; // 引入异步互斥锁类型。
use url::Host; // 引入 URL 主机类型。
use url::Url; // 引入 URL 类型。

use crate::WorkloadIdentityConfig; // 引入工作负载身份配置。
use crate::WorkloadIdentityError; // 引入工作负载身份错误类型。

const ACCESS_TOKEN_TYPE: &str = "urn:ietf:params:oauth:token-type:access_token"; // 定义访问令牌类型标识。
const JWT_BEARER_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:jwt-bearer"; // 定义 JWT Bearer 授权类型标识。
const MAX_ACCESS_TOKEN_LIFETIME: Duration = Duration::from_secs(60 * 60); // 定义访问令牌最长有效期为 1 小时。
const MAX_RESPONSE_BYTES: usize = 1024 * 1024; // 定义响应最大字节数为 1 MiB。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30); // 定义请求超时时间为 30 秒。
const TRANSIENT_FAILURE_RETRY_DELAY: Duration = Duration::from_secs(30); // 定义临时失败重试延迟为 30 秒。

/// Exchanges assertions and retains only the current short-lived access token in memory.
/// 交换断言，并只在内存中保留当前短期访问令牌。
pub struct WorkloadIdentityExchange { // 定义工作负载身份交换结构体。
    network_policy: codex_http_client::NetworkPolicy, // 网络策略。
    client: HttpClient, // HTTP 客户端。
    completed_attempts: AtomicU64, // 已完成的交换尝试次数。
    config: WorkloadIdentityConfig, // 工作负载身份配置。
    state: Mutex<CacheState>, // 缓存状态（由异步互斥锁保护）。
    token_url: Url, // 令牌 URL。
}

impl WorkloadIdentityExchange { // 为工作负载身份交换实现方法。
    /// Creates an exchange against a token URL selected by the trusted caller.
    /// 针对受信任调用方选定的令牌 URL 创建交换。
    ///
    /// HTTP is accepted only for loopback development servers. The supplied factory governs
    /// 仅对回环开发服务器接受 HTTP，提供的工厂负责。
    /// production proxy and custom-CA policy; loopback requests connect directly.
    /// 生产环境的代理和自定义 CA 策略；回环请求直接连接。
    pub fn new( // 定义构造交换的函数。
        config: WorkloadIdentityConfig, // 工作负载身份配置。
        token_url: Url, // 令牌 URL。
        http_client_factory: HttpClientFactory, // HTTP 客户端工厂。
    ) -> Result<Self, WorkloadIdentityError> { // 返回构造结果。
        let is_loopback = validate_token_url(&token_url)?; // 校验令牌 URL 并判断是否为回环地址。
        let builder = HttpClientBuilder::new() // 创建 HTTP 客户端构建器。
            .without_redirects() // 禁止重定向。
            .without_request_logging(); // 禁止请求日志记录。
        let client = if is_loopback { // 如果是回环地址。
            builder
                .build_direct() // 直接连接，不使用代理。
                .map_err(|_| WorkloadIdentityError::HttpClientConfiguration) // 构建失败返回配置错误。
        } else { // 否则使用出站代理策略。
            builder
                .build_respecting_outbound_proxy_policy( // 按出站代理策略构建客户端。
                    &http_client_factory, // HTTP 客户端工厂。
                    token_url.as_str(), // 令牌 URL 字符串。
                    ClientRouteClass::Auth, // 认证类路由。
                )
                .map_err(|_| WorkloadIdentityError::HttpClientConfiguration) // 构建失败返回配置错误。
        }?;
        Ok(Self { // 返回构造结果。
            network_policy: http_client_factory.network_policy().clone(), // 克隆网络策略。
            client, // 存储 HTTP 客户端。
            completed_attempts: AtomicU64::new(0), // 初始化交换尝试计数。
            config, // 存储配置。
            state: Mutex::new(CacheState::default()), // 初始化缓存状态。
            token_url, // 存储令牌 URL。
        })
    }

    /// Returns a cached token when possible and otherwise performs one shared exchange.
    /// 尽可能返回缓存令牌，否则执行一次共享的交换。
    #[expect( // 添加 lint 预期标注。
        clippy::await_holding_invalid_type, // 忽略持有无效类型跨越 await 的 lint。
        reason = "the mutex intentionally provides single-flight exchange ownership" // 说明互斥锁有意提供单飞交换所有权。
    )]
    pub async fn resolve(&self) -> Result<WorkloadIdentityToken, WorkloadIdentityError> { // 定义异步解析令牌的函数。
        let observed_attempts = self.completed_attempts.load(Ordering::Acquire); // 记录当前尝试计数。
        let mut state = self.state.lock().await; // 获取缓存状态锁。
        let now = Instant::now(); // 获取当前时间。
        if let Some(cached) = &state.cached // 如果存在缓存令牌。
            && cached.refresh_at > now // 且尚未到刷新时间。
            && let Some(token) = cached.token_at(now) // 且令牌仍有效。
        {
            return Ok(token); // 直接返回缓存令牌。
        }
        if self.completed_attempts.load(Ordering::Acquire) != observed_attempts { // 如果等待期间有其他交换完成。
            if let Some(error) = state.last_attempt_error.clone() { // 如果有最近一次错误。
                return Err(error); // 返回该错误。
            }
            if let Some(token) = state // 如果有可用缓存令牌。
                .cached
                .as_ref()
                .and_then(|cached| cached.token_at(now))
            {
                return Ok(token); // 返回缓存令牌。
            }
        }
        let valid_from = Instant::now(); // 记录令牌有效起始时间。
        let result = match self.exchange_uncached().await { // 执行非缓存交换。
            Ok(token) => state.store(token, valid_from, Instant::now()), // 成功则存储令牌。
            Err(error) if error.is_transient() => { // 如果是临时错误。
                let now = Instant::now(); // 获取当前时间。
                match state.cached.as_mut() { // 尝试使用仍有效的缓存令牌回退。
                    Some(cached) if cached.expires_at > now => { // 如果缓存令牌尚未过期。
                        cached.refresh_at =
                            std::cmp::min(now + TRANSIENT_FAILURE_RETRY_DELAY, cached.expires_at); // 设置下次刷新时间。
                        cached
                            .token_at(now)
                            .ok_or(WorkloadIdentityError::InvalidExchangeResponse) // 返回缓存令牌或错误。
                    }
                    _ => Err(error), // 无可用缓存则返回错误。
                }
            }
            Err(error) => Err(error), // 非临时错误直接返回。
        };
        self.complete_attempt(&mut state, result.as_ref().err()); // 记录本次尝试结果。
        result // 返回结果。
    }

    /// Exchanges after a downstream service rejects `observed_token_version`.
    /// 在下游服务拒绝 `observed_token_version` 后执行交换。
    ///
    /// Concurrent callers that rejected the same token share the first caller's result.
    /// 拒绝同一令牌的并发调用方共享首个调用方的结果。
    #[expect( // 添加 lint 预期标注。
        clippy::await_holding_invalid_type, // 忽略持有无效类型跨越 await 的 lint。
        reason = "the mutex intentionally provides single-flight exchange ownership" // 说明互斥锁有意提供单飞交换所有权。
    )]
    pub async fn refresh( // 定义异步刷新令牌的函数。
        &self, // 交换实例引用。
        observed_token_version: u64, // 被拒绝的令牌版本。
    ) -> Result<WorkloadIdentityToken, WorkloadIdentityError> { // 返回刷新结果。
        let observed_attempts = self.completed_attempts.load(Ordering::Acquire); // 记录当前尝试计数。
        let mut state = self.state.lock().await; // 获取缓存状态锁。
        if state.token_generation != observed_token_version // 如果令牌版本已变化。
            && let Some(token) = state // 且有可用缓存令牌。
                .cached
                .as_ref()
                .and_then(|cached| cached.token_at(Instant::now()))
        {
            return Ok(token); // 直接返回新令牌。
        }
        if self.completed_attempts.load(Ordering::Acquire) != observed_attempts // 如果等待期间有其他交换完成。
            && let Some(error) = state.last_attempt_error.clone() // 且有最近一次错误。
        {
            return Err(error); // 返回该错误。
        }

        state.cached = None; // 清除缓存令牌以强制刷新。
        let valid_from = Instant::now(); // 记录令牌有效起始时间。
        let result = self
            .exchange_uncached() // 执行非缓存交换。
            .await
            .and_then(|token| state.store(token, valid_from, Instant::now())); // 成功则存储令牌。
        self.complete_attempt(&mut state, result.as_ref().err()); // 记录本次尝试结果。
        result // 返回结果。
    }

    /// Drops the cached token only when it is still the token the caller rejected.
    /// 仅当缓存令牌仍是调用方所拒绝的令牌时才丢弃它。
    pub async fn invalidate_if_current(&self, observed_token_version: u64) { // 定义按版本失效缓存的函数。
        let mut state = self.state.lock().await; // 获取缓存状态锁。
        if state.token_generation == observed_token_version { // 如果令牌版本仍是调用方观察到的那一版。
            state.cached = None; // 清除缓存令牌。
            state.last_attempt_error = None; // 清除最近一次错误。
        }
    }

    fn complete_attempt(&self, state: &mut CacheState, error: Option<&WorkloadIdentityError>) { // 定义记录一次尝试完成的函数。
        state.last_attempt_error = error.cloned(); // 记录最近一次错误。
        self.completed_attempts.fetch_add(1, Ordering::Release); // 原子递增尝试计数。
    }

    async fn exchange_uncached(&self) -> Result<WorkloadIdentityToken, WorkloadIdentityError> { // 定义执行非缓存交换的函数。
        let permit = self.network_policy.acquire(&self.token_url)?; // 获取网络策略许可。
        permit
            .run(async { // 在许可下执行异步块。
                let assertion = self.config.assertion_source.acquire().await?; // 获取断言。
                let body = { // 构造表单请求体。
                    let mut serializer = url::form_urlencoded::Serializer::new(String::new()); // 创建表单序列化器。
                    serializer
                        .append_pair("grant_type", JWT_BEARER_GRANT_TYPE) // 添加授权类型。
                        .append_pair("assertion", &assertion) // 添加断言。
                        .append_pair("federation_rule_id", &self.config.federation_rule_id); // 添加联邦规则 ID。
                    if let Some(context) = &self.config.workload_identity_context { // 如果有工作负载上下文。
                        serializer.append_pair("workload_identity_context", context); // 添加上下文。
                    }
                    serializer.finish() // 完成序列化。
                };
                let response = self
                    .client
                    .post(self.token_url.as_str()) // 发起 POST 请求。
                    .header("content-type", "application/x-www-form-urlencoded") // 设置表单内容类型。
                    .body(body) // 设置请求体。
                    .timeout(REQUEST_TIMEOUT) // 设置请求超时。
                    .send()
                    .await
                    .map_err(|_| WorkloadIdentityError::ExchangeUnavailable)?; // 发送失败返回不可用错误。
                if !response.status().is_success() { // 如果响应状态非成功。
                    return Err(WorkloadIdentityError::ExchangeRejected(
                        response.status().as_u16(), // 返回被拒绝的 HTTP 状态码。
                    ));
                }
                if response
                    .content_length()
                    .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64) // 如果声明的内容长度超限。
                {
                    return Err(WorkloadIdentityError::InvalidExchangeResponse); // 返回无效响应错误。
                }

                let mut response = response; // 取得可变的响应。
                let mut bytes = Vec::new(); // 创建响应字节缓冲区。
                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|_| WorkloadIdentityError::ExchangeUnavailable)? // 读取分块失败返回不可用错误。
                {
                    if chunk.len() > MAX_RESPONSE_BYTES.saturating_sub(bytes.len()) { // 如果累计超过最大字节数。
                        return Err(WorkloadIdentityError::InvalidExchangeResponse); // 返回无效响应错误。
                    }
                    bytes.extend_from_slice(&chunk); // 追加分块数据。
                }
                serde_json::from_slice::<TokenExchangeResponse>(&bytes) // 解析响应 JSON。
                    .map_err(|_| WorkloadIdentityError::InvalidExchangeResponse)? // 解析失败返回无效响应错误。
                    .into_token() // 转换为令牌。
            })
            .await? // 等待执行结果。
    }
}

fn validate_token_url(url: &Url) -> Result<bool, WorkloadIdentityError> { // 定义校验令牌 URL 的函数。
    if !url.username().is_empty() // 如果 URL 含用户名。
        || url.password().is_some() // 或含密码。
        || url.query().is_some() // 或含查询参数。
        || url.fragment().is_some() // 或含片段。
    {
        return Err(WorkloadIdentityError::InvalidTokenUrl); // 返回无效令牌 URL 错误。
    }
    let is_loopback = match url.host().ok_or(WorkloadIdentityError::InvalidTokenUrl)? { // 判断主机是否为回环地址。
        Host::Domain(domain) => domain.eq_ignore_ascii_case("localhost"), // 域名为 localhost。
        Host::Ipv4(address) => address.is_loopback(), // IPv4 回环地址。
        Host::Ipv6(address) => address.is_loopback(), // IPv6 回环地址。
    };
    if url.scheme() != "https" && !(url.scheme() == "http" && is_loopback) { // 如果不是 HTTPS 且不是回环 HTTP。
        return Err(WorkloadIdentityError::InvalidTokenUrl); // 返回无效令牌 URL 错误。
    }
    Ok(is_loopback) // 返回是否为回环地址。
}

#[derive(Default)] // 派生默认值实现。
struct CacheState { // 定义缓存状态结构体。
    cached: Option<CachedToken>, // 缓存令牌。
    last_attempt_error: Option<WorkloadIdentityError>, // 最近一次尝试的错误。
    token_generation: u64, // 令牌代数。
}

impl CacheState { // 为缓存状态实现方法。
    fn store( // 定义存储令牌的函数。
        &mut self, // 缓存状态可变引用。
        mut token: WorkloadIdentityToken, // 待存储的令牌。
        valid_from: Instant, // 令牌有效起始时间。
        now: Instant, // 当前时间。
    ) -> Result<WorkloadIdentityToken, WorkloadIdentityError> { // 返回存储结果。
        let token_generation = self.token_generation.saturating_add(1); // 递增令牌代数。
        token.version = token_generation; // 设置令牌版本。
        let cached = CachedToken::new(token, valid_from); // 创建缓存令牌。
        let token = cached
            .token_at(now) // 获取当前有效令牌。
            .ok_or(WorkloadIdentityError::InvalidExchangeResponse)?; // 令牌无效则返回错误。
        self.cached = Some(cached); // 存储缓存令牌。
        self.token_generation = token_generation; // 更新令牌代数。
        Ok(token) // 返回令牌。
    }
}

struct CachedToken { // 定义缓存令牌结构体。
    expires_at: Instant, // 过期时间。
    refresh_at: Instant, // 下次刷新时间。
    token: WorkloadIdentityToken, // 令牌。
}

impl CachedToken { // 为缓存令牌实现方法。
    fn new(token: WorkloadIdentityToken, valid_from: Instant) -> Self { // 定义创建缓存令牌的函数。
        let lifetime = Duration::from_secs(token.expires_in); // 计算令牌生命周期。
        let refresh_margin = std::cmp::min(Duration::from_secs(120), lifetime / 2); // 计算刷新提前量。
        Self {
            expires_at: valid_from + lifetime, // 设置过期时间。
            refresh_at: valid_from + lifetime.saturating_sub(refresh_margin), // 设置下次刷新时间。
            token, // 存储令牌。
        }
    }

    fn token_at(&self, now: Instant) -> Option<WorkloadIdentityToken> { // 定义获取指定时刻有效令牌的函数。
        let remaining = self.expires_at.checked_duration_since(now)?; // 计算剩余有效期。
        if remaining.is_zero() { // 如果已过期。
            return None; // 返回 None。
        }
        let mut token = self.token.clone(); // 克隆令牌。
        token.expires_in = remaining
            .as_secs()
            .saturating_add(u64::from(remaining.subsec_nanos() != 0)); // 更新为剩余秒数（向上取整）。
        Some(token) // 返回令牌。
    }
}

#[derive(Clone, PartialEq, Eq)] // 派生克隆和相等比较能力。
pub struct WorkloadIdentityToken { // 定义工作负载身份令牌结构体。
    pub access_token: String, // 访问令牌。
    pub expires_in: u64, // 有效秒数。
    pub metadata: WorkloadIdentityMetadata, // 令牌元数据。
    version: u64, // 令牌版本。
}

/// Product and identity resolved by the federation rule's token exchange.
/// 由联邦规则令牌交换解析出的产品和身份。
#[derive(Clone, PartialEq, Eq)] // 派生克隆和相等比较能力。
pub enum WorkloadIdentityMetadata { // 定义工作负载身份元数据枚举。
    Chatgpt(ChatgptTokenMetadata), // ChatGPT 元数据。
    Api(ApiTokenMetadata), // API 元数据。
}

#[derive(Clone, Deserialize, PartialEq, Eq)] // 派生克隆、反序列化和相等比较能力。
pub struct ApiTokenMetadata { // 定义 API 令牌元数据结构体。
    pub api_organization_id: String, // API 组织 ID。
    pub api_project_id: String, // API 项目 ID。
    pub user_id: String, // 用户 ID。
}

#[derive(Clone, Deserialize, PartialEq, Eq)] // 派生克隆、反序列化和相等比较能力。
pub struct ChatgptTokenMetadata { // 定义 ChatGPT 令牌元数据结构体。
    pub chatgpt_account_id: String, // 工作区账户 ID。
    pub chatgpt_account_user_id: String, // 工作区成员 ID。
    pub chatgpt_plan_type: Option<String>, // 可选套餐类型。
    pub scope: String, // 授权范围。
    pub user_id: String, // 用户 ID。
}

impl WorkloadIdentityToken { // 为工作负载身份令牌实现方法。
    pub fn version(&self) -> u64 { // 定义获取令牌版本的函数。
        self.version // 返回版本号。
    }
}

impl fmt::Debug for WorkloadIdentityToken { // 为工作负载身份令牌实现调试格式化。
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result { // 定义格式化函数。
        formatter
            .debug_struct("WorkloadIdentityToken") // 构造调试结构体。
            .field("access_token", &"[redacted]") // 访问令牌脱敏显示。
            .field("expires_in", &self.expires_in) // 显示有效秒数。
            .field("version", &self.version) // 显示版本。
            .finish_non_exhaustive() // 以非穷尽方式结束。
    }
}

#[derive(Default, Deserialize)] // 派生默认值和反序列化能力。
#[serde(rename_all = "snake_case")] // 反序列化时使用下划线命名。
enum WorkloadIdentityProduct { // 定义工作负载身份产品枚举。
    #[default] // 标记为默认值。
    Chatgpt, // ChatGPT 产品。
    Api, // API 产品。
}

#[derive(Deserialize)] // 派生反序列化能力。
struct TokenExchangeResponse { // 定义令牌交换响应结构体。
    access_token: String, // 访问令牌。
    expires_in: u64, // 有效秒数。
    issued_token_type: String, // 签发的令牌类型。
    token_type: String, // 令牌类型。
    // Older ChatGPT token endpoints omit the product marker.
    // 旧版 ChatGPT 令牌端点会省略产品标记。
    #[serde(default)] // 缺失时使用默认值。
    wif_product: WorkloadIdentityProduct, // 产品类型。
    #[serde(flatten)] // 将剩余字段展平收集。
    metadata: serde_json::Value, // 元数据 JSON 值。
}

impl TokenExchangeResponse { // 为令牌交换响应实现方法。
    fn into_token(self) -> Result<WorkloadIdentityToken, WorkloadIdentityError> { // 定义转换为令牌的函数。
        let lifetime = Duration::from_secs(self.expires_in); // 计算令牌生命周期。
        if self.access_token.trim().is_empty() // 如果访问令牌为空。
            || self.issued_token_type != ACCESS_TOKEN_TYPE // 或签发类型不符。
            || !self.token_type.eq_ignore_ascii_case("bearer") // 或令牌类型不是 Bearer。
            || lifetime.is_zero() // 或生命周期为零。
            || lifetime > MAX_ACCESS_TOKEN_LIFETIME // 或生命周期超过上限。
        {
            return Err(WorkloadIdentityError::InvalidExchangeResponse); // 返回无效响应错误。
        }
        let metadata = match self.wif_product { // 按产品类型解析元数据。
            WorkloadIdentityProduct::Chatgpt => { // 如果是 ChatGPT 产品。
                let metadata: ChatgptTokenMetadata = serde_json::from_value(self.metadata) // 解析 ChatGPT 元数据。
                    .map_err(|_| WorkloadIdentityError::InvalidExchangeResponse)?; // 解析失败返回无效响应错误。
                if metadata.scope.trim().is_empty() // 如果授权范围为空。
                    || metadata.chatgpt_account_id.trim().is_empty() // 或工作区账户 ID 为空。
                    || metadata.chatgpt_account_user_id.trim().is_empty() // 或工作区成员 ID 为空。
                    || metadata.user_id.trim().is_empty() // 或用户 ID 为空。
                    || metadata
                        .chatgpt_plan_type
                        .as_deref()
                        .is_some_and(|plan_type| plan_type.trim().is_empty()) // 或套餐类型为空白。
                {
                    return Err(WorkloadIdentityError::InvalidExchangeResponse); // 返回无效响应错误。
                }
                WorkloadIdentityMetadata::Chatgpt(metadata) // 返回 ChatGPT 元数据。
            }
            WorkloadIdentityProduct::Api => { // 如果是 API 产品。
                let metadata: ApiTokenMetadata = serde_json::from_value(self.metadata) // 解析 API 元数据。
                    .map_err(|_| WorkloadIdentityError::InvalidExchangeResponse)?; // 解析失败返回无效响应错误。
                if metadata.api_organization_id.trim().is_empty() // 如果 API 组织 ID 为空。
                    || metadata.api_project_id.trim().is_empty() // 或 API 项目 ID 为空。
                    || metadata.user_id.trim().is_empty() // 或用户 ID 为空。
                {
                    return Err(WorkloadIdentityError::InvalidExchangeResponse); // 返回无效响应错误。
                }
                WorkloadIdentityMetadata::Api(metadata) // 返回 API 元数据。
            }
        };
        Ok(WorkloadIdentityToken { // 返回构造的令牌。
            access_token: self.access_token, // 访问令牌。
            expires_in: self.expires_in, // 有效秒数。
            metadata, // 元数据。
            version: 0, // 初始版本。
        })
    }
}

#[cfg(test)] // 仅在测试时编译。
#[path = "workload_identity_tests.rs"] // 指定测试模块文件路径。
mod tests; // 声明测试模块。