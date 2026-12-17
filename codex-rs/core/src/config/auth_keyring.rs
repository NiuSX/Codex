// 认证配置的构建：从完整 Config 与从部分加载的 bootstrap 配置两处构造 AuthConfig。

use super::Config;                                     // 完整配置
use super::ConfigTomlLoadResult;                       // 部分加载的 TOML 配置结果（含层栈与要求）
use super::ManagedFeatures;                            // 托管特性（含 requirements 约束）
use super::resolve_bootstrap_auth_route_config;        // 解析 bootstrap 认证路由配置
use codex_config::types::AuthKeyringBackendKind;       // 认证密钥环后端类型（Secrets / Direct）
use codex_features::Feature;                           // 特性开关枚举
use codex_features::FeatureConfigSource;               // 特性配置来源
use codex_features::FeatureOverrides;                  // 特性覆盖
use codex_features::Features;                          // 特性集合
use codex_login::AuthConfig;                           // 登录认证配置
use std::path::Path;                                   // 路径

impl Config {
    /// 返回认证密钥环后端类型。
    ///
    /// 若启用了 `SecretAuthStorage` 特性则使用 `Secrets`，否则使用 `Direct`。
    pub fn auth_keyring_backend_kind(&self) -> AuthKeyringBackendKind {
        auth_keyring_backend_kind_from_secret_auth_storage(
            self.features.enabled(Feature::SecretAuthStorage),
        )
    }

    /// 从完整配置构建认证配置（`AuthConfig`）。
    ///
    /// 各字段来源：
    /// - `codex_home`：配置的 codex home 路径；
    /// - `auth_credentials_store_mode`：CLI 指定的凭据存储模式；
    /// - `keyring_backend_kind`：由 `auth_keyring_backend_kind()` 推导；
    /// - `forced_login_method`：配置中的强制登录方式；
    /// - `chatgpt_base_url`：配置的 ChatGPT 基础 URL；
    /// - `forced_chatgpt_workspace_id`：配置的强制 workspace 列表；
    /// - `managed_auth_policy`：来自配置层栈 requirements 的托管认证策略；
    /// - `auth_route_config`：由 `auth_route_config()` 解析的认证路由配置。
    pub fn auth_config(&self) -> AuthConfig {
        AuthConfig {
            codex_home: self.codex_home.to_path_buf(),
            auth_credentials_store_mode: self.cli_auth_credentials_store_mode,
            keyring_backend_kind: self.auth_keyring_backend_kind(),
            forced_login_method: self.forced_login_method,
            chatgpt_base_url: Some(self.chatgpt_base_url.clone()),
            forced_chatgpt_workspace_id: self.forced_chatgpt_workspace_id.clone(),
            managed_auth_policy: self.config_layer_stack.requirements().managed_auth_policy(),
            auth_route_config: self.auth_route_config(),
        }
    }
}

/// 从本地已解析的 bootstrap 配置构建认证设置。
///
/// 用途：在获取云端 requirements 之前、完整 [`Config`] 尚不可用时使用。
/// 保留已配置的凭据存储、密钥环后端、ChatGPT 基础 URL、认证路由，
/// 以及托管的登录/workspace 限制。
///
/// 处理要点：
/// - 旧的 workspace 设置为空意味着“无限制”，而非空允许列表：因此空字符串项会被过滤掉，
///   若最终列表为空则置为 `None`；
/// - 以 `bootstrap_config.config_toml` 与层栈中的 requirements 为来源构造 `AuthConfig`；
/// - 若 requirements 强制指定了 `cli_auth_credentials_store` 或 `chatgpt_base_url`，
///   则覆盖本地值；
/// - 最后调用 `auth_config.validate()` 校验。
pub fn bootstrap_auth_config(
    codex_home: &Path,
    bootstrap_config: &ConfigTomlLoadResult,
) -> std::io::Result<AuthConfig> {
    let config = &bootstrap_config.config_toml;
    let requirements = bootstrap_config.config_layer_stack.requirements();
    // 旧的 workspace 设置为空表示“无限制”，而非空允许列表。
    let forced_chatgpt_workspace_id = config
        .forced_chatgpt_workspace_id
        .clone()
        .map(|workspaces| {
            workspaces
                .into_vec()
                .into_iter()
                .map(|workspace| workspace.trim().to_string())
                .filter(|workspace| !workspace.is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|workspaces| !workspaces.is_empty());
    let mut auth_config = AuthConfig {
        codex_home: codex_home.to_path_buf(),
        auth_credentials_store_mode: config.cli_auth_credentials_store.unwrap_or_default(),
        keyring_backend_kind: resolve_bootstrap_auth_keyring_backend_kind(bootstrap_config)?,
        forced_login_method: config.forced_login_method,
        chatgpt_base_url: config.chatgpt_base_url.clone(),
        forced_chatgpt_workspace_id,
        managed_auth_policy: requirements.managed_auth_policy(),
        auth_route_config: resolve_bootstrap_auth_route_config(
            config,
            requirements.feature_requirements.as_ref(),
        )?,
    };
    // 托管 requirements 强制指定时，覆盖本地值。
    if let Some(required) = requirements.cli_auth_credentials_store.as_ref() {
        auth_config.auth_credentials_store_mode = required.value;
    }
    if let Some(required) = requirements.chatgpt_base_url.as_ref() {
        auth_config.chatgpt_base_url = Some(required.value.clone());
    }
    // 校验并返回。
    auth_config.validate()?;
    Ok(auth_config)
}

/// 从部分加载的 bootstrap 配置解析认证密钥环后端类型。
///
/// 用途：适用于必须在加载托管云端 requirements 之前、完整 [`Config`] 尚不存在时
/// 读取认证的启动路径。
///
/// 流程：
/// 1. 从 TOML 特性配置与默认值构造 `Features`（含实验性标志）；
/// 2. 结合 requirements 中的特性要求构造 `ManagedFeatures`；
/// 3. 根据 `SecretAuthStorage` 是否（在托管约束下）启用，推导后端类型。
pub fn resolve_bootstrap_auth_keyring_backend_kind(
    bootstrap_config: &ConfigTomlLoadResult,
) -> std::io::Result<AuthKeyringBackendKind> {
    let config_toml = &bootstrap_config.config_toml;
    // 从 TOML 特性配置与默认值构造特性集合。
    let features = Features::from_sources(
        FeatureConfigSource {
            features: config_toml.features.as_ref(),
            experimental_use_unified_exec_tool: config_toml.experimental_use_unified_exec_tool,
        },
        FeatureConfigSource::default(),
        FeatureOverrides::default(),
    );
    // 结合 requirements 中的特性要求构造托管特性。
    let managed_features = ManagedFeatures::from_configured(
        features,
        bootstrap_config
            .config_layer_stack
            .requirements()
            .feature_requirements
            .clone(),
    )?;
    // 按 SecretAuthStorage 是否启用推导后端类型。
    Ok(auth_keyring_backend_kind_from_secret_auth_storage(
        managed_features.enabled(Feature::SecretAuthStorage),
    ))
}

/// 根据 `SecretAuthStorage` 是否启用，返回对应的密钥环后端类型。
///
/// - 启用 → `Secrets`；
/// - 未启用 → `Direct`。
fn auth_keyring_backend_kind_from_secret_auth_storage(
    secret_auth_storage_enabled: bool,
) -> AuthKeyringBackendKind {
    if secret_auth_storage_enabled {
        AuthKeyringBackendKind::Secrets
    } else {
        AuthKeyringBackendKind::Direct
    }
}

#[cfg(test)]
#[path = "auth_keyring_tests.rs"]                    // 测试模块位于同目录的 auth_keyring_tests.rs
mod tests;