// 引入父模块（super）的所有内容，即 auth.rs 中被测试的公开 API
use super::*;
// base64 编码器与 URL_SAFE_NO_PAD 编码方案（用于构造 JWT）
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
// HMAC 与 Mac trait（用于生成 HS256 签名）
use hmac::Hmac;
use hmac::Mac;
// HTTP 头值类型
use http::HeaderValue;
// 友好断言
use pretty_assertions::assert_eq;
// 用于构造 JSON 声明的宏
use serde_json::json;

// 类型别名：基于 SHA-256 的 HMAC
type HmacSha256 = Hmac<Sha256>;

// 辅助函数：根据共享密钥与声明构造一个 HS256 签名的 JWT 字符串
fn signed_token(shared_secret: &[u8], claims: serde_json::Value) -> String {
    // JWT 头：算法 HS256，类型 JWT
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    // JWT 载荷：序列化后的声明 JSON
    let claims_segment = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap());
    // 待签名的内容：header.payload
    let payload = format!("{header}.{claims_segment}");
    // 使用共享密钥计算 HMAC-SHA256 签名
    let mut mac = HmacSha256::new_from_slice(shared_secret).unwrap();
    mac.update(payload.as_bytes());
    let signature = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    // 拼接为完整的 JWT：header.payload.signature
    format!("{payload}.{signature}")
}

// 测试：能检测出未认证且监听在非回环地址上的情况
#[test]
fn detects_unauthenticated_non_loopback_listener() {
    let policy = WebsocketAuthPolicy::default();
    // 0.0.0.0 为非回环地址且无认证模式 → 应检测为不安全
    assert!(is_unauthenticated_non_loopback_listener(
        "0.0.0.0:8765".parse().unwrap(),
        &policy,
    ));
    // 127.0.0.1 为回环地址 → 不算不安全
    assert!(!is_unauthenticated_non_loopback_listener(
        "127.0.0.1:8765".parse().unwrap(),
        &policy,
    ));
    // 0.0.0.0 但已配置认证模式 → 不算不安全
    assert!(!is_unauthenticated_non_loopback_listener(
        "0.0.0.0:8765".parse().unwrap(),
        &WebsocketAuthPolicy {
            mode: Some(WebsocketAuthMode::CapabilityToken {
                token_sha256: [0u8; 32],
            }),
        },
    ));
}

// 测试：能力令牌模式必须提供令牌文件或哈希
#[test]
fn capability_token_args_require_token_file_or_hash() {
    let err = WebsocketAuthArgs {
        ws_auth: Some(WebsocketAuthCliMode::CapabilityToken),
        ..Default::default()
    }
    .try_into_settings()
    .expect_err("capability-token mode should require a token source");
    // 错误信息应同时提示 --ws-token-file 与 --ws-token-sha256
    assert!(
        err.to_string().contains("--ws-token-file")
            && err.to_string().contains("--ws-token-sha256"),
        "unexpected error: {err}"
    );
}

// 测试：能力令牌模式接受令牌哈希参数
#[test]
fn capability_token_args_accept_token_hash() {
    let settings = WebsocketAuthArgs {
        ws_auth: Some(WebsocketAuthCliMode::CapabilityToken),
        ws_token_sha256: Some("ab".repeat(32)),
        ..Default::default()
    }
    .try_into_settings()
    .expect("capability-token hash args should parse");

    // 解析结果应为 TokenSha256 来源，且每个字节都是 0xab
    assert_eq!(
        settings,
        WebsocketAuthSettings {
            config: Some(WebsocketAuthConfig::CapabilityToken {
                source: WebsocketCapabilityTokenSource::TokenSha256 {
                    token_sha256: [0xab; 32],
                },
            }),
        }
    );
}

// 测试：同时提供令牌文件与哈希时应被拒绝
#[test]
fn capability_token_args_reject_multiple_token_sources() {
    let err = WebsocketAuthArgs {
        ws_auth: Some(WebsocketAuthCliMode::CapabilityToken),
        ws_token_file: Some(PathBuf::from("/tmp/token")),
        ws_token_sha256: Some("ab".repeat(32)),
        ..Default::default()
    }
    .try_into_settings()
    .expect_err("capability-token mode should reject multiple token sources");
    assert!(
        err.to_string().contains("mutually exclusive"),
        "unexpected error: {err}"
    );
}

// 测试：格式错误的令牌哈希应被拒绝
#[test]
fn capability_token_args_reject_malformed_token_hash() {
    let err = WebsocketAuthArgs {
        ws_auth: Some(WebsocketAuthCliMode::CapabilityToken),
        ws_token_sha256: Some("not-a-sha256".to_string()),
        ..Default::default()
    }
    .try_into_settings()
    .expect_err("capability-token mode should reject malformed token hashes");
    assert!(
        err.to_string().contains("64-character hex"),
        "unexpected error: {err}"
    );
}

// 测试：基于哈希的能力令牌策略能授权匹配的 bearer 令牌
#[test]
fn capability_token_hash_policy_authorizes_matching_bearer_token() {
    let settings = WebsocketAuthSettings {
        config: Some(WebsocketAuthConfig::CapabilityToken {
            source: WebsocketCapabilityTokenSource::TokenSha256 {
                token_sha256: sha256_digest(b"super-secret-token"),
            },
        }),
    };
    let policy = policy_from_settings(&settings).expect("hash policy should build");
    let mut headers = HeaderMap::new();
    // 正确的 bearer 令牌应通过授权
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_static("Bearer super-secret-token"),
    );
    authorize_upgrade(&headers, &policy).expect("matching token should authorize");

    // 错误的 bearer 令牌应被拒绝，并返回 401
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_static("Bearer wrong-token"),
    );
    let err = authorize_upgrade(&headers, &policy).expect_err("wrong token should fail");
    assert_eq!(err.status_code(), StatusCode::UNAUTHORIZED);
}

// 测试：设置了模式相关参数但未指定 --ws-auth 时应报错
#[test]
fn signed_bearer_args_require_mode_when_mode_specific_flags_are_set() {
    let err = WebsocketAuthArgs {
        ws_shared_secret_file: Some(PathBuf::from("/tmp/secret")),
        ..Default::default()
    }
    .try_into_settings()
    .expect_err("mode-specific flags should require --ws-auth");
    assert!(
        err.to_string().contains("websocket auth flags require"),
        "unexpected error: {err}"
    );
}

// 测试：签名 bearer 参数使用默认时钟偏移，并对可选声明做去空白处理
#[test]
fn signed_bearer_args_default_clock_skew_and_trim_optional_claims() {
    let settings = WebsocketAuthArgs {
        ws_auth: Some(WebsocketAuthCliMode::SignedBearerToken),
        ws_shared_secret_file: Some(PathBuf::from("/tmp/secret")),
        ws_issuer: Some(" issuer ".to_string()),  // 首尾空白应被去除
        ws_audience: Some("   ".to_string()),     // 全空白应视为 None
        ..Default::default()
    }
    .try_into_settings()
    .expect("signed bearer args should parse");

    assert_eq!(
        settings,
        WebsocketAuthSettings {
            config: Some(WebsocketAuthConfig::SignedBearerToken {
                shared_secret_file: AbsolutePathBuf::from_absolute_path("/tmp/secret")
                    .expect("absolute path"),
                issuer: Some("issuer".to_string()),
                audience: None,
                max_clock_skew_seconds: DEFAULT_MAX_CLOCK_SKEW_SECONDS,
            }),
        }
    );
}

// 测试：签名 bearer 令牌被篡改后应校验失败
#[test]
fn signed_bearer_token_verification_rejects_tampering() {
    let shared_secret = b"0123456789abcdef0123456789abcdef";
    let token = signed_token(
        shared_secret,
        json!({
            "exp": OffsetDateTime::now_utc().unix_timestamp() + 60,
        }),
    );
    // 篡改载荷部分
    let tampered = token.replace(".eyJleHAi", ".eyJleHBi");
    let err = verify_signed_bearer_token(
        &tampered,
        shared_secret,
        /*issuer*/ None,
        /*audience*/ None,
        /*max_clock_skew_seconds*/ 30,
    )
    .expect_err("tampered jwt should fail");
    assert_eq!(err.status_code(), StatusCode::UNAUTHORIZED);
}

// 测试：合法的签名 bearer 令牌应通过校验
#[test]
fn signed_bearer_token_verification_accepts_valid_token() {
    let shared_secret = b"0123456789abcdef0123456789abcdef";
    let token = signed_token(
        shared_secret,
        json!({
            "exp": OffsetDateTime::now_utc().unix_timestamp() + 60,
            "iss": "issuer",
            "aud": "audience",
        }),
    );
    verify_signed_bearer_token(
        &token,
        shared_secret,
        Some("issuer"),
        Some("audience"),
        /*max_clock_skew_seconds*/ 30,
    )
    .expect("valid signed token should verify");
}

// 测试：受众为数组且包含期望受众时也应通过校验
#[test]
fn signed_bearer_token_verification_accepts_multiple_audiences() {
    let shared_secret = b"0123456789abcdef0123456789abcdef";
    let token = signed_token(
        shared_secret,
        json!({
            "exp": OffsetDateTime::now_utc().unix_timestamp() + 60,
            "aud": ["other-audience", "audience"],
        }),
    );
    verify_signed_bearer_token(
        &token,
        shared_secret,
        /*issuer*/ None,
        Some("audience"),
        /*max_clock_skew_seconds*/ 30,
    )
    .expect("jwt audience arrays should verify");
}

// 测试：alg=none 的令牌必须被拒绝
#[test]
fn signed_bearer_token_verification_rejects_alg_none_tokens() {
    let claims_segment = URL_SAFE_NO_PAD.encode(
        serde_json::to_vec(&json!({
            "exp": OffsetDateTime::now_utc().unix_timestamp() + 60,
        }))
        .unwrap(),
    );
    let header_segment = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#);
    let token = format!("{header_segment}.{claims_segment}.");
    let err = verify_signed_bearer_token(
        &token,
        b"0123456789abcdef0123456789abcdef",
        /*issuer*/ None,
        /*audience*/ None,
        /*max_clock_skew_seconds*/ 30,
    )
    .expect_err("alg=none jwt should be rejected");
    assert_eq!(err.status_code(), StatusCode::UNAUTHORIZED);
}

// 测试：缺少 exp 声明的令牌应被拒绝
#[test]
fn signed_bearer_token_verification_rejects_missing_exp() {
    let shared_secret = b"0123456789abcdef0123456789abcdef";
    let token = signed_token(
        shared_secret,
        json!({
            "iss": "issuer",
        }),
    );
    let err = verify_signed_bearer_token(
        &token,
        shared_secret,
        /*issuer*/ None,
        /*audience*/ None,
        /*max_clock_skew_seconds*/ 30,
    )
    .expect_err("jwt without exp should be rejected");
    assert_eq!(err.status_code(), StatusCode::UNAUTHORIZED);
}

// 测试：过短的共享密钥应被拒绝
#[test]
fn validate_signed_bearer_secret_rejects_short_secret() {
    let err = validate_signed_bearer_secret(Path::new("/tmp/secret"), b"too-short")
        .expect_err("short shared secret should be rejected");
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    assert!(
        err.to_string().contains("must be at least 32 bytes"),
        "unexpected error: {err}"
    );
}