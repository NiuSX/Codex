//! Shared authentication for incoming app-server and exec-server WebSocket upgrades.
//! Policies retain token digests or JWT verification secrets; callers choose when auth is required.
//! 用于 app-server 与 exec-server 入站 WebSocket 升级的共享认证。
//! 策略保存令牌摘要或 JWT 校验密钥；由调用方决定何时需要认证。

use anyhow::Context;                        // 为 Option/Result 提供上下文错误信息
use clap::Args;                             // 命令行参数派生宏
use clap::ValueEnum;                        // 枚举可作为命令行取值
use codex_utils_absolute_path::AbsolutePathBuf; // 绝对路径缓冲区
use constant_time_eq::constant_time_eq_32;  // 常量时间比较（防止时序攻击）
use http::HeaderMap;                        // HTTP 头集合
use http::StatusCode;                       // HTTP 状态码
use http::header::AUTHORIZATION;            // Authorization 头
use jsonwebtoken::Algorithm;                // JWT 算法
use jsonwebtoken::DecodingKey;              // JWT 解码密钥
use jsonwebtoken::Validation;               // JWT 校验规则
use jsonwebtoken::decode;                   // JWT 解码函数
use serde::Deserialize;                     // 反序列化派生宏
use sha2::Digest;                           // 摘要算法 trait
use sha2::Sha256;                           // SHA-256 算法
use std::io;                                // IO 类型
use std::io::ErrorKind;                     // IO 错误种类
use std::net::SocketAddr;                   // 套接字地址
use std::path::Path;                        // 路径类型
use std::path::PathBuf;                     // 拥有所有权的路径
use time::OffsetDateTime;                   // 带时区偏移的时间

// 默认允许的最大时钟偏移（秒）
const DEFAULT_MAX_CLOCK_SKEW_SECONDS: u64 = 30;
// 签名 bearer 密钥的最小字节数
const MIN_SIGNED_BEARER_SECRET_BYTES: usize = 32;
// 无效 Authorization 头的统一错误消息
const INVALID_AUTHORIZATION_HEADER_MESSAGE: &str = "invalid authorization header";

/// WebSocket 认证相关的命令行参数。
#[derive(Debug, Clone, Default, PartialEq, Eq, Args)]
pub struct WebsocketAuthArgs {
    /// Authentication mode for incoming WebSocket connections.
    /// 入站 WebSocket 连接的认证模式。
    #[arg(long = "ws-auth", value_name = "MODE", value_enum)]
    pub ws_auth: Option<WebsocketAuthCliMode>,

    /// Absolute path to the capability-token file.
    /// 能力令牌文件的绝对路径。
    #[arg(long = "ws-token-file", value_name = "PATH")]
    pub ws_token_file: Option<PathBuf>,

    /// Hex-encoded SHA-256 digest of the capability token.
    /// 能力令牌的十六进制 SHA-256 摘要。
    #[arg(long = "ws-token-sha256", value_name = "HEX")]
    pub ws_token_sha256: Option<String>,

    /// Absolute path to the shared secret file for signed JWT bearer tokens.
    /// 用于签名 JWT bearer 令牌的共享密钥文件绝对路径。
    #[arg(long = "ws-shared-secret-file", value_name = "PATH")]
    pub ws_shared_secret_file: Option<PathBuf>,

    /// Expected issuer for signed JWT bearer tokens.
    /// 签名 JWT bearer 令牌的期望签发者。
    #[arg(long = "ws-issuer", value_name = "ISSUER")]
    pub ws_issuer: Option<String>,

    /// Expected audience for signed JWT bearer tokens.
    /// 签名 JWT bearer 令牌的期望受众。
    #[arg(long = "ws-audience", value_name = "AUDIENCE")]
    pub ws_audience: Option<String>,

    /// Maximum clock skew when validating signed JWT bearer tokens.
    /// 校验签名 JWT bearer 令牌时允许的最大时钟偏移。
    #[arg(long = "ws-max-clock-skew-seconds", value_name = "SECONDS")]
    pub ws_max_clock_skew_seconds: Option<u64>,
}

/// 认证模式：能力令牌或签名 bearer。
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum WebsocketAuthCliMode {
    CapabilityToken,
    SignedBearerToken,
}

/// WebSocket 认证设置。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebsocketAuthSettings {
    pub config: Option<WebsocketAuthConfig>,
}

/// WebSocket 认证配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebsocketAuthConfig {
    CapabilityToken {
        source: WebsocketCapabilityTokenSource,
    },
    SignedBearerToken {
        shared_secret_file: AbsolutePathBuf,
        issuer: Option<String>,
        audience: Option<String>,
        max_clock_skew_seconds: u64,
    },
}

/// 能力令牌的来源：文件或哈希。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebsocketCapabilityTokenSource {
    TokenFile { token_file: AbsolutePathBuf },
    TokenSha256 { token_sha256: [u8; 32] },
}

/// Loaded upgrade policy. The default permits unauthenticated connections; each
/// listener decides whether that policy is allowed for its bind address.
/// 已加载的升级策略。默认允许未认证连接；每个监听器自行决定该策略是否适用于其绑定地址。
#[derive(Clone, Debug, Default)]
pub struct WebsocketAuthPolicy {
    mode: Option<WebsocketAuthMode>,
}

#[derive(Clone)]
enum WebsocketAuthMode {
    CapabilityToken {
        token_sha256: [u8; 32],
    },
    SignedBearerToken {
        shared_secret: Vec<u8>,
        issuer: Option<String>,
        audience: Option<String>,
        max_clock_skew_seconds: i64,
    },
}

impl std::fmt::Debug for WebsocketAuthMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 手写 Debug 实现，避免把密钥等敏感信息打印出来
        match self {
            Self::CapabilityToken { .. } => {
                f.debug_struct("CapabilityToken").finish_non_exhaustive()
            }
            Self::SignedBearerToken { .. } => {
                f.debug_struct("SignedBearerToken").finish_non_exhaustive()
            }
        }
    }
}

/// 带状态码的认证错误。
#[derive(Debug)]
pub struct WebsocketAuthError {
    status_code: StatusCode,
    message: &'static str,
}

// JWT 声明
#[derive(Deserialize)]
struct JwtClaims {
    exp: i64,
    nbf: Option<i64>,
    iss: Option<String>,
    aud: Option<JwtAudienceClaim>,
}

// JWT 受众声明：单个字符串或多个字符串
#[derive(Deserialize)]
#[serde(untagged)]
enum JwtAudienceClaim {
    Single(String),
    Multiple(Vec<String>),
}

impl WebsocketAuthError {
    pub fn status_code(&self) -> StatusCode {
        self.status_code
    }

    pub fn message(&self) -> &'static str {
        self.message
    }
}

impl WebsocketAuthArgs {
    /// 将命令行参数转换为认证设置，并进行参数合法性校验。
    pub fn try_into_settings(self) -> anyhow::Result<WebsocketAuthSettings> {
        // 规范化字符串参数：去除空白，空字符串视为 None
        let normalize = |value: Option<String>| {
            value.and_then(|value| {
                let trimmed = value.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_string())
            })
        };

        let config = match self.ws_auth {
            Some(WebsocketAuthCliMode::CapabilityToken) => {
                // 能力令牌模式下，不允许出现签名 bearer 相关的参数
                if self.ws_shared_secret_file.is_some()
                    || self.ws_issuer.is_some()
                    || self.ws_audience.is_some()
                    || self.ws_max_clock_skew_seconds.is_some()
                {
                    anyhow::bail!(
                        "`--ws-shared-secret-file`, `--ws-issuer`, `--ws-audience`, and `--ws-max-clock-skew-seconds` require `--ws-auth signed-bearer-token`"
                    );
                }
                // 令牌来源：文件或摘要，二者互斥
                let source = match (self.ws_token_file, self.ws_token_sha256) {
                    (Some(_), Some(_)) => {
                        anyhow::bail!(
                            "`--ws-token-file` and `--ws-token-sha256` are mutually exclusive"
                        );
                    }
                    (Some(token_file), None) => WebsocketCapabilityTokenSource::TokenFile {
                        token_file: absolute_path_arg("--ws-token-file", token_file)?,
                    },
                    (None, Some(token_sha256)) => WebsocketCapabilityTokenSource::TokenSha256 {
                        token_sha256: sha256_digest_arg("--ws-token-sha256", &token_sha256)?,
                    },
                    (None, None) => {
                        anyhow::bail!(
                            "`--ws-token-file` or `--ws-token-sha256` is required when `--ws-auth capability-token` is set"
                        );
                    }
                };
                Some(WebsocketAuthConfig::CapabilityToken { source })
            }
            Some(WebsocketAuthCliMode::SignedBearerToken) => {
                // 签名 bearer 模式下，不允许出现能力令牌相关参数
                if self.ws_token_file.is_some() || self.ws_token_sha256.is_some() {
                    anyhow::bail!(
                        "`--ws-token-file` and `--ws-token-sha256` require `--ws-auth capability-token`, not `signed-bearer-token`"
                    );
                }
                // 共享密钥文件为必需参数
                let shared_secret_file = self.ws_shared_secret_file.context(
                    "`--ws-shared-secret-file` is required when `--ws-auth signed-bearer-token` is set",
                )?;
                Some(WebsocketAuthConfig::SignedBearerToken {
                    shared_secret_file: absolute_path_arg(
                        "--ws-shared-secret-file",
                        shared_secret_file,
                    )?,
                    issuer: normalize(self.ws_issuer),
                    audience: normalize(self.ws_audience),
                    max_clock_skew_seconds: self
                        .ws_max_clock_skew_seconds
                        .unwrap_or(DEFAULT_MAX_CLOCK_SKEW_SECONDS),
                })
            }
            None => {
                // 未指定认证模式时，任何认证相关参数都不允许出现
                if self.ws_token_file.is_some()
                    || self.ws_token_sha256.is_some()
                    || self.ws_shared_secret_file.is_some()
                    || self.ws_issuer.is_some()
                    || self.ws_audience.is_some()
                    || self.ws_max_clock_skew_seconds.is_some()
                {
                    anyhow::bail!(
                        "websocket auth flags require `--ws-auth capability-token` or `--ws-auth signed-bearer-token`"
                    );
                }
                None
            }
        };

        Ok(WebsocketAuthSettings { config })
    }
}

/// Loads credentials once; changes to secret files do not update an existing policy.
/// 一次性加载凭据；密钥文件的后续变化不会更新已存在的策略。
pub fn policy_from_settings(settings: &WebsocketAuthSettings) -> io::Result<WebsocketAuthPolicy> {
    let mode = match settings.config.as_ref() {
        Some(WebsocketAuthConfig::CapabilityToken { source }) => match source {
            // 从文件读取令牌并计算摘要
            WebsocketCapabilityTokenSource::TokenFile { token_file } => {
                let token = read_trimmed_secret(token_file.as_ref())?;
                Some(WebsocketAuthMode::CapabilityToken {
                    token_sha256: sha256_digest(token.as_bytes()),
                })
            }
            // 直接使用提供的摘要
            WebsocketCapabilityTokenSource::TokenSha256 { token_sha256 } => {
                Some(WebsocketAuthMode::CapabilityToken {
                    token_sha256: *token_sha256,
                })
            }
        },
        Some(WebsocketAuthConfig::SignedBearerToken {
            shared_secret_file,
            issuer,
            audience,
            max_clock_skew_seconds,
        }) => {
            // 读取共享密钥并校验长度
            let shared_secret = read_trimmed_secret(shared_secret_file.as_ref())?.into_bytes();
            validate_signed_bearer_secret(shared_secret_file.as_ref(), &shared_secret)?;
            // 时钟偏移必须能放入 i64
            let max_clock_skew_seconds = i64::try_from(*max_clock_skew_seconds).map_err(|_| {
                io::Error::new(
                    ErrorKind::InvalidInput,
                    "websocket auth clock skew must fit in a signed 64-bit integer",
                )
            })?;
            Some(WebsocketAuthMode::SignedBearerToken {
                shared_secret,
                issuer: issuer.clone(),
                audience: audience.clone(),
                max_clock_skew_seconds,
            })
        }
        None => None,
    };

    Ok(WebsocketAuthPolicy { mode })
}

/// 判断未认证监听是否暴露在非环回地址上。
pub fn is_unauthenticated_non_loopback_listener(
    bind_address: SocketAddr,
    policy: &WebsocketAuthPolicy,
) -> bool {
    !bind_address.ip().is_loopback() && policy.mode.is_none()
}

/// Checks the bearer credential before upgrading. This does not enforce expiry
/// or revocation after a WebSocket has been established.
/// 在升级之前校验 bearer 凭据。WebSocket 建立之后不再强制检查过期或撤销。
pub fn authorize_upgrade(
    headers: &HeaderMap,
    policy: &WebsocketAuthPolicy,
) -> Result<(), WebsocketAuthError> {
    // 没有配置认证模式时直接放行
    let Some(mode) = policy.mode.as_ref() else {
        return Ok(());
    };

    // 从请求头中提取 bearer 令牌
    let token = bearer_token_from_headers(headers)?;
    match mode {
        WebsocketAuthMode::CapabilityToken { token_sha256 } => {
            // 计算实际令牌摘要，并进行常量时间比较
            let actual_sha256 = sha256_digest(token.as_bytes());
            if constant_time_eq_32(token_sha256, &actual_sha256) {
                Ok(())
            } else {
                Err(unauthorized("invalid websocket bearer token"))
            }
        }
        WebsocketAuthMode::SignedBearerToken {
            shared_secret,
            issuer,
            audience,
            max_clock_skew_seconds,
        } => verify_signed_bearer_token(
            token,
            shared_secret,
            issuer.as_deref(),
            audience.as_deref(),
            *max_clock_skew_seconds,
        ),
    }
}

// 校验签名 JWT bearer 令牌
fn verify_signed_bearer_token(
    token: &str,
    shared_secret: &[u8],
    issuer: Option<&str>,
    audience: Option<&str>,
    max_clock_skew_seconds: i64,
) -> Result<(), WebsocketAuthError> {
    let claims = decode_jwt_claims(token, shared_secret)?;
    validate_jwt_claims(&claims, issuer, audience, max_clock_skew_seconds)
}

// 解码 JWT 并返回声明（此处不自动校验 exp/nbf/aud，交给后续手动校验）
fn decode_jwt_claims(token: &str, shared_secret: &[u8]) -> Result<JwtClaims, WebsocketAuthError> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.required_spec_claims.clear();
    validation.validate_exp = false;
    validation.validate_nbf = false;
    validation.validate_aud = false;

    decode::<JwtClaims>(token, &DecodingKey::from_secret(shared_secret), &validation)
        .map(|token_data| token_data.claims)
        .map_err(|_| unauthorized("invalid websocket jwt"))
}

// 手动校验 JWT 声明的过期、生效时间、签发者与受众
fn validate_jwt_claims(
    claims: &JwtClaims,
    issuer: Option<&str>,
    audience: Option<&str>,
    max_clock_skew_seconds: i64,
) -> Result<(), WebsocketAuthError> {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    // 过期检查（允许时钟偏移）
    if now > claims.exp.saturating_add(max_clock_skew_seconds) {
        return Err(unauthorized("expired websocket jwt"));
    }
    // 生效时间检查（允许时钟偏移）
    if let Some(nbf) = claims.nbf
        && now < nbf.saturating_sub(max_clock_skew_seconds)
    {
        return Err(unauthorized("websocket jwt is not valid yet"));
    }
    // 签发者检查
    if let Some(expected_issuer) = issuer
        && claims.iss.as_deref() != Some(expected_issuer)
    {
        return Err(unauthorized("websocket jwt issuer mismatch"));
    }
    // 受众检查
    if let Some(expected_audience) = audience
        && !audience_matches(claims.aud.as_ref(), expected_audience)
    {
        return Err(unauthorized("websocket jwt audience mismatch"));
    }

    Ok(())
}

// 判断受众声明是否匹配期望受众
fn audience_matches(audience: Option<&JwtAudienceClaim>, expected_audience: &str) -> bool {
    match audience {
        Some(JwtAudienceClaim::Single(actual)) => actual == expected_audience,
        Some(JwtAudienceClaim::Multiple(actual)) => {
            actual.iter().any(|audience| audience == expected_audience)
        }
        None => false,
    }
}

// 从 Authorization 头中解析 bearer 令牌
fn bearer_token_from_headers(headers: &HeaderMap) -> Result<&str, WebsocketAuthError> {
    let raw_header = headers
        .get(AUTHORIZATION)
        .ok_or_else(|| unauthorized("missing websocket bearer token"))?;
    let header = raw_header
        .to_str()
        .map_err(|_| unauthorized(INVALID_AUTHORIZATION_HEADER_MESSAGE))?;
    // 格式应为 "Bearer <token>"
    let Some((scheme, token)) = header.split_once(' ') else {
        return Err(unauthorized(INVALID_AUTHORIZATION_HEADER_MESSAGE));
    };
    if !scheme.eq_ignore_ascii_case("Bearer") {
        return Err(unauthorized(INVALID_AUTHORIZATION_HEADER_MESSAGE));
    }
    let token = token.trim();
    if token.is_empty() {
        return Err(unauthorized(INVALID_AUTHORIZATION_HEADER_MESSAGE));
    }
    Ok(token)
}

// 校验签名 bearer 的共享密钥长度
fn validate_signed_bearer_secret(path: &Path, shared_secret: &[u8]) -> io::Result<()> {
    if shared_secret.len() < MIN_SIGNED_BEARER_SECRET_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            format!(
                "signed websocket bearer secret {} must be at least {MIN_SIGNED_BEARER_SECRET_BYTES} bytes",
                path.display()
            ),
        ));
    }
    Ok(())
}

// 读取密钥文件并去除首尾空白；空内容视为错误
fn read_trimmed_secret(path: &std::path::Path) -> io::Result<String> {
    let raw = std::fs::read_to_string(path).map_err(|err| {
        io::Error::new(
            err.kind(),
            format!(
                "failed to read websocket auth secret {}: {err}",
                path.display()
            ),
        )
    })?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            format!("websocket auth secret {} must not be empty", path.display()),
        ));
    }
    Ok(trimmed.to_string())
}

// 将参数路径转为绝对路径
fn absolute_path_arg(flag_name: &str, path: PathBuf) -> anyhow::Result<AbsolutePathBuf> {
    AbsolutePathBuf::try_from(path).with_context(|| format!("{flag_name} must be an absolute path"))
}

// 解析十六进制 SHA-256 摘要参数
fn sha256_digest_arg(flag_name: &str, value: &str) -> anyhow::Result<[u8; 32]> {
    let trimmed = value.trim();
    if trimmed.len() != 64 {
        anyhow::bail!("{flag_name} must be a 64-character hex SHA-256 digest");
    }

    let mut digest = [0u8; 32];
    const HEX_DIGITS_PER_BYTE: usize = 2;
    let (pairs, _) = trimmed.as_bytes().as_chunks::<HEX_DIGITS_PER_BYTE>();
    for (index, pair) in pairs.iter().enumerate() {
        let high = hex_nibble(flag_name, pair[0])?;
        let low = hex_nibble(flag_name, pair[1])?;
        digest[index] = (high << 4) | low;
    }
    Ok(digest)
}

// 将单个十六进制字符转换为对应数值
fn hex_nibble(flag_name: &str, byte: u8) -> anyhow::Result<u8> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => anyhow::bail!("{flag_name} must be a 64-character hex SHA-256 digest"),
    }
}

// 计算输入字节的 SHA-256 摘要
fn sha256_digest(input: &[u8]) -> [u8; 32] {
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&Sha256::digest(input));
    digest
}

// 构造一个 401 Unauthorized 错误
fn unauthorized(message: &'static str) -> WebsocketAuthError {
    WebsocketAuthError {
        status_code: StatusCode::UNAUTHORIZED,
        message,
    }
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;