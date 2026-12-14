mod assertion; // 声明 assertion 子模块。
mod exchange; // 声明 exchange 子模块。
mod spiffe; // 声明 spiffe 子模块。

use std::path::PathBuf; // 引入拥有所有权的路径类型。
use std::sync::Arc; // 引入原子引用计数指针类型。

pub use exchange::ApiTokenMetadata; // 公开导出 API 令牌元数据。
pub use exchange::ChatgptTokenMetadata; // 公开导出 ChatGPT 令牌元数据。
pub use exchange::WorkloadIdentityExchange; // 公开导出工作负载身份交换类型。
pub use exchange::WorkloadIdentityMetadata; // 公开导出工作负载身份元数据枚举。
pub use exchange::WorkloadIdentityToken; // 公开导出工作负载身份令牌类型。
pub use spiffe::SpiffeWorkloadApi; // 公开导出 SPIFFE 工作负载 API 类型。
use thiserror::Error; // 引入错误派生宏。

/// The configured source of the assertion exchanged for workload identity auth.
/// 用于交换工作负载身份认证的、已配置的断言来源。
#[derive(Clone, Debug, PartialEq, Eq)] // 派生克隆、调试和相等比较能力。
pub enum AssertionSource { // 定义断言来源枚举。
    File(PathBuf), // 来自文件路径。
    Spiffe(SpiffeWorkloadApi), // 来自 SPIFFE 工作负载 API。
}

impl From<PathBuf> for AssertionSource { // 为断言来源实现从路径转换。
    fn from(path: PathBuf) -> Self { // 定义转换函数。
        Self::File(path) // 返回文件来源。
    }
}

/// The inputs needed to exchange an assertion for workload identity auth.
/// 交换断言以获取工作负载身份认证所需的输入。
#[derive(Clone)] // 派生克隆能力。
pub struct WorkloadIdentityConfig { // 定义工作负载身份配置结构体。
    pub(crate) assertion_source: AssertionSource, // 断言来源。
    pub(crate) federation_rule_id: String, // 联邦规则 ID。
    pub(crate) workload_identity_context: Option<String>, // 可选工作负载身份上下文。
}

impl WorkloadIdentityConfig { // 为工作负载身份配置实现方法。
    pub fn new( // 定义构造配置的函数。
        federation_rule_id: String, // 联邦规则 ID。
        assertion_source: impl Into<AssertionSource>, // 断言来源。
        workload_identity_context: Option<String>, // 可选工作负载身份上下文。
    ) -> Result<Self, WorkloadIdentityError> { // 返回配置结果。
        let federation_rule_id = federation_rule_id.trim(); // 去除规则 ID 首尾空白。
        if federation_rule_id.is_empty() { // 如果规则 ID 为空。
            return Err(WorkloadIdentityError::InvalidFederationRuleId); // 返回无效规则 ID 错误。
        }
        let assertion_source = assertion_source.into(); // 转换断言来源类型。
        if let AssertionSource::File(path) = &assertion_source // 如果来源是文件。
            && !path.is_absolute() // 且路径不是绝对路径。
        {
            return Err(WorkloadIdentityError::AssertionFileMustBeAbsolute); // 返回路径必须为绝对路径错误。
        }
        Ok(Self { // 返回构造结果。
            assertion_source, // 存储断言来源。
            federation_rule_id: federation_rule_id.to_string(), // 存储规则 ID。
            workload_identity_context, // 存储工作负载身份上下文。
        })
    }
}

/// 工作负载身份错误。
/// 工作负载身份错误。
#[derive(Clone, Debug, Error)] // 派生克隆、调试和错误能力。
pub enum WorkloadIdentityError { // 定义工作负载身份错误枚举。
    #[error(transparent)] // 错误信息透传底层错误。
    Policy(#[from] codex_http_client::NetworkPolicyDenied), // 网络策略拒绝。
    #[error("the workload identity federation rule ID must not be empty")] // 错误信息。
    InvalidFederationRuleId, // 无效的联邦规则 ID。
    #[error("the workload identity assertion file path must be absolute")] // 错误信息。
    AssertionFileMustBeAbsolute, // 断言文件路径必须为绝对路径。
    #[error("the workload identity assertion is invalid")] // 错误信息。
    InvalidAssertion, // 无效断言。
    #[error("the workload identity assertion exceeds 16 KiB")] // 错误信息。
    AssertionTooLarge, // 断言超过 16 KiB。
    #[error("the SPIFFE Workload API endpoint must be an absolute unix: socket URI")] // 错误信息。
    InvalidSpiffeEndpoint, // 无效的 SPIFFE 端点。
    #[error("the SPIFFE JWT-SVID audience must not be empty or contain NUL")] // 错误信息。
    InvalidSpiffeAudience, // 无效的 SPIFFE 受众。
    #[error("the requested SPIFFE ID is invalid")] // 错误信息。
    InvalidSpiffeId, // 无效的 SPIFFE ID。
    #[error("SPIFFE Workload API authentication requires a Unix platform")] // 错误信息。
    UnsupportedSpiffePlatform, // 不支持的平台。
    #[error("the SPIFFE Workload API is unavailable or timed out")] // 错误信息。
    SpiffeUnavailable, // SPIFFE 工作负载 API 不可用或超时。
    #[error("the SPIFFE Workload API rejected the request with gRPC status {0}")] // 错误信息。
    SpiffeRejected(tonic::Code), // SPIFFE 工作负载 API 以 gRPC 状态拒绝。
    #[error("the SPIFFE Workload API returned multiple JWT-SVIDs; configure an explicit SPIFFE ID")] // 错误信息。
    AmbiguousSpiffeIdentity, // 返回多个 JWT-SVID 导致身份歧义。
    #[error("could not read workload identity assertion file {path}")] // 错误信息。
    AssertionFile { // 读取断言文件失败。
        path: PathBuf, // 文件路径。
        #[source] // 标记为错误来源。
        source: Arc<std::io::Error>, // 底层 I/O 错误。
    },
    #[error("could not configure the workload identity HTTP client")] // 错误信息。
    HttpClientConfiguration, // HTTP 客户端配置失败。
    #[error("the workload identity token URL must use HTTPS or loopback HTTP")] // 错误信息。
    InvalidTokenUrl, // 无效的令牌 URL。
    #[error("the workload identity token exchange is unavailable")] // 错误信息。
    ExchangeUnavailable, // 令牌交换不可用。
    #[error("the workload identity token exchange was rejected with HTTP {0}")] // 错误信息。
    ExchangeRejected(u16), // 令牌交换被 HTTP 状态码拒绝。
    #[error("the workload identity token exchange returned an invalid response")] // 错误信息。
    InvalidExchangeResponse, // 令牌交换返回无效响应。
}

impl WorkloadIdentityError { // 为工作负载身份错误实现方法。
    /// Whether retrying the operation may succeed without changing configuration.
    /// 判断在不变更配置的情况下重试是否可能成功。
    pub fn is_transient(&self) -> bool { // 定义判断错误是否可重试的函数。
        match self { // 按错误类型分支。
            Self::AssertionFile { source, .. } => matches!( // 文件读取错误按底层 I/O 类型判断。
                source.kind(),
                std::io::ErrorKind::Interrupted // 被中断。
                    | std::io::ErrorKind::NotFound // 文件不存在。
                    | std::io::ErrorKind::TimedOut // 超时。
                    | std::io::ErrorKind::WouldBlock // 资源暂时不可用。
            ),
            Self::ExchangeUnavailable // 交换不可用。
            | Self::SpiffeUnavailable // SPIFFE 不可用。
            | Self::ExchangeRejected(408 | 429 | 500..=599) => true, // 特定 HTTP 状态码可重试。
            Self::SpiffeRejected(code) => matches!( // SPIFFE 拒绝错误按 gRPC 状态码判断。
                code,
                tonic::Code::Unavailable // 服务不可用。
                    | tonic::Code::DeadlineExceeded // 超过截止时间。
                    | tonic::Code::ResourceExhausted // 资源耗尽。
                    | tonic::Code::Aborted // 被中止。
                    | tonic::Code::Cancelled // 被取消。
                    | tonic::Code::Internal // 内部错误。
            ),
            Self::Policy(_) // 网络策略拒绝。
            | Self::InvalidFederationRuleId // 无效规则 ID。
            | Self::AssertionFileMustBeAbsolute // 路径必须为绝对路径。
            | Self::InvalidAssertion // 无效断言。
            | Self::AssertionTooLarge // 断言过大。
            | Self::InvalidSpiffeEndpoint // 无效 SPIFFE 端点。
            | Self::InvalidSpiffeAudience // 无效 SPIFFE 受众。
            | Self::InvalidSpiffeId // 无效 SPIFFE ID。
            | Self::UnsupportedSpiffePlatform // 不支持的平台。
            | Self::AmbiguousSpiffeIdentity // 身份歧义。
            | Self::HttpClientConfiguration // HTTP 客户端配置失败。
            | Self::InvalidTokenUrl // 无效令牌 URL。
            | Self::ExchangeRejected(_) // 其余 HTTP 拒绝。
            | Self::InvalidExchangeResponse => false, // 以上均不可重试。
        }
    }
}