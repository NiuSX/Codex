// 认证配置构建相关测试：验证密钥环后端解析、托管认证策略的 workspace/登录方式交叉约束、
// 以及 bootstrap 认证配置对托管存储与 ChatGPT 基础 URL 的覆盖。

use super::*;                                          // 引入父模块（bootstrap_auth_config 等）
use codex_config::ConfigLayerStack;                    // 配置层栈
use codex_config::ConfigRequirements;                  // 配置要求（托管策略）
use codex_config::ConfigRequirementsToml;              // 配置要求的 TOML 表示
use codex_config::FeatureRequirementsToml;             // 特性要求的 TOML 表示
use codex_config::RequirementSource;                   // 要求来源（此处为 Unknown）
use codex_config::Sourced;                             // 带来源的值（Sourced<T>）
use codex_config::config_toml::ConfigToml;             // 配置 TOML 结构
use codex_config::config_toml::ForcedChatgptWorkspaceIds; // 强制 ChatGPT workspace ID 列表
use codex_config::types::AuthCredentialsStoreMode;     // 凭据存储模式
use codex_features::FeaturesToml;                      // 特性 TOML 表示
use codex_protocol::config_types::ForcedLoginMethod;   // 强制登录方式（Chatgpt / Api）
use pretty_assertions::assert_eq;                      // 更友好的断言差异输出
use std::collections::BTreeMap;                        // 有序映射

/// 测试：bootstrap 密钥环后端解析应依据 `secret_auth_storage` 特性，
/// 且托管 requirements 可强制覆盖本地特性值。
///
/// 覆盖三种情形：
/// 1. 本地特性为 `secret_auth_storage = true` → `Secrets`；
/// 2. 本地特性为 `secret_auth_storage = false` → `Direct`；
/// 3. 本地特性为 false，但托管 requirements 要求 `secret_auth_storage = true` → `Secrets`。
#[test]
fn resolve_bootstrap_auth_keyring_backend_kind_uses_secret_auth_storage_feature()
-> std::io::Result<()> {
    // 情形 1：本地特性开启。
    let config_toml = ConfigToml {
        features: Some(FeaturesToml::from(BTreeMap::from([(
            "secret_auth_storage".to_string(),
            true,
        )]))),
        ..Default::default()
    };
    assert_eq!(
        resolve_bootstrap_auth_keyring_backend_kind(&config_toml_load_result(
            config_toml,
            /*feature_requirements*/ None,
        )?)?,
        AuthKeyringBackendKind::Secrets
    );

    // 情形 2：本地特性关闭。
    let config_toml = ConfigToml {
        features: Some(FeaturesToml::from(BTreeMap::from([(
            "secret_auth_storage".to_string(),
            false,
        )]))),
        ..Default::default()
    };
    assert_eq!(
        resolve_bootstrap_auth_keyring_backend_kind(&config_toml_load_result(
            config_toml.clone(),
            /*feature_requirements*/ None,
        )?)?,
        AuthKeyringBackendKind::Direct
    );

    // 情形 3：本地关闭，但托管要求开启，应取 Secrets。
    let requirements = Sourced::new(
        FeatureRequirementsToml {
            entries: BTreeMap::from([("secret_auth_storage".to_string(), true)]),
            ..Default::default()
        },
        RequirementSource::Unknown,
    );
    assert_eq!(
        resolve_bootstrap_auth_keyring_backend_kind(&config_toml_load_result(
            config_toml,
            Some(requirements),
        )?)?,
        AuthKeyringBackendKind::Secrets
    );

    Ok(())
}

/// 测试：托管认证限制会对 workspace 取交集，并在“强制仅 ChatGPT 但无允许 workspace”时
/// 失败关闭（fail-closed，返回 PermissionDenied）。
#[test]
fn managed_auth_restrictions_intersect_workspaces_and_fail_closed() {
    // 本地配置：workspace 列表含 " denied " 与 " allowed "（注意首尾空格）。
    let config = ConfigToml {
        forced_login_method: None,
        forced_chatgpt_workspace_id: Some(ForcedChatgptWorkspaceIds::Multiple(vec![
            " denied ".to_string(),
            " allowed ".to_string(),
        ])),
        ..Default::default()
    };
    // 托管要求：仅允许 ChatGPT 登录；仅允许 workspace "allowed"。
    let mut requirements = ConfigRequirements {
        allowed_login_methods: Some(Sourced::new(
            vec![ForcedLoginMethod::Chatgpt],
            RequirementSource::Unknown,
        )),
        allowed_chatgpt_workspaces: Some(Sourced::new(
            vec!["allowed".to_string()],
            RequirementSource::Unknown,
        )),
        ..Default::default()
    };

    let bootstrap_config = ConfigTomlLoadResult {
        config_toml: config.clone(),
        config_layer_stack: ConfigLayerStack::new(
            Vec::new(),
            requirements.clone(),
            ConfigRequirementsToml::default(),
        )
        .expect("requirements should stack"),
    };
    let auth_config = bootstrap_auth_config(Path::new("codex-home"), &bootstrap_config)
        .expect("policy should resolve");
    // 本地未强制登录方式，但托管要求仅允许 ChatGPT。
    assert_eq!(auth_config.forced_login_method, None);
    assert!(auth_config.is_login_method_allowed(ForcedLoginMethod::Chatgpt));
    assert!(!auth_config.is_login_method_allowed(ForcedLoginMethod::Api));
    // 本地 workspace 被裁剪后保留（未与托管取交集）。
    assert_eq!(
        auth_config.forced_chatgpt_workspace_id,
        Some(vec!["denied".to_string(), "allowed".to_string()])
    );
    // 生效 workspace 为本地与托管的交集 → 仅 "allowed"。
    assert_eq!(
        auth_config.effective_chatgpt_workspaces(),
        Some(vec!["allowed".to_string()])
    );

    // 托管要求允许的 workspace 为空列表：在“仅 ChatGPT”策略下应失败关闭。
    requirements.allowed_chatgpt_workspaces =
        Some(Sourced::new(Vec::new(), RequirementSource::Unknown));
    let bootstrap_config = ConfigTomlLoadResult {
        config_toml: config,
        config_layer_stack: ConfigLayerStack::new(
            Vec::new(),
            requirements,
            ConfigRequirementsToml::default(),
        )
        .expect("requirements should stack"),
    };
    assert_eq!(
        bootstrap_auth_config(Path::new("codex-home"), &bootstrap_config)
            .expect_err("ChatGPT-only policy without an allowed workspace must fail")
            .kind(),
        std::io::ErrorKind::PermissionDenied
    );
}

/// 测试：bootstrap 认证配置应应用托管的凭据存储模式与 ChatGPT 基础 URL（覆盖本地值）。
#[test]
fn bootstrap_auth_config_applies_managed_store_and_chatgpt_base_url() {
    // 本地值。
    let configured_store = AuthCredentialsStoreMode::File;
    let configured_url = "https://user.example/backend-api/";
    // 托管值。
    let managed_store = AuthCredentialsStoreMode::Keyring;
    let managed_url = "https://managed.example/backend-api/";
    let config_toml = ConfigToml {
        cli_auth_credentials_store: Some(configured_store),
        chatgpt_base_url: Some(configured_url.to_string()),
        ..Default::default()
    };
    let requirements = ConfigRequirements {
        cli_auth_credentials_store: Some(Sourced::new(managed_store, RequirementSource::Unknown)),
        chatgpt_base_url: Some(Sourced::new(
            managed_url.to_string(),
            RequirementSource::Unknown,
        )),
        ..Default::default()
    };
    let bootstrap_config = ConfigTomlLoadResult {
        config_toml,
        config_layer_stack: ConfigLayerStack::new(
            Vec::new(),
            requirements,
            ConfigRequirementsToml::default(),
        )
        .expect("requirements should stack"),
    };

    let auth_config = bootstrap_auth_config(Path::new("codex-home"), &bootstrap_config)
        .expect("managed authentication settings should resolve");

    // 托管值覆盖本地值。
    assert_eq!(auth_config.auth_credentials_store_mode, managed_store);
    assert_eq!(auth_config.chatgpt_base_url.as_deref(), Some(managed_url));
}

/// 辅助函数：用给定 `ConfigToml` 与可选特性要求构造 `ConfigTomlLoadResult`
/// （内部创建空的层栈并合并 requirements）。
fn config_toml_load_result(
    config_toml: ConfigToml,
    feature_requirements: Option<Sourced<FeatureRequirementsToml>>,
) -> std::io::Result<ConfigTomlLoadResult> {
    let requirements = ConfigRequirements {
        feature_requirements,
        ..Default::default()
    };
    Ok(ConfigTomlLoadResult {
        config_toml,
        config_layer_stack: ConfigLayerStack::new(
            Vec::new(),
            requirements,
            ConfigRequirementsToml::default(),
        )?,
    })
}