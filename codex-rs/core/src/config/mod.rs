use crate::config::edit::ConfigEdit;
use crate::config::edit::ConfigEditsBuilder;
use crate::context::world_state::validate_managed_developer_instructions;
use crate::path_utils::normalize_for_native_workdir;
use crate::unified_exec::DEFAULT_MAX_BACKGROUND_TERMINAL_TIMEOUT_MS;
use crate::unified_exec::MIN_EMPTY_YIELD_TIME_MS;
use crate::windows_sandbox::WindowsSandboxLevelExt;
use crate::windows_sandbox::resolve_windows_sandbox_mode;
use crate::windows_sandbox::windows_sandbox_level_for_legacy_checks;
use codex_agent_roles::load_agent_roles;
use codex_config::CloudConfigBundleLoader;
use codex_config::ConfigLayerSource;
use codex_config::ConfigLayerStack;
use codex_config::ConfigPathContext;
use codex_config::ConfigRequirements;
use codex_config::ConfigRequirementsToml;
use codex_config::ConstrainedWithSource;
use codex_config::FeatureRequirementsToml;
use codex_config::ManagedAuthPolicy;
use codex_config::McpEnterpriseManagedAuthConfig;
use codex_config::McpServerRequirement;
use codex_config::PermissionConfig;
use codex_config::PluginRequirementsToml;
use codex_config::ProfileV2Name;
use codex_config::ResidencyRequirement;
use codex_config::SandboxModeRequirement;
use codex_config::Sourced;
use codex_config::ThreadConfigLoader;
use codex_config::apply_default_gcp_auth;
use codex_config::config_toml::CircuitBreakAction;
use codex_config::config_toml::ConfigToml;
use codex_config::config_toml::DEFAULT_PROJECT_DOC_MAX_BYTES;
use codex_config::config_toml::ProjectConfig;
use codex_config::config_toml::RealtimeAudioConfig;
use codex_config::config_toml::RealtimeConfig;
use codex_config::config_toml::ResponseProcessMode;
use codex_config::config_toml::ThreadStoreToml;
use codex_config::config_toml::validate_model_providers;
use codex_config::loader::load_config_layers_state;
use codex_config::loader::project_trust_key;
use codex_config::permissions_toml::PermissionProfileToml;
use codex_config::permissions_toml::PermissionsToml;
use codex_config::resolve_permission_config;
use codex_config::sandbox_mode_requirement_for_permission_profile;
use codex_config::translate_legacy_permissions;
use codex_config::types::ApprovalsReviewer;
use codex_config::types::AuthCredentialsStoreMode;
use codex_config::types::AuthKeyringBackendKind;
use codex_config::types::History;
use codex_config::types::ImageGenerationSettings;
use codex_config::types::McpServerConfig;
use codex_config::types::McpServerTransportConfig;
use codex_config::types::MemoriesConfig;
use codex_config::types::ModelAvailabilityNuxConfig;
use codex_config::types::Notice;
use codex_config::types::OAuthCredentialsStoreMode;
use codex_config::types::QuickDial;
use codex_config::types::ResumeCwdMode;
use codex_config::types::SessionPickerViewMode;
use codex_config::types::StatusLineSelection;
use codex_config::types::ToolSuggestConfig;
use codex_config::types::ToolSuggestDisabledTool;
use codex_config::types::ToolSuggestDiscoverable;
use codex_config::types::TuiKeymap;
use codex_config::types::TuiNotificationSettings;
use codex_config::types::TuiPetAnchor;
use codex_config::types::UriBasedFileOpener;
use codex_config::types::WindowsSandboxModeToml;
use codex_core_plugins::PluginLoadOutcome;
use codex_core_plugins::PluginsConfigInput;
use codex_exec_server::ExecutorFileSystem;
use codex_exec_server::LOCAL_FS;
use codex_exec_server::ReadFileOptions;
use codex_features::CodeModeConfigToml;
use codex_features::CurrentTimeReminderConfigToml;
use codex_features::CurrentTimeReminderDeliveryMode;
use codex_features::CurrentTimeSource;
use codex_features::Feature;
use codex_features::FeatureConfigSource;
use codex_features::FeatureOverrides;
use codex_features::FeatureToml;
use codex_features::Features;
use codex_features::FeaturesToml;
use codex_features::GuardianV3ConfigToml;
use codex_features::MultiAgentV2ConfigToml;
use codex_features::NetworkProxyConfigToml;
use codex_features::RuntimeAuthMode;
use codex_features::SleepToolMode;
use codex_features::TokenBudgetConfigToml;
use codex_git_utils::resolve_root_git_project_for_trust;
use codex_http_client::HttpClientFactory;
use codex_http_client::OutboundProxyPolicy;
use codex_login::AuthManagerConfig;
use codex_login::AuthRouteConfig;
use codex_mcp::DEFAULT_OPTIONAL_MCP_STARTUP_GRACE;
use codex_mcp::McpClientConfig;
use codex_mcp::McpConfig;
use codex_mcp::McpPluginAttribution;
use codex_mcp::McpProtocolMode;
use codex_mcp::McpServerRegistration;
use codex_mcp::ResolvedMcpCatalog;
use codex_model_provider::ChatgptBaseUrl;
use codex_model_provider::DEFAULT_CHATGPT_BASE_URL;
use codex_model_provider::ProviderCapabilities;
use codex_model_provider_info::GCP_PROVIDER_ID;
use codex_model_provider_info::GatewayOAuthConfig;
use codex_model_provider_info::LEGACY_OLLAMA_CHAT_PROVIDER_ID;
use codex_model_provider_info::ModelProviderInfo;
use codex_model_provider_info::OLLAMA_CHAT_PROVIDER_REMOVED_ERROR;
use codex_model_provider_info::OPENAI_PROVIDER_ID;
use codex_model_provider_info::built_in_model_providers;
use codex_model_provider_info::merge_configured_model_providers;
use codex_models_manager::ModelsManagerConfig;
use codex_prompts::ResolvedModelMessages;
use codex_protocol::MemoryVersion;
use codex_protocol::config_types::AltScreenMode;
use codex_protocol::config_types::AutoCompactTokenLimitScope;
use codex_protocol::config_types::ForcedLoginMethod;
use codex_protocol::config_types::Personality;
use codex_protocol::config_types::ReasoningSummary;
use codex_protocol::config_types::SERVICE_TIER_DEFAULT_REQUEST_VALUE;
use codex_protocol::config_types::SandboxMode;
use codex_protocol::config_types::ServiceTier;
use codex_protocol::config_types::ShellEnvironmentPolicy;
use codex_protocol::config_types::TrustLevel;
use codex_protocol::config_types::Verbosity;
use codex_protocol::config_types::WebSearchConfig;
use codex_protocol::config_types::WebSearchMode;
use codex_protocol::config_types::WindowsSandboxLevel;
use codex_protocol::models::ActivePermissionProfile;
use codex_protocol::models::BaseInstructionsProvenance;
use codex_protocol::models::PermissionProfile;
pub use codex_protocol::models::PermissionProfileSnapshot;
use codex_protocol::models::ProfileWorkspaceRoot;
use codex_protocol::openai_models::ModelsResponse;
use codex_protocol::openai_models::ReasoningEffort;
use codex_protocol::permissions::DenyReadValidator;
use codex_protocol::permissions::DenyReadViolation;
use codex_protocol::permissions::FileSystemPath;
use codex_protocol::permissions::FileSystemSandboxPolicy;
use codex_protocol::permissions::FileSystemSandboxPolicyContext;
use codex_protocol::permissions::NetworkSandboxPolicy;
use codex_protocol::protocol::AskForApproval;
use codex_protocol::protocol::MultiAgentVersion;
use codex_protocol::protocol::SandboxPolicy;
use codex_rmcp_client::McpOAuthRefreshMode;
use codex_rollout_trace::TraceCaptureLimits;
use codex_sandboxing::SandboxType;
pub use codex_thread_store::ExtraConfig;
use codex_utils_absolute_path::AbsolutePathBuf;
use codex_utils_absolute_path::AbsolutePathBufGuard;
use codex_utils_path_uri::LegacyAppPathString;
use codex_utils_path_uri::PathConvention;
use codex_utils_path_uri::PathUri;
use codex_utils_path_uri::Platform;
use futures::FutureExt;
use futures::future::BoxFuture;
use http::HeaderValue;
use rmcp::model::ElicitationCapability;
use rmcp::model::FormElicitationCapability;
use rmcp::model::UrlElicitationCapability;
use serde::Deserialize;
use serde::Serialize;
use serde::de::IntoDeserializer;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::io::ErrorKind;
use std::num::NonZeroUsize;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::config::permissions::BUILT_IN_READ_ONLY_PROFILE;
use crate::config::permissions::BUILT_IN_WORKSPACE_PROFILE;
use crate::config::permissions::default_builtin_permission_profile_name;
use crate::config::permissions::network_proxy_config_for_profile_selection;
use crate::config::permissions::validate_user_permission_profile_names;
use crate::responses_metadata::validate_extra_metadata;
use codex_network_proxy::NetworkProxyConfig;
use toml::Value as TomlValue;
use toml_edit::DocumentMut;

mod auth_keyring;
pub mod edit;
mod guardian_policy;
mod managed_features;
mod metrics;
mod network_config;
mod network_proxy_spec;
mod otel;
mod permission_path;
mod permission_profile_catalog;
mod permission_profile_selection;
mod permissions;
mod requirements;
mod resolved_permission_profile;
pub(crate) use guardian_policy::resolve_guardian_policy_text;
pub(crate) use guardian_policy::resolve_guardian_reviewer;
mod runtime_refresh;
pub(crate) use runtime_refresh::RuntimeConfigRefresh;
#[cfg(test)]
mod schema;
mod token_budget_startup;
mod windows_sandbox_config;
pub use crate::statsig::HostIdentity as StatsigHostIdentity;
pub use crate::statsig::StatsigSurface;
pub use auth_keyring::bootstrap_auth_config;
pub use auth_keyring::resolve_bootstrap_auth_keyring_backend_kind;
pub use codex_agent_roles::AgentRoleConfig;
pub use codex_config::ConfigLoadOptions;
pub use codex_config::Constrained;
pub use codex_config::ConstraintError;
pub use codex_config::ConstraintResult;
pub use codex_config::LoaderOverrides;
pub use codex_network_proxy::NetworkProxyAuditMetadata;
pub use codex_sandboxing::system_bwrap_warning;
pub use managed_features::ManagedFeatures;
pub(crate) use metrics::emit_session_start_metrics;
pub(crate) use metrics::legacy_multi_agent_disabled_sources;
pub use network_config::EnvironmentNetworkConfigError;
pub use network_config::NetworkConfigInputs;
pub use network_config::PreparedNetworkConfig;
pub use network_config::project_environment_profile_network;
pub use network_config::validate_environment_network_policy;
#[cfg(test)]
pub(crate) use network_proxy_spec::McpNetworkRoute;
pub use network_proxy_spec::NetworkProxySpec;
pub use network_proxy_spec::StartedNetworkProxy;
pub use permission_profile_catalog::PermissionProfileCatalogEntry;
pub use permission_profile_catalog::permission_profile_catalog;
use permission_profile_catalog::permission_profile_catalog_from_permissions;
use permission_profile_catalog::permission_profile_is_allowed;
pub use permission_profile_catalog::validate_permission_profile_for_deny_read;
pub use permission_profile_selection::ResolvedPermissionProfileSelection;
pub use permission_profile_selection::resolve_permission_profile_selection;
pub use permissions::CompiledPermissionProfile;
pub use permissions::WorkspaceWriteSettings;
pub use permissions::compile_permission_profile;
pub(crate) use permissions::is_builtin_permission_profile_name;
pub use permissions::network_proxy_config_from_profile_network;
pub use permissions::resolve_permission_profile;
pub(crate) use resolved_permission_profile::PermissionProfileState;
pub use token_budget_startup::TokenBudgetStartupConfig;
pub use windows_sandbox_config::PreparedWindowsSandboxConfig;
use windows_sandbox_config::config_allows_mxc;
pub use windows_sandbox_config::prepare_windows_sandbox_config;
use windows_sandbox_config::resolve_windows_sandbox_type;
pub use windows_sandbox_config::windows_mxc_allowed_by_config;

const DEFAULT_IGNORE_LARGE_UNTRACKED_DIRS: i64 = 200;
const DEFAULT_IGNORE_LARGE_UNTRACKED_FILES: i64 = 10 * 1024 * 1024;
pub(crate) const DEFAULT_ASYNC_COMPACTION_THRESHOLD_PERCENT: u8 = 65;

/// 表示公开配置选择了已停用的 `untrusted` 审批策略。
#[derive(Debug, thiserror::Error)]
#[error("approval_policy = \"untrusted\" is no longer supported; remove this setting")]
pub struct UnsupportedUntrustedApprovalPolicyError;

/// 仅为兼容保留的配置：让旧版 `ghost_snapshot` 设置仍能加载，尽管已不再生成快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhostSnapshotConfig {
    pub ignore_large_untracked_files: Option<i64>,
    pub ignore_large_untracked_dirs: Option<i64>,
    pub disable_warnings: bool,
}

impl Default for GhostSnapshotConfig {
    fn default() -> Self {
        Self {
            ignore_large_untracked_files: Some(DEFAULT_IGNORE_LARGE_UNTRACKED_FILES),
            ignore_large_untracked_dirs: Some(DEFAULT_IGNORE_LARGE_UNTRACKED_DIRS),
            disable_warnings: false,
        }
    }
}

/// 嵌入文档的最大字节数。超过该大小的文件会被*静默截断*，以免占用过多上下文窗口。
pub(crate) const AGENTS_MD_MAX_BYTES: usize = DEFAULT_PROJECT_DOC_MAX_BYTES; // 32 KiB
pub(crate) const DEFAULT_AGENT_MAX_THREADS: Option<usize> = Some(6);
pub(crate) const DEFAULT_MULTI_AGENT_V2_MAX_CONCURRENT_THREADS_PER_SESSION: usize = 4;
pub(crate) const DEFAULT_MULTI_AGENT_V2_MIN_WAIT_TIMEOUT_MS: i64 = 10_000;
pub(crate) const DEFAULT_MULTI_AGENT_V2_MAX_WAIT_TIMEOUT_MS: i64 = 3600 * 1000;
pub(crate) const DEFAULT_MULTI_AGENT_V2_DEFAULT_WAIT_TIMEOUT_MS: i64 = 30_000;
const DEFAULT_MULTI_AGENT_V2_TOOL_NAMESPACE: &str = "collaboration";

pub(crate) const HARD_MIN_MULTI_AGENT_V2_TIMEOUT_MS: i64 = 0;
pub(crate) const HARD_MAX_MULTI_AGENT_V2_TIMEOUT_MS: i64 =
    DEFAULT_MULTI_AGENT_V2_MAX_WAIT_TIMEOUT_MS;
pub(crate) const DEFAULT_AGENT_MAX_DEPTH: i32 = 1;
const LOCAL_DEV_BUILD_VERSION: &str = "0.0.0";

pub const CONFIG_TOML_FILE: &str = "config.toml";
const CONFIG_PROFILE_V2_SUFFIX: &str = ".config.toml";

/// 从环境变量读取 SQLite 主目录，并相对于工作目录解析；为空则返回 `None`。
fn resolve_sqlite_home_env(resolved_cwd: &Path) -> Option<AbsolutePathBuf> {
    let raw = std::env::var(codex_state::SQLITE_HOME_ENV).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(AbsolutePathBuf::resolve_path_against_base(
        trimmed,
        resolved_cwd,
    ))
}

/// 解析 CLI 认证凭据的存储模式：本地开发构建下将 keyring/auto 降级为 file。
fn resolve_cli_auth_credentials_store_mode(
    configured: AuthCredentialsStoreMode,
    package_version: &str,
) -> AuthCredentialsStoreMode {
    match (package_version, configured) {
        (
            LOCAL_DEV_BUILD_VERSION,
            AuthCredentialsStoreMode::Keyring | AuthCredentialsStoreMode::Auto,
        ) => AuthCredentialsStoreMode::File,
        (_, mode) => mode,
    }
}

/// 解析 MCP OAuth 凭据的存储模式：本地开发构建下将 keyring/auto 降级为 file。
fn resolve_mcp_oauth_credentials_store_mode(
    configured: OAuthCredentialsStoreMode,
    package_version: &str,
) -> OAuthCredentialsStoreMode {
    match (package_version, configured) {
        (
            LOCAL_DEV_BUILD_VERSION,
            OAuthCredentialsStoreMode::Keyring | OAuthCredentialsStoreMode::Auto,
        ) => OAuthCredentialsStoreMode::File,
        (_, mode) => mode,
    }
}

/// 构造测试用的默认配置。
#[cfg(test)]
pub(crate) async fn test_config() -> Config {
    let codex_home = tempfile::tempdir().expect("create temp dir");
    Config::load_from_base_config_with_overrides(
        ConfigToml {
            model: Some("gpt-5.5".to_string()),
            features: Some(
                BTreeMap::from([
                    (Feature::ToolSuggest.key().to_string(), false),
                    (Feature::RecommendedPlugins.key().to_string(), false),
                ])
                .into(),
            ),
            ..Default::default()
        },
        ConfigOverrides::default(),
        AbsolutePathBuf::from_absolute_path(codex_home.path()).expect("temp dir should resolve"),
    )
    .await
    .expect("load default test config")
}

/// 宿主提供的 stdio 服务器的进程内启动目录。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpLaunchCwds {
    pub plugins: HashMap<String, HashMap<String, AbsolutePathBuf>>,
    /// 服务器名称、预期可执行文件与启动目录。
    pub configured: HashMap<String, (String, AbsolutePathBuf)>,
}

/// 从磁盘加载并与覆盖项合并后的应用配置（权限部分）。
#[derive(Debug, Clone, PartialEq)]
pub struct Permissions {
    /// 执行命令的审批策略。
    pub approval_policy: Constrained<AskForApproval>,
    /// 受约束的权限配置及其所选配置标识（若来自内置或命名配置）。
    permission_profile_state: PermissionProfileState,
    /// 与用户自定义拒绝规则分开保留的托管拒绝读取规则。
    managed_deny_read_policy: Option<Arc<FileSystemSandboxPolicy>>,
    /// 线程级运行时工作区根目录。权限配置中符号化的 `:workspace_roots` 条目会基于这些根目录展开。
    workspace_roots: Vec<AbsolutePathBuf>,
    /// 应用于所有派生进程的有效网络配置。
    pub network: Option<NetworkProxySpec>,
    /// 模型是否可为基于 shell 的工具请求登录 shell，默认为 `true`。
    ///
    /// 为 `true` 时，模型可请求登录 shell（`login = true`），省略 `login` 则默认使用登录 shell。
    /// 为 `false` 时，模型永远不能使用登录 shell：`login = true` 的请求会被拒绝，
    /// 省略 `login` 则默认使用非登录 shell。
    pub allow_login_shell: bool,
    /// 构建 shell/unified exec 进程环境时使用的策略。
    pub shell_environment_policy: ShellEnvironmentPolicy,
    /// 由 `[windows].sandbox` 或旧版功能键推导出的有效 Windows 沙箱模式。
    pub windows_sandbox_mode: Option<WindowsSandboxModeToml>,
    /// 已配置的 Windows 后端；本地选择请使用 `Config::effective_local_windows_sandbox_type()`。
    pub windows_sandbox_type: SandboxType,
}

impl Permissions {
    /// 根据最小进程内配置所需的受约束值构建权限。
    pub fn from_approval_and_profile(
        approval_policy: Constrained<AskForApproval>,
        permission_profile: Constrained<PermissionProfile>,
    ) -> ConstraintResult<Self> {
        Ok(Self {
            approval_policy,
            permission_profile_state: PermissionProfileState::from_constrained_legacy(
                permission_profile,
            )?,
            managed_deny_read_policy: None,
            workspace_roots: Vec::new(),
            network: None,
            allow_login_shell: true,
            shell_environment_policy: ShellEnvironmentPolicy::default(),
            windows_sandbox_mode: None,
            windows_sandbox_type: SandboxType::None,
        })
    }

    /// 获取权限配置状态的引用。
    pub(crate) fn permission_profile_state(&self) -> &PermissionProfileState {
        &self.permission_profile_state
    }

    /// 替换权限配置状态。
    pub(crate) fn set_permission_profile_state(
        &mut self,
        permission_profile_state: PermissionProfileState,
    ) {
        self.permission_profile_state = permission_profile_state;
    }

    /// 应用由核心会话状态发出的权限配置快照。
    ///
    /// 这是供 `SessionConfigured` 消费者使用的可信状态桥接。
    /// 配置加载与 app-server 的选择应通过配置解析命名配置，而不是直接构造快照。
    pub fn set_permission_profile_from_session_snapshot(
        &mut self,
        snapshot: PermissionProfileSnapshot,
    ) -> ConstraintResult<()> {
        self.permission_profile_state
            .set_permission_profile_snapshot(snapshot)
    }

    /// 用可信的会话快照替换当前权限约束。
    /// 仅用于在本地配置约束拒绝快照后仍必须镜像核心会话状态的客户端。
    pub fn replace_permission_profile_from_session_snapshot(
        &mut self,
        snapshot: PermissionProfileSnapshot,
    ) -> ConstraintResult<()> {
        let permission_profile = Constrained::allow_only(snapshot.permission_profile().clone());
        self.permission_profile_state =
            PermissionProfileState::from_constrained_snapshot(permission_profile, snapshot)?;
        Ok(())
    }

    /// 借用规范权限配置（尚未应用运行时工作区根目录展开）。
    pub fn permission_profile(&self) -> &PermissionProfile {
        self.permission_profile_state.permission_profile()
    }

    /// 检查是否允许设置给定的权限配置。
    pub fn can_set_permission_profile(
        &self,
        permission_profile: &PermissionProfile,
    ) -> ConstraintResult<()> {
        let permission_profile =
            self.permission_profile_preserving_managed_denied_reads(permission_profile.clone());
        self.permission_profile_state
            .can_set_legacy_permission_profile(&permission_profile)
    }

    /// 设置运行时工作区根目录。
    pub fn set_workspace_roots(&mut self, workspace_roots: Vec<AbsolutePathBuf>) {
        self.workspace_roots = workspace_roots;
    }

    /// 获取运行时工作区根目录。
    pub fn workspace_roots(&self) -> &[AbsolutePathBuf] {
        &self.workspace_roots
    }

    /// 来自用户可见配置或运行时选择的工作区根目录，不包含 Codex 内部专用的可写根目录。
    pub fn user_visible_workspace_roots(&self) -> &[AbsolutePathBuf] {
        &self.workspace_roots
    }

    /// 获取权限配置自身定义的工作区根目录。
    pub fn profile_workspace_roots(&self) -> &[ProfileWorkspaceRoot] {
        self.permission_profile_state.profile_workspace_roots()
    }

    /// 应用配置要求并展开运行时工作区根目录之后的有效运行时权限。
    pub fn effective_permission_profile(&self) -> PermissionProfile {
        self.permission_profile()
            .clone()
            .materialize_project_roots_with_workspace_roots(&self.workspace_roots)
    }

    /// 配置所选的命名权限配置（若当前配置有对应名称）。
    pub fn active_permission_profile(&self) -> Option<ActivePermissionProfile> {
        self.permission_profile_state.active_permission_profile()
    }

    /// 由规范配置推导出的有效文件系统沙箱策略。
    pub fn file_system_sandbox_policy(&self) -> FileSystemSandboxPolicy {
        self.effective_permission_profile()
            .file_system_sandbox_policy()
    }

    /// 由规范配置推导出的有效网络沙箱策略。
    pub fn network_sandbox_policy(&self) -> NetworkSandboxPolicy {
        self.permission_profile().network_sandbox_policy()
    }

    /// 将旧版沙箱策略投影为规范权限配置后，检查其能否应用于当前权限集。
    pub fn can_set_legacy_sandbox_policy(
        &self,
        sandbox_policy: &SandboxPolicy,
        cwd: &Path,
    ) -> ConstraintResult<()> {
        let permission_profile =
            PermissionProfile::from_legacy_sandbox_policy_for_cwd(sandbox_policy, cwd);
        self.can_set_permission_profile(&permission_profile)
    }

    /// 根据旧版沙箱策略设置权限，并保持各权限投影同步。
    pub fn set_legacy_sandbox_policy(
        &mut self,
        sandbox_policy: SandboxPolicy,
        cwd: &Path,
    ) -> ConstraintResult<()> {
        self.can_set_legacy_sandbox_policy(&sandbox_policy, cwd)?;
        let permission_profile =
            PermissionProfile::from_legacy_sandbox_policy_for_cwd(&sandbox_policy, cwd);
        self.workspace_roots = match &sandbox_policy {
            SandboxPolicy::WorkspaceWrite { writable_roots, .. } => {
                let mut workspace_roots = vec![
                    AbsolutePathBuf::from_absolute_path(cwd)
                        .unwrap_or_else(|_| AbsolutePathBuf::resolve_path_against_base(cwd, "/")),
                ];
                for root in writable_roots {
                    if !workspace_roots.iter().any(|existing| existing == root) {
                        workspace_roots.push(root.clone());
                    }
                }
                workspace_roots
            }
            SandboxPolicy::DangerFullAccess
            | SandboxPolicy::ExternalSandbox { .. }
            | SandboxPolicy::ReadOnly { .. } => vec![
                AbsolutePathBuf::from_absolute_path(cwd)
                    .unwrap_or_else(|_| AbsolutePathBuf::resolve_path_against_base(cwd, "/")),
            ],
        };

        self.set_permission_profile(permission_profile)
    }

    /// 根据规范配置设置权限。
    pub fn set_permission_profile(
        &mut self,
        permission_profile: PermissionProfile,
    ) -> ConstraintResult<()> {
        let permission_profile =
            self.permission_profile_preserving_managed_denied_reads(permission_profile);
        self.permission_profile_state
            .set_legacy_permission_profile(permission_profile)
    }

    /// 在给定权限配置中保留托管的拒绝读取限制（完全访问与外部沙箱除外）。
    fn permission_profile_preserving_managed_denied_reads(
        &self,
        permission_profile: PermissionProfile,
    ) -> PermissionProfile {
        let Some(managed_deny_read_policy) = self.managed_deny_read_policy.as_ref() else {
            return permission_profile;
        };
        if matches!(
            sandbox_mode_requirement_for_permission_profile(&permission_profile),
            SandboxModeRequirement::DangerFullAccess | SandboxModeRequirement::ExternalSandbox
        ) {
            return permission_profile;
        }
        let enforcement = permission_profile.enforcement();
        let (mut file_system_policy, network_policy) = permission_profile.to_runtime_permissions();
        file_system_policy.preserve_deny_read_restrictions_from(managed_deny_read_policy);
        PermissionProfile::from_runtime_permissions_with_enforcement(
            enforcement,
            &file_system_policy,
            network_policy,
        )
    }
}

// 仅当网络策略仍由 Codex 负责时，配置覆盖才会继承所选配置的代理/允许列表设置。
// `Disabled` 表示没有外层沙箱，此时启动托管代理会收窄该覆盖，因此不继承。
fn profile_allows_configured_network_proxy(permission_profile: &PermissionProfile) -> bool {
    match permission_profile {
        PermissionProfile::Managed { network, .. } | PermissionProfile::External { network } => {
            network.is_enabled()
        }
        PermissionProfile::Disabled => false,
    }
}

/// 构建网络代理规格：按需启用凭据遮蔽，并结合托管网络要求生成最终规格。
fn build_network_proxy_spec(
    mut configured_network_proxy_config: NetworkProxyConfig,
    network_requirements: Option<Sourced<codex_config::NetworkConstraints>>,
    permission_profile: &PermissionProfile,
    environment_overrides: &HashMap<String, String>,
    features: &ManagedFeatures,
    feature_settings: Option<&FeaturesToml>,
) -> std::io::Result<Option<NetworkProxySpec>> {
    if features.enabled(Feature::CredentialMasking) {
        configured_network_proxy_config.set_credential_broker_enabled(/*enabled*/ true);
        if let Some(credentials) = network_proxy_toml_config(feature_settings)
            .and_then(|network_proxy| network_proxy.credentials.as_ref())
        {
            configured_network_proxy_config
                .credential_providers
                .clone_from(credentials);
        }
    }
    configured_network_proxy_config.configure_credential_broker_environment(environment_overrides);
    PreparedNetworkConfig {
        configured_proxy: configured_network_proxy_config,
    }
    .build(network_requirements, permission_profile)
}

/// 已配置的线程持久化后端。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ThreadStoreConfig {
    /// 使用 rollout JSONL 文件与 sqlite 元数据在本地持久化线程。
    #[default]
    Local,
    /// 仅用于测试和调试配置的内存线程存储。
    InMemory { id: String },
}

/// 宿主为该线程的 Guardian 推理解析出的提供方。
#[derive(Debug, Clone, PartialEq)]
pub struct GuardianInferenceProvider {
    pub id: String,
    pub info: ModelProviderInfo,
}

/// 从磁盘加载并与覆盖项合并后的应用配置。
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// 由 app-server 持有的目标地址策略；其他运行时保持不受管理。
    pub application_network_policy: codex_http_client::NetworkPolicy,
    /// 由 app-server 配置所有者安装的认证引导路由。
    pub application_auth_route_config: Option<AuthRouteConfig>,
    /// 该 [`Config`] 的来源信息（合并后的各层及强制执行的要求）。
    pub config_layer_stack: ConfigLayerStack,

    /// 随此快照解析出的插件设置（尚未进行能力准入）。
    pub plugins: codex_config::types::PluginsConfigToml,

    /// 配置加载期间收集、需在启动时展示的警告。
    pub startup_warnings: Vec<String>,

    /// 可选的模型选择覆盖。
    pub model: Option<String>,

    /// 新线程与非交互轮次的默认 Daybreak 偏好。
    pub daybreak_enabled: bool,

    /// 新轮次的有效服务层级请求标识偏好。
    /// `default` 表示用户明确选择了标准路由。
    pub service_tier: Option<String>,

    /// 专用于评审会话的模型。
    pub review_model: Option<String>,

    /// 模型的上下文窗口大小（token 数）。
    pub model_context_window: Option<i64>,

    /// 触发对话历史自动压缩的 token 用量阈值。
    pub model_auto_compact_token_limit: Option<i64>,

    /// 控制 `model_auto_compact_token_limit` 作用于完整的活动上下文，
    /// 还是仅作用于已携带的压缩窗口前缀之后的 token。
    pub model_auto_compact_token_limit_scope: AutoCompactTokenLimitScope,

    /// 触发轮次结束压缩的可用上下文窗口百分比，为零则禁用轮次结束压缩。
    pub model_post_turn_compact_threshold_percent: u8,

    /// 启动后台压缩时占模型完整上下文窗口的百分比。
    pub async_compaction_threshold_percent: u8,

    /// `model_providers` 映射中用于指定所用提供方的键。
    pub model_provider_id: String,

    /// 发起模型 API 请求所需的信息。
    pub model_provider: ModelProviderInfo,

    /// 宿主为 Guardian 选定的推理提供方。设置后，Guardian 的评审历史独立于 actor 压缩，
    /// 且从不复用 actor 的检查点；未设置时，Guardian 继承 actor 的提供方及既有历史策略。
    pub guardian_model_provider: Option<Arc<GuardianInferenceProvider>>,

    /// 已弃用：`friendly` 与 `pragmatic` 不再用于选择风格。
    pub personality: Option<Personality>,

    /// shell 工具执行的有效权限配置。
    pub permissions: Permissions,

    /// 配置是否显式选择了命名权限配置，而非旧版 `sandbox_mode` 语法。
    pub explicit_permission_profile_mode: bool,

    /// 有效配置中可用的用户自定义权限配置。
    pub custom_permission_profiles: Vec<PermissionProfileCatalogEntry>,

    /// 配置审批请求升级后路由到谁评审。这不会禁用 ARC 等其他独立的安全检查。
    pub approvals_reviewer: ApprovalsReviewer,
    /// 托管要求替换有效选择时，用户所请求的评审者。
    /// `None` 表示使用 `approvals_reviewer`，包括以编程方式构造的配置。
    pub requested_approvals_reviewer: Option<ApprovalsReviewer>,

    /// enforce_residency 表示网络流量不能路由到特定地域之外。
    /// HTTP 客户端应使用后端专用的请求头或 URL 来强制执行。
    pub enforce_residency: Constrained<Option<ResidencyRequirement>>,

    /// 为 `true` 时，后端发出的 `AgentReasoning` 事件不会显示在前端输出中，
    /// 可在用户只关心最终回复时减少视觉噪音。
    pub hide_agent_reasoning: bool,

    /// 为 `true` 时，`AgentReasoningRawContentEvent` 事件会显示在 UI/输出中，默认为 `false`。
    pub show_raw_agent_reasoning: bool,

    /// 基础指令覆盖。
    pub base_instructions: Option<String>,

    /// 基础指令由其他会话或锁文件提供时的来源信息。
    pub base_instructions_provenance: Option<BaseInstructionsProvenance>,

    /// 作为独立消息注入的开发者指令覆盖。
    pub developer_instructions: Option<String>,

    /// 来自 requirements.toml 或 config.toml 的 Guardian 专用策略配置覆盖。
    /// 它会被插入固定 guardian 提示模板的 `# Policy Configuration` 小节，
    /// 而不是替换整个 guardian 开发者提示。
    pub guardian_policy_config: Option<String>,
    /// 启动加载或上次策略刷新之前观察到的 Guardian 发布版本。
    pub guardian_policy_revision: u64,

    /// 由托管要求或宿主提供的额外 Guardian 策略，
    /// 与解析后的租户策略一起渲染到 `{{ extra_policy }}`。
    pub guardian_extra_policy: Option<String>,

    /// 宿主提供的 Guardian 提示模板。
    /// 构建评审会话时，解析后的策略配置会替换其中的 `{{ tenant_policy_config }}` 占位符。
    pub guardian_policy_template: Option<String>,
    /// Guardian 评审与评分共用的转录编码。
    pub guardian_transcript_mode: codex_protocol::TranscriptFormat,
    /// app-server 安装扩展时捕获的 GV3 设置。
    pub guardian_v3: Option<Arc<GuardianV3ConfigToml>>,
    /// 同步 Guardian 的冻结分段策略；缺省则保持固定预算。
    pub guardian_sync_elastic_budget: Option<codex_guardian_context::ElasticBudgetConfig>,
    /// 异步 Guardian 的冻结分段策略；缺省则保持固定预算。
    pub guardian_async_elastic_budget: Option<codex_guardian_context::ElasticBudgetConfig>,

    /// 可选的、用于替换受控历史检索指令的提示。
    /// 与其他 Guardian 策略覆盖一样，空白配置值视为未设置。
    pub guardian_conversation_history_prompt: Option<String>,

    /// 可选的每次响应历史工具预算。Guardian 默认为 4,000 token，并保留父级更严格的工具限制。
    pub guardian_conversation_history_max_output_tokens: Option<NonZeroUsize>,

    /// Guardian 熔断器中断一轮时，是否包含结构化错误。
    pub guardian_circuit_break_action: CircuitBreakAction,

    /// Guardian 评审的总体预算。`None` 表示不限制；取消仍然有效。
    pub guardian_review_timeout: Option<Duration>,

    /// 是否注入 `<permissions instructions>` 开发者块。
    pub include_permissions_instructions: bool,

    /// 是否注入 `<apps_instructions>` 开发者块。
    pub include_apps_instructions: bool,

    /// 是否注入 `<collaboration_mode>` 开发者块。
    pub include_collaboration_mode_instructions: bool,

    /// 是否注入 `<skills_instructions>` 开发者块。
    pub include_skill_instructions: bool,

    /// 可选的可用技能目录 token 预算覆盖。
    pub skill_max_context_tokens: Option<NonZeroUsize>,

    /// 是否发现云端技能并暴露给模型。
    pub cloud_skill_enabled: bool,

    /// 是否向模型暴露由编排器持有的 MCP 工具。
    pub orchestrator_mcp_enabled: bool,

    /// 是否注入 `<environment_context>` 用户块。
    pub include_environment_context: bool,

    /// 环境上下文是否包含当前日期与时区。
    pub include_environment_context_time: bool,

    /// 压缩提示覆盖。
    pub compact_prompt: Option<String>,

    /// 可选的外部通知命令。设置后，Codex 会在每个已完成的*轮次*
    /// （即智能体处理完一次用户提交）之后启动该程序。
    /// 取值必须是拆分为 argv 的完整命令，**不含**末尾的 JSON 参数——
    /// Codex 会额外追加一个包含事件 JSON 载荷的参数。
    ///
    /// `~/.codex/config.toml` 示例：
    ///
    /// ```toml
    /// notify = ["notify-send", "Codex"]
    /// ```
    ///
    /// 实际调用形式：
    ///
    /// ```shell
    /// notify-send Codex '{"type":"agent-turn-complete","turn-id":"12345"}'
    /// ```
    ///
    /// 未设置则禁用该功能。
    pub notify: Option<Vec<String>>,

    /// TUI 通知设置，包括启用的事件、投递方式与焦点条件。
    pub tui_notifications: TuiNotificationSettings,

    /// 在 TUI 中启用 ASCII 动画与闪烁效果。
    pub animations: bool,

    /// 各项 TUI 效果，受动画总开关约束。
    pub tui_effects: codex_config::types::TuiEffects,

    /// 富内容渲染偏好，独立于动画。
    pub tui_rendering: codex_config::types::TuiRendering,

    /// 在 TUI 欢迎界面显示启动提示。
    pub show_tooltips: bool,

    /// 当连接的 app server 是较旧的稳定版本时，在 TUI 中显示提示。
    pub tui_show_server_version_notice: bool,

    /// 生成自动 TUI 回顾。禁用后仍可手动使用 `/recap`。
    pub tui_auto_recap: bool,

    /// 为模型提示持久化的启动可用性新手引导状态。
    pub model_availability_nux: ModelAvailabilityNuxConfig,

    /// 默认让输入框以 Vim 模式（`Normal`）启动。
    pub tui_vim_mode_default: bool,
    pub tui_question_esc_back: bool,

    /// 以原始滚动回看模式启动 TUI，便于复制转录输出。
    pub tui_raw_output_mode: bool,

    /// 启用备用屏幕时，接管全屏转录。
    pub tui_fullscreen_transcript: bool,
    pub tui_collapse_turn_details: bool,

    /// 停靠侧边栏宽度占终端的首选百分比。
    pub tui_sidebar_width_percent: Option<u8>,

    /// 转录滚动的鼠标滚轮速度倍数；默认每个事件滚动一行。
    pub tui_mouse_scroll_speed: Option<f64>,

    /// 覆盖终端对复制转录、页脚与输入框选区的默认行为。
    pub tui_copy_on_select: codex_config::types::CopyOnSelect,

    /// 确认自动复制后，是否取消选中只读的转录或页脚文本。
    pub tui_copy_on_select_clear_selection: bool,

    /// 全屏 TUI 的右键文本粘贴回退行为。
    pub tui_right_click_paste: codex_config::types::RightClickPaste,

    /// 以指定的协作模式（plan/default）启动 TUI。

    /// 控制 TUI 是否使用终端的备用屏幕缓冲区。
    ///
    /// 与 `config.toml` 中的 `tui.alternate_screen` 取值相同。
    /// - `auto`（默认）：使用备用屏幕。
    /// - `always`：始终使用备用屏幕。
    /// - `never`：从不使用备用屏幕（内联模式，保留滚动回看）。
    pub tui_alternate_screen: AltScreenMode,
    /// TUI 状态栏项目标识符的有序列表。
    ///
    /// 未设置时，TUI 默认为：`model-with-reasoning` 与 `current-dir`。
    pub tui_status_line: Option<Vec<String>>,

    /// 本地选择的内置状态项或 MCP 提供方。
    pub tui_status_line_provider: Option<Box<StatusLineSelection>>,

    /// 是否使用当前语法主题的颜色为状态栏项目着色。
    pub tui_status_line_use_colors: bool,

    /// TUI 终端标题项目标识符的有序列表。
    ///
    /// 未设置时，TUI 默认为：`activity` 与 `project`。
    /// `activity` 项在工作时旋转，在被用户阻塞时显示需要操作的提示。
    pub tui_terminal_title: Option<Vec<String>>,

    /// 语法高亮主题覆盖（kebab-case 名称）。
    pub tui_theme: Option<String>,

    /// 终端宠物选择器预选的宠物标识。
    pub tui_pet: Option<String>,

    /// 终端宠物渲染使用的垂直锚点。
    pub tui_pet_anchor: TuiPetAnchor,

    /// 恢复/分叉会话选择器结果的首选布局。
    pub tui_session_picker_view: SessionPickerViewMode,

    /// Agent Command Center 中上次选择的分组方式。
    pub tui_agents_overview_grouping: codex_config::types::AgentsOverviewGrouping,

    /// 恢复或分叉会话时使用的工作目录。
    /// 未设置时，若当前目录与会话目录不同则提示用户。
    pub tui_resume_cwd: Option<ResumeCwdMode>,

    /// 终端缩放重排的调优参数。
    pub terminal_resize_reflow: TerminalResizeReflowConfig,

    /// TUI 的快捷键覆盖。
    ///
    /// 优先级为：
    ///
    /// 1. 上下文表（`tui.keymap.chat`、`tui.keymap.composer` 等）
    /// 2. `tui.keymap.global`
    /// 3. 内置默认值
    pub tui_keymap: TuiKeymap,

    /// 以单个数字（`0` 至 `9`）为键保存的 TUI 输入。
    pub tui_quick_dials: BTreeMap<String, QuickDial>,

    /// 会话中被视为当前工作目录的绝对目录。
    /// 业务逻辑层内所有相对路径都基于该路径解析。
    pub cwd: AbsolutePathBuf,

    /// 会话的绝对运行时工作区根目录。符号化的 `:workspace_roots` 权限条目基于这些根目录展开，
    /// 而配置自身定义的工作区根目录则直接编码在权限配置中。
    pub workspace_roots: Vec<AbsolutePathBuf>,
    /// 运行时工作区根目录是由调用方或旧版配置显式提供，还是默认取自 `cwd`。
    pub workspace_roots_explicit: bool,

    /// CLI 认证凭据的首选存储方式。
    /// file（默认）：使用 Codex 主目录中的文件。
    /// keyring：使用操作系统的钥匙串服务。
    /// auto：钥匙串可用时使用，否则使用文件。
    pub cli_auth_credentials_store_mode: AuthCredentialsStoreMode,

    /// Codex 可访问并调用工具的 MCP 服务器定义。
    pub mcp_servers: Constrained<HashMap<String, McpServerConfig>>,

    /// 所有被允许的 EMA MCP 注册共用的受信任 IdP。
    pub mcp_enterprise_managed_auth: Option<McpEnterpriseManagedAuthConfig>,

    /// 存在时，只有这些 MCP 服务器会省略旧版的 `mcp__` 命名空间前缀。
    pub non_prefixed_mcp_tool_servers: Option<Vec<String>>,

    /// MCP OAuth 凭据的首选存储方式。
    /// keyring：使用操作系统钥匙串服务。
    ///          存入钥匙串的凭据仅 Codex 可读，除非用户通过系统级钥匙串访问显式授权。
    ///          https://github.com/openai/codex/blob/main/codex-rs/rmcp-client/src/oauth.rs#L2
    /// file：CODEX_HOME/.credentials.json
    ///       该文件对 Codex 以及以同一用户身份运行的其他应用可读。
    /// auto（默认）：钥匙串可用则使用，否则使用文件。
    pub mcp_oauth_credentials_store_mode: OAuthCredentialsStoreMode,

    /// MCP OAuth 登录期间本地 HTTP 回调服务器可选的固定端口。
    ///
    /// 未设置时，Codex 会绑定由操作系统选择的临时端口。
    pub mcp_oauth_callback_port: Option<u16>,

    /// MCP OAuth 登录期间可选的重定向 URI。
    ///
    /// 设置后，OAuth 授权请求使用该 URI，而不是本地监听地址。
    /// 本地回调监听器仍绑定到 127.0.0.1（提供 `mcp_oauth_callback_port` 时使用该端口）。
    pub mcp_oauth_callback_url: Option<String>,

    /// 构建初始工具目录时，等待可选 MCP 服务器的时长。
    pub mcp_optional_startup_grace: Duration,

    /// 合并后的提供方映射（内置默认加用户自定义）。
    pub model_providers: HashMap<String, ModelProviderInfo>,

    /// 所有选定环境中项目指令内容的最大总字节数。
    pub project_doc_max_bytes: usize,

    /// 查找项目级文档时额外尝试的文件名。
    pub project_doc_fallback_filenames: Vec<String>,

    /// 在上下文管理器中存储工具/函数输出时应用的 token 预算。
    pub tool_output_token_limit: Option<usize>,

    /// 是否通过 `[agents]` 启用多智能体工具。
    pub agents_enabled: bool,

    /// 用户配置的每个会话派生智能体线程的最大数量。
    pub agent_max_threads: Option<usize>,

    /// 派生调用未选择模型时，子智能体使用的默认模型。
    pub agent_default_subagent_model: Option<String>,

    /// 派生调用未选择推理强度时，子智能体使用的默认推理强度。
    pub agent_default_subagent_reasoning_effort: Option<ReasoningEffort>,

    /// 智能体轮次被中断时，是否记录对模型可见的消息。
    pub agent_interrupt_message_enabled: bool,

    /// V1 智能体线程的最大嵌套深度。V2 忽略该项。
    pub agent_max_depth: i32,

    /// 以角色名为键的用户自定义角色声明。
    pub agent_roles: BTreeMap<String, AgentRoleConfig>,

    /// 目标允许的最大 token 预算，也是新目标的默认预算。
    pub max_goal_token_budget: Option<i64>,

    /// 记忆子系统设置。
    pub memories: MemoriesConfig,

    /// 存放所有 Codex 状态的目录（默认为 `~/.codex`，可通过 `CODEX_HOME` 环境变量覆盖）。
    pub codex_home: AbsolutePathBuf,

    /// 所有 Codex SQLite 数据库共用的已解析配置。
    pub sqlite: codex_state::SqliteConfig,

    /// 日志文件目录（默认为 `$CODEX_HOME/log`）。
    /// 仅当显式配置了 `log_dir` 且没有托管的 `sqlite_home` 要求时，SQLite 日志才使用该目录。
    pub log_dir: PathBuf,

    /// 控制是否以及写入哪些内容到 `~/.codex/history.jsonl` 的设置。
    pub history: History,

    /// 写入同一个原生 rollout 跟踪的所有线程共用的限制。
    pub rollout_trace_limits: TraceCaptureLimits,

    /// 为 true 时，会话不会持久化到磁盘。默认为 `false`。
    pub ephemeral: bool,

    /// 仅当所有读取方（包括回滚版本）都能恢复更新后的工具并在压缩后保留它们时，
    /// 才启用持久化的动态工具更新。
    pub allow_persistent_dynamic_tool_updates: bool,

    /// 线程可选的额外配置字段。
    pub extra_config: Option<ExtraConfig>,

    /// 本次会话中已启用的钩子是否无需持久化的钩子信任即可运行。
    ///
    /// 这是仅运行时的开关，来自调用覆盖而非配置文件。
    pub bypass_hook_trust: bool,

    /// 可选的基于 URI 的文件打开器。设置后，模型输出中对文件的引用会使用指定的 URI 方案生成超链接。
    pub file_opener: UriBasedFileOpener,

    /// 宿主提供的 stdio 服务器的进程内启动目录。
    pub mcp_launch_cwds: Arc<McpLaunchCwds>,

    /// 当前 Codex 可执行文件的路径。不能在配置文件中设置：必须通过 [`ConfigOverrides`] 在代码中设置。
    pub codex_self_exe: Option<PathBuf>,

    /// `codex-linux-sandbox` 可执行文件的路径。使用 [`codex_sandboxing::SandboxType::LinuxSeccomp`]
    /// 时必须设置。注意它不能在配置文件中设置：必须通过 [`ConfigOverrides`] 在代码中设置。
    ///
    /// 调用该程序时，arg0 会被设为 `codex-linux-sandbox`。
    pub codex_linux_sandbox_exe: Option<PathBuf>,

    /// 为仍传入已停用包装器路径的客户端保留的、被忽略的兼容字段。
    pub main_execve_wrapper_exe: Option<PathBuf>,

    /// 为仍传入已打补丁 zsh 路径的客户端保留的、被忽略的兼容字段。
    pub zsh_path: Option<PathBuf>,

    /// 使用 Responses API 发起请求时 `reasoning.effort` 的取值。
    pub model_reasoning_effort: Option<ReasoningEffort>,
    /// TUI 使用的、可选的 Plan 模式专用推理强度覆盖。
    ///
    /// 未设置时，Plan 模式使用内置 Plan 预设的默认值（当前为 `medium`）。
    /// 显式设置（包括 `none`）时会覆盖 Plan 预设。`none` 表示"不推理"（而非"继承全局默认"）。
    pub plan_mode_reasoning_effort: Option<ReasoningEffort>,

    /// 使用 Responses API 发起请求时 `reasoning.summary` 的可选取值。
    /// 未设置时使用模型目录的默认值。
    pub model_reasoning_summary: Option<ReasoningSummary>,

    /// 从 `model_catalog_json` 加载的可选完整模型目录。
    /// 设置后会替换当前进程内置的目录。
    pub model_catalog: Option<ModelsResponse>,

    /// GPT-5 模型的可选详尽度控制（Responses API `text.verbosity`）。
    pub model_verbosity: Option<Verbosity>,

    /// 向 ChatGPT（而非 OpenAI API）发起请求的基础 URL。
    pub chatgpt_base_url: String,

    /// 配置或托管要求是否显式选择了 ChatGPT 基础 URL。
    pub chatgpt_base_url_is_explicit: bool,

    /// Codex 自有客户端是否遵循宿主系统代理设置。
    pub respect_system_proxy: bool,

    /// 转发给宿主自有 apps MCP 服务器的可选产品 SKU。
    pub apps_mcp_product_sku: Option<String>,

    /// 附加到每个 Responses API 请求的、有界且由产品自有的元数据。
    pub responses_api_metadata: BTreeMap<String, String>,

    /// 实时语音使用的、仅限本机的实时音频设备偏好。
    pub realtime_audio: RealtimeAudioConfig,

    /// 实验性 / 请勿使用。仅覆盖实时对话 websocket 传输的基础 URL
    /// （`Op::RealtimeConversation` 的 `/v1/realtime` 连接），不影响常规提供方的 HTTP 请求。
    pub experimental_realtime_ws_base_url: Option<String>,
    /// 实验性 / 请勿使用。仅覆盖 WebRTC 实时通话创建的基础 URL。
    pub experimental_realtime_webrtc_call_base_url: Option<String>,
    /// 实验性 / 请勿使用。选择 `Op::RealtimeConversation` 连接所用的实时 websocket 模型/快照。
    pub experimental_realtime_ws_model: Option<String>,
    /// 实验性 / 请勿使用。实时 websocket 会话选择。
    /// `version` 控制 v1/v2，`type` 控制对话式/转写式。
    pub realtime: RealtimeConfig,
    /// 实验性 / 请勿使用。仅覆盖实时对话 websocket 传输的指令
    /// （`Op::RealtimeConversation` 的 `/ws` session.update 指令），不影响常规提示。
    pub experimental_realtime_ws_backend_prompt: Option<String>,
    /// 实验性 / 请勿使用。替换追加到 websocket 会话指令中、合成的实时启动上下文。
    /// 空字符串会完全禁用启动上下文注入。
    pub experimental_realtime_ws_startup_context: Option<String>,
    /// 实验性 / 请勿使用。替换实时模式激活时插入开发者消息的内置实时启动指令。
    pub experimental_realtime_start_instructions: Option<String>,
    /// 实验性 / 请勿使用。选择线程持久化后端。
    pub experimental_thread_store: ThreadStoreConfig,
    /// 设置后，将 ChatGPT 登录限制在一个或多个工作区标识之内。
    pub forced_chatgpt_workspace_id: Option<Vec<String>>,

    /// 设置后，限制用户可使用的登录机制。
    pub forced_login_method: Option<ForcedLoginMethod>,

    /// 显式或由功能推导出的网页搜索模式。
    pub web_search_mode: Constrained<WebSearchMode>,

    /// 该模式是否来自被接受的显式 `web_search` 设置。
    /// 刷新用户配置层时，它与会话静态模式一起保留。
    pub web_search_mode_was_explicit: bool,

    /// 网页搜索工具启用时的附加参数。
    pub web_search_config: Option<WebSearchConfig>,

    /// 是否注册实验性的 request_user_input 工具。
    pub experimental_request_user_input_enabled: bool,

    /// 是否注册 update_plan 工具。
    pub update_plan_enabled: bool,

    /// 收集并校验工具运行时的策略。
    pub tool_registry: ToolRegistryConfig,

    /// 何时处理模型输出，包括文本与工具调用。
    pub response_process_mode: ResponseProcessMode,

    /// 实验性 code-mode 工具面的配置。
    pub code_mode: CodeModeConfig,

    /// 后台终端输出（`write_stdin`）的最大轮询窗口，单位毫秒。
    /// 默认：`300000`（5 分钟）。
    pub background_terminal_max_timeout: u64,

    /// 未被订阅的 app-server 线程的空闲卸载超时。
    pub thread_unload_delay: Duration,

    /// 仅为兼容保留、用于加载旧版 `ghost_snapshot` 配置的设置。
    pub ghost_snapshot: GhostSnapshotConfig,

    /// 基于任务路径的多智能体工具面的专用设置。
    pub multi_agent_v2: MultiAgentV2Config,

    /// 启用时的上下文窗口 token 预算配置。
    pub token_budget: Option<TokenBudgetConfig>,
    /// 启动激活之前，已配置的 token 预算偏好的运行时快照。
    pub token_budget_startup_config: Option<TokenBudgetStartupConfig>,
    /// 根线程及其子智能体共享的 token 预算。
    pub rollout_budget: Option<RolloutBudgetConfig>,
    /// 启用时的当前时间提醒与时钟工具配置。
    pub current_time_reminder: Option<CurrentTimeReminderConfig>,
    /// 睡眠工具的功能开关启用后，其选择方式。
    pub sleep_tool_mode: SleepToolMode,
    /// 启用运行时智能体实例时使用的认证模式。
    pub runtime_auth_mode: RuntimeAuthMode,

    /// 集中管理的功能开关；功能门控的唯一事实来源。
    pub features: ManagedFeatures,

    /// 在检查网络限制与原生可用性之后得出的本地 rollout 偏好。
    pub prefer_mxc: bool,

    /// 保留在显式配置覆盖之下的宿主功能默认值。
    pub runtime_feature_defaults: BTreeMap<Feature, bool>,

    /// 为 `true` 时，抑制关于不稳定（开发中）功能的警告。
    pub suppress_unstable_features_warning: bool,

    /// 当前生效的项目配置，通过检查 cwd 是
    /// (1) git 仓库的一部分，(2) git 工作树，还是 (3) 仅使用 cwd 来解析。
    pub active_project: ProjectConfig,

    /// 向用户展示的各类通知集合。
    pub notices: Notice,

    /// 为 `true` 时，启动时检查 Codex 更新并显示更新提示。
    /// 仅当 Codex 更新由集中管理时才设为 `false`。
    /// 默认为 `true`。
    pub check_for_update_on_startup: bool,

    /// 为 true 时，完全禁用对键入输入的粘贴突发检测。
    /// 所有字符按接收顺序插入，快速按键突发不会被缓冲或替换为占位符。
    pub disable_paste_burst: bool,

    /// 为 `false` 时，禁用本机上所有 Codex 产品界面的 OpenAI 分析。
    /// 自定义 OTLP 指标导出器由 `otel.metrics_exporter` 控制。
    /// 有意保留为 Optional，因为默认值可能取决于客户端。
    pub analytics_enabled: Option<bool>,

    /// 为 `false` 时，禁用反馈上传与后台 Guardian 评审留存。显式的本地导出仍然可用。
    /// 默认为 `true`。
    pub feedback_enabled: bool,

    /// 为工具建议配置的可发现工具。
    pub tool_suggest: ToolSuggestConfig,

    /// OTEL 配置（导出器类型、端点、请求头等）。
    pub otel: codex_config::types::OtelConfig,
}

/// 工具注册表配置。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ToolRegistryConfig {
    /// 多个工具的有效名称相同时，使该轮失败。
    pub error_on_tool_collisions: bool,
    /// 在每轮请求元数据中包含权威的工具信息。
    pub turn_metadata_includes_tool_info: bool,
}

const DEFAULT_CODE_MODE_EXEC_YIELD_TIME_MS: u64 = 30_000;

/// code-mode 工具面的配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CodeModeConfig {
    pub default_exec_yield_time_ms: u64,
    /// 在每个 code-mode 单元的响应中显示处理器耗时、code-mode 宿主耗时以及框架开销。
    /// 实验性：该选项及响应格式可能变更或被移除。
    pub experimental_show_cell_overhead: bool,
    pub tool_input_schema_max_bytes: Option<usize>,
    pub excluded_tool_namespaces: Vec<String>,
    pub direct_only_tool_namespaces: Vec<String>,
    /// 独立宿主不可用时，让 code mode 保持失败即关闭。
    pub disable_in_process_fallback: bool,
    pub heartbeat_interval_s: u32,
}

impl Default for CodeModeConfig {
    fn default() -> Self {
        Self {
            default_exec_yield_time_ms: DEFAULT_CODE_MODE_EXEC_YIELD_TIME_MS,
            experimental_show_cell_overhead: false,
            tool_input_schema_max_bytes: None,
            excluded_tool_namespaces: Vec::new(),
            direct_only_tool_namespaces: Vec::new(),
            disable_in_process_fallback: false,
            heartbeat_interval_s: 0,
        }
    }
}

const TOKEN_BUDGET_REMINDER_MESSAGE_TEMPLATE_MAX_BYTES: usize = 2000;
const TOKEN_BUDGET_GUIDANCE_MESSAGE_MAX_BYTES: usize = 2000;
const AUTO_COMPACT_FALLBACK_PROMPT_MAX_BYTES: usize = 2000;

/// 上下文窗口 token 预算配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TokenBudgetConfig {
    pub use_history_notes_extension: bool,
    pub context_window_as_tool_output: bool,
    pub reminder_threshold_tokens: Option<i64>,
    pub reminder_message_template: String,
    pub guidance_message: Option<String>,
    pub auto_compact_fallback_prompt: Option<String>,
    pub auto_compact_fallback_buffer_tokens: Option<i64>,
}

impl TokenBudgetConfig {
    /// 校验 token 预算配置的各项取值是否合法。
    pub(crate) fn validate(&self) -> std::io::Result<()> {
        if self
            .reminder_threshold_tokens
            .is_some_and(|tokens| tokens <= 0)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "features.token_budget.reminder_threshold_tokens must be positive",
            ));
        }

        if self.reminder_message_template.trim().is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "features.token_budget.reminder_message_template must not be empty",
            ));
        }
        if self.reminder_message_template.len() > TOKEN_BUDGET_REMINDER_MESSAGE_TEMPLATE_MAX_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "features.token_budget.reminder_message_template must not exceed {TOKEN_BUDGET_REMINDER_MESSAGE_TEMPLATE_MAX_BYTES} bytes"
                ),
            ));
        }

        if self
            .guidance_message
            .as_ref()
            .is_some_and(|message| message.len() > TOKEN_BUDGET_GUIDANCE_MESSAGE_MAX_BYTES)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "features.token_budget.guidance_message must not exceed {TOKEN_BUDGET_GUIDANCE_MESSAGE_MAX_BYTES} bytes"
                ),
            ));
        }

        if self
            .auto_compact_fallback_prompt
            .as_ref()
            .is_some_and(|prompt| prompt.len() > AUTO_COMPACT_FALLBACK_PROMPT_MAX_BYTES)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "features.token_budget.auto_compact_fallback_prompt must not exceed {AUTO_COMPACT_FALLBACK_PROMPT_MAX_BYTES} bytes"
                ),
            ));
        }
        if self.auto_compact_fallback_prompt.is_some()
            && self.auto_compact_fallback_buffer_tokens.is_none()
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "features.token_budget.auto_compact_fallback_buffer_tokens is required when auto_compact_fallback_prompt is set",
            ));
        }
        if self
            .auto_compact_fallback_buffer_tokens
            .is_some_and(|tokens| tokens <= 0)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "features.token_budget.auto_compact_fallback_buffer_tokens must be positive",
            ));
        }

        Ok(())
    }

    /// 返回回退缓冲 token 数；未设置回退提示时为 0。
    pub(crate) fn fallback_buffer_tokens(&self) -> i64 {
        if self.auto_compact_fallback_prompt.is_some() {
            self.auto_compact_fallback_buffer_tokens.unwrap_or(0)
        } else {
            0
        }
    }
}

impl Default for TokenBudgetConfig {
    fn default() -> Self {
        Self {
            use_history_notes_extension: false,
            context_window_as_tool_output: false,
            reminder_threshold_tokens: None,
            reminder_message_template: ResolvedModelMessages::bundled()
                .token_budget_reminder_template()
                .to_owned(),
            guidance_message: None,
            auto_compact_fallback_prompt: None,
            auto_compact_fallback_buffer_tokens: None,
        }
    }
}

/// rollout 预算配置。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RolloutBudgetConfig {
    pub enforce_limit: bool,
    /// 为正且有限的额度，包括小数形式的不透明单位。
    pub limit_budget: f64,
    pub reminder_at_context_start: bool,
    pub reminder_at_remaining_tokens: Vec<i64>,
    pub sampling_token_weight: f64,
    pub prefill_token_weight: f64,
}

/// 当实际的小数余额小于或等于整数阈值时，即视为达到该阈值。
/// 这里对余额向上取整，而不是把阈值转为 `f64`：大于 2^53 的 `i64` 阈值仍然精确，
/// 且所有阈值都能放入 `i128`。
pub(crate) fn rollout_budget_threshold_reached(remaining_units: f64, threshold: i64) -> bool {
    remaining_units.ceil() as i128 <= i128::from(threshold)
}

/// 当前时间提醒配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CurrentTimeReminderConfig {
    pub reminder_interval_seconds: u64,
    pub clock_source: CurrentTimeSource,
    pub delivery_mode: CurrentTimeReminderDeliveryMode,
    /// 是否暴露可被输入打断的 `clock.sleep` 工具。
    pub sleep_tool: bool,
}

impl Default for CurrentTimeReminderConfig {
    fn default() -> Self {
        Self {
            reminder_interval_seconds: 1,
            clock_source: CurrentTimeSource::System,
            delivery_mode: CurrentTimeReminderDeliveryMode::AnyInference,
            sleep_tool: false,
        }
    }
}

/// 多智能体 V2 配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MultiAgentV2Config {
    pub max_concurrent_threads_per_session: usize,
    pub min_wait_timeout_ms: i64,
    pub max_wait_timeout_ms: i64,
    pub default_wait_timeout_ms: i64,
    pub usage_hint_text: Option<String>,
    pub root_agent_usage_hint_text: Option<String>,
    pub subagent_usage_hint_text: Option<String>,
    pub subagent_developer_instructions: Option<String>,
    pub preserve_fork_prefix: bool,
    pub multi_agent_mode_hint_text: Option<String>,
    pub tool_namespace: Option<String>,
    pub hide_spawn_agent_metadata: bool,
    pub expose_spawn_agent_model_overrides: bool,
    pub expose_spawn_agent_service_tier: bool,
    pub wait_agent_enabled: bool,
    pub interrupt_at_item_boundary: bool,
    pub disable_native_tools: bool,
    pub disable_direct_message: bool,
    pub message_board_in_memory: bool,
    pub message_board_remote: Option<codex_features::RemoteMessageBoardConfigToml>,
    pub non_code_mode_only: bool,
}

impl MultiAgentV2Config {
    /// 基于给定的最大并发数生成其余字段取默认值的配置。
    fn defaults_for_max_concurrency(max_concurrent_threads_per_session: usize) -> Self {
        Self {
            max_concurrent_threads_per_session,
            min_wait_timeout_ms: DEFAULT_MULTI_AGENT_V2_MIN_WAIT_TIMEOUT_MS,
            max_wait_timeout_ms: DEFAULT_MULTI_AGENT_V2_MAX_WAIT_TIMEOUT_MS,
            default_wait_timeout_ms: DEFAULT_MULTI_AGENT_V2_DEFAULT_WAIT_TIMEOUT_MS,
            usage_hint_text: None,
            root_agent_usage_hint_text: None,
            subagent_usage_hint_text: None,
            subagent_developer_instructions: None,
            preserve_fork_prefix: true,
            multi_agent_mode_hint_text: None,
            tool_namespace: Some(DEFAULT_MULTI_AGENT_V2_TOOL_NAMESPACE.to_string()),
            hide_spawn_agent_metadata: true,
            expose_spawn_agent_model_overrides: true,
            expose_spawn_agent_service_tier: false,
            wait_agent_enabled: true,
            interrupt_at_item_boundary: false,
            disable_native_tools: false,
            disable_direct_message: false,
            message_board_in_memory: false,
            message_board_remote: None,
            non_code_mode_only: true,
        }
    }
}

impl Default for MultiAgentV2Config {
    fn default() -> Self {
        Self::defaults_for_max_concurrency(
            DEFAULT_MULTI_AGENT_V2_MAX_CONCURRENT_THREADS_PER_SESSION,
        )
    }
}

/// 终端缩放重排时保留的最大行数策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TerminalResizeReflowMaxRows {
    /// 使用运行时终端检测器选择与滚动回看相当的上限。
    #[default]
    Auto,
    /// 缩放重排时保留所有已渲染的转录行。
    Disabled,
    /// 缩放重排时最多保留这么多已渲染的转录行。
    Limit(usize),
}

/// 终端缩放重排配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TerminalResizeReflowConfig {
    pub max_rows: TerminalResizeReflowMaxRows,
}

impl From<&Config> for ImageGenerationSettings {
    fn from(config: &Config) -> Self {
        Self {
            provider: config.model_provider.clone(),
            http_client_factory: config.http_client_factory(),
            gif_enabled: config.features.image_generation_animation_enabled(),
            deferred: config.features.defer_image_generation_enabled()
                && !config
                    .code_mode
                    .excluded_tool_namespaces
                    .iter()
                    .any(|namespace| namespace == Self::NAMESPACE),
        }
    }
}

impl AuthManagerConfig for Config {
    fn codex_home(&self) -> PathBuf {
        self.codex_home.to_path_buf()
    }

    fn cli_auth_credentials_store_mode(&self) -> AuthCredentialsStoreMode {
        self.cli_auth_credentials_store_mode
    }

    fn auth_keyring_backend_kind(&self) -> AuthKeyringBackendKind {
        Config::auth_keyring_backend_kind(self)
    }

    fn forced_login_method(&self) -> Option<ForcedLoginMethod> {
        self.forced_login_method
    }

    fn forced_chatgpt_workspace_id(&self) -> Option<Vec<String>> {
        self.forced_chatgpt_workspace_id.clone()
    }

    fn managed_auth_policy(&self) -> ManagedAuthPolicy {
        self.config_layer_stack.requirements().managed_auth_policy()
    }

    fn chatgpt_base_url(&self) -> String {
        self.chatgpt_base_url.clone()
    }

    fn auth_route_config(&self) -> AuthRouteConfig {
        Config::auth_route_config(self)
    }
}

/// [`Config`] 的构建器，用于组合配置目录、CLI 覆盖、加载器覆盖等输入。
#[derive(Clone, Default)]
pub struct ConfigBuilder {
    codex_home: Option<PathBuf>,
    cli_overrides: Option<Vec<(String, TomlValue)>>,
    harness_overrides: Option<ConfigOverrides>,
    loader_overrides: Option<LoaderOverrides>,
    strict_config: bool,
    cloud_config_bundle: CloudConfigBundleLoader,
    thread_config_loader: Option<Arc<dyn ThreadConfigLoader>>,
    fallback_cwd: Option<PathBuf>,
    without_project_context: bool,
}

impl ConfigBuilder {
    /// 设置 Codex 主目录。
    pub fn codex_home(mut self, codex_home: PathBuf) -> Self {
        self.codex_home = Some(codex_home);
        self
    }

    /// 设置 CLI 覆盖项。
    pub fn cli_overrides(mut self, cli_overrides: Vec<(String, TomlValue)>) -> Self {
        self.cli_overrides = Some(cli_overrides);
        self
    }

    /// 设置框架层覆盖项。
    pub fn harness_overrides(mut self, harness_overrides: ConfigOverrides) -> Self {
        self.harness_overrides = Some(harness_overrides);
        self
    }

    /// 设置加载器覆盖项。
    pub fn loader_overrides(mut self, loader_overrides: LoaderOverrides) -> Self {
        self.loader_overrides = Some(loader_overrides);
        self
    }

    /// 设置是否启用严格配置模式。
    pub fn strict_config(mut self, strict_config: bool) -> Self {
        self.strict_config = strict_config;
        self
    }

    /// 设置云端配置包加载器。
    pub fn cloud_config_bundle(mut self, cloud_config_bundle: CloudConfigBundleLoader) -> Self {
        self.cloud_config_bundle = cloud_config_bundle;
        self
    }

    /// 设置线程配置加载器。
    pub fn thread_config_loader(
        mut self,
        thread_config_loader: Arc<dyn ThreadConfigLoader>,
    ) -> Self {
        self.thread_config_loader = Some(thread_config_loader);
        self
    }

    /// 设置回退的工作目录。
    pub fn fallback_cwd(mut self, fallback_cwd: Option<PathBuf>) -> Self {
        self.fallback_cwd = fallback_cwd;
        self
    }

    /// 生成 `Config.cwd`，但不将其作为配置层的上下文。
    pub fn without_project_context(mut self) -> Self {
        self.without_project_context = true;
        self
    }

    /// 构建配置。
    pub async fn build(self) -> std::io::Result<Config> {
        // 避免庞大的配置加载 future 占用较小的运行时线程栈；
        // 普通配置加载也不额外增加异步栈帧。
        Box::pin(self.build_inner(|_, _, _| Ok(()))).await
    }

    /// 在选择或初始化提供方之前，校验将被实际生成的同一份已加载配置。
    /// 校验过程不能改变已加载的配置。
    pub async fn build_with_validation(
        self,
        validate: impl FnOnce(&ConfigToml, &ConfigOverrides, &ConfigLayerStack) -> std::io::Result<()>,
    ) -> std::io::Result<Config> {
        Box::pin(self.build_inner(validate)).await
    }

    /// 构建的内部实现：加载配置层、校验并生成最终配置。
    async fn build_inner(
        self,
        validate: impl FnOnce(&ConfigToml, &ConfigOverrides, &ConfigLayerStack) -> std::io::Result<()>,
    ) -> std::io::Result<Config> {
        let Self {
            codex_home,
            cli_overrides,
            harness_overrides,
            loader_overrides,
            strict_config,
            cloud_config_bundle,
            thread_config_loader,
            fallback_cwd,
            without_project_context,
        } = self;
        let codex_home = match codex_home {
            Some(codex_home) => AbsolutePathBuf::from_absolute_path(codex_home)?,
            None => find_codex_home()?,
        };
        let cli_overrides = cli_overrides.unwrap_or_default();
        let mut harness_overrides = harness_overrides.unwrap_or_default();
        let loader_overrides = loader_overrides.unwrap_or_default();
        let cwd_override = harness_overrides
            .cwd
            .as_deref()
            .or(fallback_cwd.as_deref())
            .or(loader_overrides.default_cwd.as_deref());
        let cwd = match cwd_override {
            Some(path) => AbsolutePathBuf::relative_to_current_dir(path)?,
            None => AbsolutePathBuf::current_dir()?,
        };
        harness_overrides.cwd = Some(cwd.to_path_buf());
        let config_layer_stack = load_config_layers_state(
            LOCAL_FS.as_ref(),
            &codex_home,
            (!without_project_context).then_some(cwd),
            &cli_overrides,
            ConfigLoadOptions {
                loader_overrides,
                strict_config,
                cloud_config_bundle,
            },
            thread_config_loader
                .as_deref()
                .unwrap_or(&codex_config::NoopThreadConfigLoader),
        )
        .await?;
        let config_toml = config_toml_from_layers(&config_layer_stack).await?;
        validate(&config_toml, &harness_overrides, &config_layer_stack)?;
        Config::load_config_with_layer_stack(
            LOCAL_FS.as_ref(),
            config_toml,
            harness_overrides,
            codex_home,
            config_layer_stack,
        )
        .await
    }

    /// 测试专用：构建不含托管配置的构建器。
    #[cfg(test)]
    pub(crate) fn without_managed_config_for_tests() -> Self {
        Self::default().loader_overrides(LoaderOverrides::without_managed_config_for_tests())
    }
}

/// 将各配置层合并后的有效配置反序列化为 `ConfigToml`，失败时尽量定位到具体出错的配置层。
async fn config_toml_from_layers(layers: &ConfigLayerStack) -> std::io::Result<ConfigToml> {
    // 加载器会在反序列化之前，相对于各层的文件解析路径。
    match ConfigToml::try_from(layers.effective_config()) {
        Ok(config_toml) => Ok(config_toml),
        Err(err) => {
            if let Some(config_error) = codex_config::first_layer_config_error(layers).await {
                return Err(codex_config::io_error_from_config_error(
                    std::io::ErrorKind::InvalidData,
                    config_error,
                    Some(err),
                ));
            }
            Err(std::io::Error::new(std::io::ErrorKind::InvalidData, err))
        }
    }
}

impl Config {
    /// 生成线程持久化所需的元数据。
    pub(crate) fn thread_persistence_metadata(
        &self,
    ) -> codex_thread_store::ThreadPersistenceMetadata {
        use codex_protocol::protocol::ThreadMemoryMode;
        codex_thread_store::ThreadPersistenceMetadata {
            cwd: Some(self.cwd.to_path_buf()),
            model_provider: self.model_provider_id.clone(),
            memory_mode: if self.memories.generate_memories {
                ThreadMemoryMode::Enabled
            } else {
                ThreadMemoryMode::Disabled
            },
        }
    }

    /// 宿主选定的 Guardian 提供方无法复用 actor 的不透明检查点。
    pub(crate) fn guardian_reuses_parent_compaction(&self) -> bool {
        self.guardian_model_provider.is_none()
            && self
                .features
                .enabled(Feature::GuardianReuseParentCompaction)
    }

    /// 捕获存储与同步准备使用同一个会话静态的 rollout 选择。
    pub(crate) fn guardian_context_budgeting(&self) -> codex_guardian_context::ContextBudgeting {
        if self.guardian_sync_elastic_budget.is_some() {
            codex_guardian_context::ContextBudgeting::Elastic
        } else {
            codex_guardian_context::ContextBudgeting::Fixed
        }
    }

    /// 根据 Sync Elastic 保留指令条目的预算，解析记录器的限制。
    pub(crate) fn guardian_retention_policy(
        &self,
    ) -> Option<codex_protocol::protocol::GuardianRetentionPolicy> {
        let entry_tokens = self
            .guardian_sync_elastic_budget
            .as_ref()?
            .section_limits(codex_guardian_context::ElasticSection::RetainedUserInstructions)
            .max_section_entry_tokens();
        let record_bytes = codex_utils_output_truncation::approx_bytes_for_tokens(entry_tokens);
        Some(codex_protocol::protocol::GuardianRetentionPolicy {
            assistant_record_bytes: Some(record_bytes),
            user_record_bytes: Some(record_bytes),
        })
    }

    /// 获取 SQLite 配置。
    pub fn sqlite_config(&self) -> &codex_state::SqliteConfig {
        &self.sqlite
    }

    /// 当配置或托管要求显式设置了 `log_dir` 时，返回该目录。
    pub fn configured_log_dir(&self) -> Option<&Path> {
        let configured = self
            .config_layer_stack
            .effective_config()
            .as_table()
            .is_some_and(|table| table.contains_key("log_dir"))
            || self
                .config_layer_stack
                .requirements_toml()
                .log_dir
                .is_some();
        configured.then_some(self.log_dir.as_path())
    }

    /// 解析已配置的、评审者目录中的或内置的 Guardian 策略。
    pub fn resolve_guardian_policy<'a>(
        &'a self,
        model_messages: ResolvedModelMessages<'a>,
    ) -> &'a str {
        let configured_policy = if self.guardian_model_provider.is_some() {
            self.managed_guardian_policy()
        } else {
            self.guardian_policy_config.as_deref()
        };
        configured_policy.unwrap_or(model_messages.auto_review().policy)
    }

    /// 返回托管要求中去除首尾空白后的非空 Guardian 策略。
    pub(crate) fn managed_guardian_policy(&self) -> Option<&str> {
        self.config_layer_stack
            .requirements_toml()
            .guardian_policy_config
            .as_deref()
            .map(str::trim)
            .filter(|policy| !policy.is_empty())
    }

    /// 原生 Guardian 智能体历史要求被评审线程使用 OpenAI 提供方。
    pub fn guardian_native_multi_agent_history_enabled(&self) -> bool {
        self.model_provider_id == OPENAI_PROVIDER_ID
            && self
                .features
                .enabled(Feature::GuardianNativeMultiAgentHistory)
    }

    /// 被评审线程与评审者都必须支持加密的智能体历史。
    pub fn guardian_quotes_subagent_replies(&self, reviewer_provider_id: &str) -> bool {
        self.guardian_native_multi_agent_history_enabled()
            && reviewer_provider_id == OPENAI_PROVIDER_ID
    }

    /// 由功能开关与 `agents_enabled` 推导出的多智能体版本覆盖。
    pub(crate) fn multi_agent_version_override(&self) -> Option<MultiAgentVersion> {
        if self.features.enabled(Feature::MultiAgentV2) {
            Some(MultiAgentVersion::V2)
        } else if !self.agents_enabled {
            Some(MultiAgentVersion::Disabled)
        } else {
            None
        }
    }

    /// 仅根据功能开关推导多智能体版本。
    pub(crate) fn multi_agent_version_from_features(&self) -> MultiAgentVersion {
        self.multi_agent_version_override().unwrap_or_else(|| {
            if self.features.enabled(Feature::Collab) {
                MultiAgentVersion::V1
            } else {
                MultiAgentVersion::Disabled
            }
        })
    }

    /// 结合模型自身的多智能体版本，推导最终采用的版本。
    pub(crate) fn multi_agent_version_for_model(
        &self,
        model_multi_agent_version: Option<MultiAgentVersion>,
    ) -> MultiAgentVersion {
        self.multi_agent_version_override()
            .or(model_multi_agent_version)
            .unwrap_or_else(|| self.multi_agent_version_from_features())
    }

    /// 根据多智能体版本计算有效的智能体线程数上限。
    pub(crate) fn effective_agent_max_threads(
        &self,
        multi_agent_version: MultiAgentVersion,
    ) -> Option<usize> {
        match multi_agent_version {
            MultiAgentVersion::V2 => Some(
                self.multi_agent_v2
                    .max_concurrent_threads_per_session
                    .saturating_sub(1),
            ),
            MultiAgentVersion::Disabled | MultiAgentVersion::V1 => {
                self.agent_max_threads.or(DEFAULT_AGENT_MAX_THREADS)
            }
        }
    }

    /// 合并运行时根目录与配置根目录，且不在当前宿主上解释它们。
    pub fn effective_workspace_roots(&self) -> Vec<PathUri> {
        let mut workspace_roots = self
            .workspace_roots
            .iter()
            .map(PathUri::from_abs_path)
            .collect::<Vec<_>>();
        workspace_roots.extend(
            self.permissions
                .profile_workspace_roots()
                .iter()
                .map(|root| root.as_uri().clone()),
        );
        // 即使 Windows 路径比较会折叠大小写，也要保留拼写上的变化。
        let mut seen = HashSet::new();
        workspace_roots.retain(|root| seen.insert(root.to_string()));
        workspace_roots
    }

    /// 转换为模型管理器配置。
    pub fn to_models_manager_config(&self) -> ModelsManagerConfig {
        ModelsManagerConfig {
            model_context_window: self.model_context_window,
            model_auto_compact_token_limit: self.model_auto_compact_token_limit,
            tool_output_token_limit: self.tool_output_token_limit,
            base_instructions: self.base_instructions.clone().filter(|_| {
                !matches!(
                    self.base_instructions_provenance,
                    Some(BaseInstructionsProvenance::Model { .. })
                )
            }),
            personality: self.personality,
            model_catalog: self.model_catalog.clone(),
        }
    }

    /// 返回可根据请求的认证快照解析默认值的后端路由。
    pub fn chatgpt_backend_url(&self) -> ChatgptBaseUrl {
        if !self.chatgpt_base_url_is_explicit && self.chatgpt_base_url == DEFAULT_CHATGPT_BASE_URL {
            ChatgptBaseUrl::Default
        } else {
            ChatgptBaseUrl::Configured(self.chatgpt_base_url.clone())
        }
    }

    /// 返回根据有效功能配置解析出的认证路由。
    pub fn auth_route_config(&self) -> AuthRouteConfig {
        self.application_auth_route_config
            .clone()
            .unwrap_or_else(|| {
                AuthRouteConfig::from_http_client_factory(
                    self.http_client_factory()
                        .with_network_policy(self.application_network_policy.clone()),
                )
            })
    }

    /// 创建根据有效功能配置解析出的 HTTP 客户端工厂。
    pub fn http_client_factory(&self) -> HttpClientFactory {
        self.http_client_factory_for_provider(&self.model_provider)
    }

    /// 应用线程的网络设置以及所选提供方的请求头策略。
    pub(crate) fn http_client_factory_for_provider(
        &self,
        provider: &ModelProviderInfo,
    ) -> HttpClientFactory {
        let outbound_proxy_policy = if self.respect_system_proxy {
            OutboundProxyPolicy::RespectSystemProxy
        } else {
            OutboundProxyPolicy::ReqwestDefault
        };
        let mut factory = HttpClientFactory::new(outbound_proxy_policy)
            .with_network_policy(self.application_network_policy.clone());
        if provider
            .gateway_oauth
            .as_ref()
            .is_some_and(GatewayOAuthConfig::uses_credential_export)
        {
            factory = factory.with_sensitive_header_protection();
        }
        if !self.respect_system_proxy && self.features.enabled(Feature::SystemProxyFallback) {
            factory = factory.with_system_proxy_fallback();
        }
        if self.features.enabled(Feature::Psp) {
            factory.with_chatgpt_cookies([HeaderValue::from_static("oai-chat-psp=true")])
        } else {
            factory
        }
    }

    /// 根据有效配置构建插件管理器的输入。
    pub fn plugins_config_input(&self) -> PluginsConfigInput {
        PluginsConfigInput::new(
            self.config_layer_stack.clone(),
            self.plugins.clone(),
            self.model_provider_id.clone(),
            self.features.enabled(Feature::Plugins),
            self.features.enabled(Feature::RemotePlugin),
            self.chatgpt_base_url.clone(),
            self.http_client_factory(),
            self.apps_mcp_product_sku.clone(),
        )
        .with_plugin_recommendations_enabled(self.features.plugin_recommendations_enabled())
        .with_runtime_auth_mode(
            (self.features.enabled(Feature::RuntimeAgentInstances)
                && codex_runtime_agent_instance::is_openai_api_url(&self.chatgpt_base_url))
            .then_some(self.runtime_auth_mode),
        )
    }

    /// 对某个插件提供的 MCP 服务器应用托管的 MCP 要求。
    pub fn apply_plugin_mcp_server_requirements(
        &self,
        plugin_id: &str,
        mcp_servers: &mut HashMap<String, McpServerConfig>,
    ) {
        filter_plugin_mcp_servers_by_requirements(
            plugin_id,
            mcp_servers,
            self.config_layer_stack.requirements().plugins.as_ref(),
        );
        let empty_mcp_allowlist = self
            .config_layer_stack
            .requirements()
            .mcp_servers
            .as_ref()
            .filter(|requirements| requirements.value.is_empty());
        filter_mcp_servers_by_requirements(mcp_servers, empty_mcp_allowlist);
    }

    /// 转换为 MCP 配置（不含额外的插件注册）。
    pub async fn to_mcp_config(
        &self,
        plugins_manager: &codex_core_plugins::PluginsManager,
    ) -> McpConfig {
        self.to_mcp_config_with_plugin_registrations(
            plugins_manager,
            std::iter::empty::<McpServerRegistration>(),
        )
        .await
    }

    /// 转换为 MCP 配置，并附带额外的插件注册。
    pub(crate) async fn to_mcp_config_with_plugin_registrations(
        &self,
        plugins_manager: &codex_core_plugins::PluginsManager,
        additional_plugin_registrations: impl IntoIterator<Item = McpServerRegistration>,
    ) -> McpConfig {
        let plugins_input = self.plugins_config_input();
        let loaded_plugins = plugins_manager.plugins_for_config(&plugins_input).await;
        self.to_mcp_config_with_loaded_plugins(&loaded_plugins, additional_plugin_registrations)
    }

    /// 基于已加载的插件构建 MCP 配置，汇总插件与配置中的 MCP 服务器目录。
    pub(crate) fn to_mcp_config_with_loaded_plugins(
        &self,
        loaded_plugins: &PluginLoadOutcome,
        additional_plugin_registrations: impl IntoIterator<Item = McpServerRegistration>,
    ) -> McpConfig {
        let mut catalog = ResolvedMcpCatalog::builder();
        catalog.set_exposure(if self.features.enabled(Feature::MultiEnvironmentMcp) {
            codex_mcp::McpServerExposure::EnvironmentQualified
        } else {
            codex_mcp::McpServerExposure::Legacy
        });
        if self.features.enabled(Feature::UseXaa)
            && let Some(auth) = &self.mcp_enterprise_managed_auth
        {
            catalog.enable_ema(auth.idp.clone());
        }
        let use_launch_cwds = self.features.enabled(Feature::McpSharedReplCwd)
            && self.features.enabled(Feature::McpConnectionSharing);
        for (plugin_order, plugin) in loaded_plugins
            .plugins()
            .iter()
            .filter(|plugin| plugin.is_active())
            .enumerate()
        {
            let mut plugin_mcp_servers = plugin.mcp_servers.clone();
            self.apply_plugin_mcp_server_requirements(&plugin.config_name, &mut plugin_mcp_servers);
            let attribution = if plugin.is_agent_plugin() {
                McpPluginAttribution::agent_plugin(
                    plugin.config_name.clone(),
                    plugin.display_name().to_string(),
                )
            } else {
                McpPluginAttribution::new(
                    plugin.config_name.clone(),
                    plugin.display_name().to_string(),
                )
            }
            .with_host_root(PathUri::from_abs_path(&plugin.root));
            let launch_cwds = self.mcp_launch_cwds.plugins.get(&plugin.config_name);
            for (name, mut plugin_server) in plugin_mcp_servers {
                if use_launch_cwds
                    && let Some(path) = launch_cwds.and_then(|cwds| cwds.get(&name))
                    && plugin_server.is_local_environment()
                    && !plugin.is_agent_plugin()
                    && let McpServerTransportConfig::Stdio { cwd, .. } =
                        &mut plugin_server.transport
                {
                    *cwd = Some(LegacyAppPathString::from_abs_path(path));
                }
                let registration = McpServerRegistration::from_plugin(
                    name,
                    attribution.clone(),
                    plugin_order,
                    plugin_server,
                );
                catalog.register(registration);
            }
        }
        for registration in additional_plugin_registrations {
            catalog.register(registration);
        }
        for (name, server) in self.mcp_servers.get() {
            let mut server = server.clone();
            if use_launch_cwds
                && let Some((executable, path)) = self.mcp_launch_cwds.configured.get(name)
                && server.is_local_environment()
                && let McpServerTransportConfig::Stdio { command, cwd, .. } = &mut server.transport
                && command == executable
                && cwd.is_none()
            {
                *cwd = Some(LegacyAppPathString::from_abs_path(path));
            }
            catalog.register(McpServerRegistration::from_config(name.clone(), server));
        }

        McpConfig {
            executor_discovery_v2: None,
            client: McpClientConfig {
                chatgpt_base_url: self.chatgpt_base_url.clone(),
                requires_read_only_mcp_tools: false,
                protocol_mode: self.mcp_protocol_mode(),
                discover_local_stdio: self.features.enabled(Feature::McpConnectionSharing),
                mcp_tool_list_changed: self.features.enabled(Feature::McpToolListChanged),
                client_elicitation_capability: if self.features.enabled(Feature::AuthElicitation) {
                    ElicitationCapability::new()
                        .with_form(FormElicitationCapability::new())
                        .with_url(UrlElicitationCapability::new())
                } else {
                    // https://modelcontextprotocol.io/specification/2025-06-18/client/elicitation#capabilities
                    // 指出这里应为空对象。
                    ElicitationCapability::default()
                },
            },
            apps_mcp_product_sku: self.apps_mcp_product_sku.clone(),
            codex_home: self.codex_home.to_path_buf(),
            mcp_enterprise_managed_auth: self.mcp_enterprise_managed_auth.clone(),
            ema_state: Default::default(),
            mcp_ema_cancellation: self.config_layer_stack.mcp_ema_cancellation().clone(),
            xaa_enabled: self.features.enabled(Feature::UseXaa)
                && self.mcp_enterprise_managed_auth.is_some(),
            mcp_oauth_credentials_store_mode: self.mcp_oauth_credentials_store_mode,
            oauth_refresh_mode: if self.features.enabled(Feature::McpOAuthRefreshCoordination) {
                McpOAuthRefreshMode::Coordinated
            } else {
                McpOAuthRefreshMode::Legacy
            },
            auth_keyring_backend_kind: self.auth_keyring_backend_kind(),
            mcp_oauth_callback_port: self.mcp_oauth_callback_port,
            mcp_oauth_callback_url: self.mcp_oauth_callback_url.clone(),
            optional_mcp_startup_grace: self.mcp_optional_startup_grace,
            skill_mcp_dependency_install_enabled: self
                .features
                .enabled(Feature::SkillMcpDependencyInstall),
            approval_policy: self.permissions.approval_policy.clone(),
            permission_profile: self.permissions.permission_profile().clone(),
            host_cwd: self.cwd.clone(),
            config_layer_stack: self.config_layer_stack.clone(),
            plugins: self.plugins.clone(),
            approvals_reviewer: self.approvals_reviewer,
            environment_cwds: HashMap::new(),
            environment_use_mxc: HashMap::new(),
            server_permissions: HashMap::new(),
            codex_self_exe: self.codex_self_exe.clone(),
            codex_linux_sandbox_exe: self.codex_linux_sandbox_exe.clone(),
            use_legacy_landlock: self.features.use_legacy_landlock(),
            apps_enabled: self.features.enabled(Feature::Apps),
            apps_early_resource_discovery: self
                .features
                .enabled(Feature::AppsEarlyResourceDiscovery),
            prefix_mcp_tool_names: self.prefix_mcp_tool_names(),
            non_prefixed_mcp_tool_servers: if self
                .features
                .enabled(Feature::NonPrefixedMcpToolNames)
            {
                self.non_prefixed_mcp_tool_servers
                    .clone()
                    .unwrap_or_default()
            } else {
                Vec::new()
            },
            host_owned_apps_protocol_mode: if self.features.enabled(Feature::CodexAppsMcp20260728) {
                McpProtocolMode::V20260728
            } else {
                McpProtocolMode::Legacy
            },
            mcp_server_catalog: catalog.build(),
            connector_snapshot:
                codex_connectors::ConnectorSnapshot::from_plugin_capability_summaries(
                    loaded_plugins.capability_summaries(),
                ),
        }
    }

    /// 是否为 MCP 工具名添加前缀。
    pub(crate) fn prefix_mcp_tool_names(&self) -> bool {
        !self.features.enabled(Feature::NonPrefixedMcpToolNames)
            || self.non_prefixed_mcp_tool_servers.is_some()
    }

    /// 返回当前使用的 MCP 协议模式。
    pub fn mcp_protocol_mode(&self) -> McpProtocolMode {
        if self.features.enabled(Feature::Mcp20260728) {
            McpProtocolMode::V20260728
        } else {
            McpProtocolMode::Legacy
        }
    }

    /// 构建工作区路由上下文。
    pub fn workspace_routing_context(&self) -> codex_model_provider::WorkspaceRoutingContext {
        codex_model_provider::WorkspaceRoutingContext::new(self.chatgpt_base_url.clone())
            .with_session(codex_login::WorkspaceRoutingSession {
                cwd: self.cwd.to_path_buf(),
                config_layer_stack: self.config_layer_stack.clone(),
            })
    }

    /// 在保留会话层的前提下，基于刷新后的配置层重建配置。
    pub async fn rebuild_with_session_layers(
        session_layers: &ConfigLayerStack,
        cwd: PathBuf,
        refreshed_layers: &ConfigLayerStack,
        codex_home: AbsolutePathBuf,
    ) -> std::io::Result<Self> {
        let config_layer_stack =
            Self::layer_stack_preserving_session(session_layers, refreshed_layers)?;
        let cfg = config_toml_from_layers(&config_layer_stack).await?;
        Self::load_config_with_layer_stack(
            LOCAL_FS.as_ref(),
            cfg,
            ConfigOverrides {
                cwd: Some(cwd),
                ..Default::default()
            },
            codex_home,
            config_layer_stack,
        )
        .await
    }

    /// 合并刷新后的非会话层与原有的会话层，并按优先级排序。
    fn layer_stack_preserving_session(
        session_layers: &ConfigLayerStack,
        refreshed_layers: &ConfigLayerStack,
    ) -> std::io::Result<ConfigLayerStack> {
        let mut layers = refreshed_layers
            .all_layers_low_to_high()
            .filter(|layer| !is_session_layer(&layer.name))
            .cloned()
            .collect::<Vec<_>>();
        layers.extend(
            session_layers
                .all_layers_low_to_high()
                .filter(|layer| is_session_layer(&layer.name))
                .cloned(),
        );
        layers.sort_by_key(|layer| layer.name.precedence());

        Ok(ConfigLayerStack::new(
            layers,
            refreshed_layers.requirements().clone(),
            refreshed_layers.requirements_toml().clone(),
        )?
        .with_cloud_config_binding(refreshed_layers.cloud_config_binding().cloned())
        .with_applied_config_server(refreshed_layers.applied_config_server().cloned())
        .with_user_and_project_exec_policy_rules_ignored(
            refreshed_layers.ignore_user_and_project_exec_policy_rules(),
        ))
    }

    /// 创建 [Config] 实例的首选方式。
    pub async fn load_with_cli_overrides(
        cli_overrides: Vec<(String, TomlValue)>,
    ) -> std::io::Result<Self> {
        ConfigBuilder::default()
            .cli_overrides(cli_overrides)
            .build()
            .await
    }

    /// 在用户配置文件无效时加载默认配置。
    pub async fn load_default_with_cli_overrides(
        cli_overrides: Vec<(String, TomlValue)>,
    ) -> std::io::Result<Self> {
        let codex_home = find_codex_home()?;
        Self::load_default_with_cli_overrides_for_codex_home(
            codex_home.to_path_buf(),
            cli_overrides,
        )
        .await
    }

    /// 为指定的 Codex 主目录加载默认配置，不读取用户、项目或系统配置层。
    pub async fn load_default_with_cli_overrides_for_codex_home(
        codex_home: PathBuf,
        cli_overrides: Vec<(String, TomlValue)>,
    ) -> std::io::Result<Self> {
        let mut merged = toml::Value::try_from(ConfigToml::default()).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("failed to serialize default config: {e}"),
            )
        })?;
        let cli_layer = codex_config::build_cli_overrides_layer(&cli_overrides);
        codex_config::merge_toml_values(&mut merged, &cli_layer);
        let codex_home = AbsolutePathBuf::from_absolute_path_checked(codex_home)?;
        let config_toml = deserialize_config_toml_with_base(merged, &codex_home)?;
        Self::load_config_with_layer_stack(
            LOCAL_FS.as_ref(),
            config_toml,
            ConfigOverrides::default(),
            codex_home,
            ConfigLayerStack::default(),
        )
        .await
    }
}

/// 解析 v2 配置文件的路径（`<名称>.config.toml`）。
pub fn resolve_profile_v2_config_path(
    codex_home: &Path,
    profile_name: &ProfileV2Name,
) -> AbsolutePathBuf {
    AbsolutePathBuf::resolve_path_against_base(
        format!("{profile_name}{CONFIG_PROFILE_V2_SUFFIX}"),
        codex_home,
    )
}

/// 部分加载的配置，加上推导它时使用的配置层栈。
///
/// 用于那些在构造完整 [`Config`] 之前必须检查原始配置的启动路径，
/// 同时仍需访问随配置层一起加载的托管要求。
pub struct ConfigTomlLoadResult {
    pub config_toml: ConfigToml,
    pub config_layer_stack: ConfigLayerStack,
}

/// 在构造完整 [`Config`] 之前，加载部分合并的配置及推导它所用的配置层栈。
pub async fn load_config_toml_with_layer_stack(
    codex_home: &Path,
    cwd: Option<&AbsolutePathBuf>,
    cli_overrides: Vec<(String, TomlValue)>,
    options: impl Into<ConfigLoadOptions>,
) -> std::io::Result<ConfigTomlLoadResult> {
    let config_layer_stack = load_config_layers_state(
        LOCAL_FS.as_ref(),
        codex_home,
        cwd.cloned(),
        &cli_overrides,
        options,
        &codex_config::NoopThreadConfigLoader,
    )
    .await?;

    let merged_toml = config_layer_stack.effective_config();
    let cfg = deserialize_config_toml_with_base(merged_toml, codex_home).map_err(|e| {
        tracing::error!("Failed to deserialize overridden config: {e}");
        e
    })?;

    Ok(ConfigTomlLoadResult {
        config_toml: cfg,
        config_layer_stack,
    })
}

/// 以给定的基础目录为基准反序列化 `ConfigToml`。
pub fn deserialize_config_toml_with_base(
    root_value: TomlValue,
    config_base_dir: &Path,
) -> std::io::Result<ConfigToml> {
    // 该守卫确保反序列化为 [AbsolutePathBuf] 的任何相对路径，都基于 `config_base_dir` 解析。
    let _guard = AbsolutePathBufGuard::new(config_base_dir);
    ConfigToml::try_from(root_value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// 根据托管功能要求，校验用户可见的功能设置。
pub fn validate_feature_requirements_for_config_toml(
    cfg: &ConfigToml,
    feature_requirements: Option<&Sourced<FeatureRequirementsToml>>,
) -> std::io::Result<()> {
    managed_features::validate_explicit_feature_settings_in_config_toml(cfg, feature_requirements)?;
    managed_features::validate_feature_requirements_in_config_toml(cfg, feature_requirements)
}

/// 读取并解析模型目录 JSON 文件，目录不能为空。
fn load_catalog_json(path: &AbsolutePathBuf) -> std::io::Result<ModelsResponse> {
    let file_contents = std::fs::read_to_string(path)?;
    let catalog = serde_json::from_str::<ModelsResponse>(&file_contents).map_err(|err| {
        std::io::Error::new(
            ErrorKind::InvalidData,
            format!(
                "failed to parse model_catalog_json path `{}` as JSON: {err}",
                path.display()
            ),
        )
    })?;
    if catalog.models.is_empty() {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            format!(
                "model_catalog_json path `{}` must contain at least one model",
                path.display()
            ),
        ));
    }
    Ok(catalog)
}

/// 若配置了模型目录路径，则加载该目录。
fn load_model_catalog(
    model_catalog_json: Option<AbsolutePathBuf>,
) -> std::io::Result<Option<ModelsResponse>> {
    model_catalog_json
        .map(|path| load_catalog_json(&path))
        .transpose()
}

/// 按托管要求的允许列表过滤 MCP 服务器，不符合要求的服务器会被禁用。
fn filter_mcp_servers_by_requirements(
    mcp_servers: &mut HashMap<String, McpServerConfig>,
    mcp_requirements: Option<&Sourced<BTreeMap<String, McpServerRequirement>>>,
) {
    let Some(allowlist) = mcp_requirements else {
        return;
    };

    let source = allowlist.source.clone();
    for (name, server) in mcp_servers.iter_mut() {
        let allowed = allowlist
            .value
            .get(name)
            .is_some_and(|requirement| server.matches_requirement(requirement));
        if allowed {
            server.disabled_reason = None;
        } else {
            server.disable_by_requirements(source.clone());
        }
    }
}

/// 按托管要求中针对某个插件的规则，过滤该插件提供的 MCP 服务器。
fn filter_plugin_mcp_servers_by_requirements(
    plugin_config_name: &str,
    mcp_servers: &mut HashMap<String, McpServerConfig>,
    plugin_requirements: Option<&Sourced<BTreeMap<String, PluginRequirementsToml>>>,
) {
    let Some(requirements) = plugin_requirements else {
        return;
    };
    if !requirements
        .value
        .values()
        .any(|plugin| plugin.mcp_servers.is_some())
    {
        return;
    }
    let source = requirements.source.clone();
    let plugin_mcp_requirements = requirements
        .value
        .get(plugin_config_name)
        .and_then(|plugin| plugin.mcp_servers.as_ref());

    for (name, server) in mcp_servers.iter_mut() {
        let allowed = plugin_mcp_requirements
            .and_then(|mcp_requirements| mcp_requirements.get(name))
            .is_some_and(|requirement| server.matches_requirement(requirement));
        if allowed {
            server.disabled_reason = None;
        } else {
            server.disable_by_requirements(source.clone());
        }
    }
}

/// 将 MCP 服务器集合包装为受约束的值；存在托管要求时，设置时会自动按要求过滤。
fn constrain_mcp_servers(
    mcp_servers: HashMap<String, McpServerConfig>,
    mcp_requirements: Option<&Sourced<BTreeMap<String, McpServerRequirement>>>,
) -> ConstraintResult<Constrained<HashMap<String, McpServerConfig>>> {
    if mcp_requirements.is_none() {
        return Ok(Constrained::allow_any(mcp_servers));
    }

    let mcp_requirements = mcp_requirements.cloned();
    Constrained::normalized(mcp_servers, move |mut servers| {
        filter_mcp_servers_by_requirements(&mut servers, mcp_requirements.as_ref());
        servers
    })
}

/// 尝试把配置值应用到受约束的值上；被要求禁止时回退到要求的值并记录启动警告，返回是否发生了回退。
fn apply_requirement_constrained_value<T>(
    field_name: &'static str,
    configured_value: T,
    constrained_value: &mut ConstrainedWithSource<T>,
    startup_warnings: &mut Vec<String>,
) -> std::io::Result<bool>
where
    T: Clone + std::fmt::Debug + Send + Sync,
{
    if let Err(err) = constrained_value.set(configured_value) {
        let fallback_value = constrained_value.get().clone();
        tracing::warn!(
            error = %err,
            ?fallback_value,
            requirement_source = ?constrained_value.source,
            "configured value is disallowed by requirements; falling back to required value for {field_name}"
        );
        let message = format!(
            "Configured value for `{field_name}` is disallowed by requirements; falling back to required value {fallback_value:?}. Details: {err}"
        );
        startup_warnings.push(message);

        constrained_value.set(fallback_value).map_err(|fallback_err| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "configured value for `{field_name}` is disallowed by requirements ({err}); fallback to a requirement-compliant value also failed ({fallback_err})"
                ),
            )
        })?;
        return Ok(true);
    }

    Ok(false)
}

/// 加载全局 MCP 服务器配置（不含项目目录中定义的服务器）。
pub async fn load_global_mcp_servers(
    codex_home: &Path,
) -> std::io::Result<BTreeMap<String, McpServerConfig>> {
    // 一般应使用 Config::load_with_cli_overrides() 加载应用了 requirements.toml 的完整配置，
    // 但这里需要访问原始 TOML，以便就已弃用的字段向用户发出警告。
    //
    // 注意，更精确的做法是逐个审查各配置层中的已弃用字段，而不是针对合并后的结果报告。
    let cli_overrides = Vec::<(String, TomlValue)>::new();
    // 此查询没有 cwd/项目上下文，因此不会包含仓库内 .codex/ 目录中定义的 MCP 服务器。
    let cwd: Option<AbsolutePathBuf> = None;
    let config_layer_stack = load_config_layers_state(
        LOCAL_FS.as_ref(),
        codex_home,
        cwd,
        &cli_overrides,
        LoaderOverrides::default(),
        &codex_config::NoopThreadConfigLoader,
    )
    .await?;
    let merged_toml = config_layer_stack.effective_config();
    let Some(servers_value) = merged_toml.get("mcp_servers") else {
        return Ok(BTreeMap::new());
    };

    ensure_no_inline_bearer_tokens(servers_value)?;

    servers_value
        .clone()
        .try_into()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// 我们曾短暂允许在 MCP 服务器配置中使用明文 bearer_token 字段。
/// 需要提醒最近添加了这些字段的用户，几个月后即可移除该检查。
fn ensure_no_inline_bearer_tokens(value: &TomlValue) -> std::io::Result<()> {
    let Some(servers_table) = value.as_table() else {
        return Ok(());
    };

    for (server_name, server_value) in servers_table {
        if let Some(server_table) = server_value.as_table()
            && server_table.contains_key("bearer_token")
        {
            let message = format!(
                "mcp_servers.{server_name} uses unsupported `bearer_token`; set `bearer_token_env_var`."
            );
            return Err(std::io::Error::new(ErrorKind::InvalidData, message));
        }
    }

    Ok(())
}

/// 在 TOML 文档中设置项目的信任级别，并保证生成易读的显式表结构。
pub(crate) fn set_project_trust_level_inner(
    doc: &mut DocumentMut,
    project_path: &Path,
    trust_level: TrustLevel,
) -> anyhow::Result<()> {
    // 确保生成易读的结构：
    //
    // [projects]
    // [projects."/path/to/project"]
    // trust_level = "trusted" 或 "untrusted"
    //
    // 而不是如下的内联表：
    //
    // [projects]
    // "/path/to/project" = { trust_level = "trusted" }
    let project_key = project_trust_key(project_path);

    // 确保顶层 `projects` 作为非内联的显式表存在。若它存在但此前以非表形式
    // （例如内联）表示，则将其替换为显式表。
    {
        let root = doc.as_table_mut();
        // 若 `projects` 存在但不是标准表（例如内联表），在保留已有条目的同时将其转换为显式表。
        let existing_projects = root.get("projects").cloned();
        if existing_projects.as_ref().is_none_or(|i| !i.is_table()) {
            let mut projects_tbl = toml_edit::Table::new();
            projects_tbl.set_implicit(true);

            // 若原先是内联表，则把其条目迁移为显式表。
            if let Some(inline_tbl) = existing_projects.as_ref().and_then(|i| i.as_inline_table()) {
                for (k, v) in inline_tbl.iter() {
                    if let Some(inner_tbl) = v.as_inline_table() {
                        let new_tbl = inner_tbl.clone().into_table();
                        projects_tbl.insert(k, toml_edit::Item::Table(new_tbl));
                    }
                }
            }

            root.insert("projects", toml_edit::Item::Table(projects_tbl));
        }
    }
    let Some(projects_tbl) = doc["projects"].as_table_mut() else {
        return Err(anyhow::anyhow!(
            "projects table missing after initialization"
        ));
    };

    // 确保每个项目的条目是独立的显式表。若它存在但不是表（例如内联表），则替换为显式表。
    let needs_proj_table = !projects_tbl.contains_key(project_key.as_str())
        || projects_tbl
            .get(project_key.as_str())
            .and_then(|i| i.as_table())
            .is_none();
    if needs_proj_table {
        projects_tbl.insert(project_key.as_str(), toml_edit::table());
    }
    let Some(proj_tbl) = projects_tbl
        .get_mut(project_key.as_str())
        .and_then(|i| i.as_table_mut())
    else {
        return Err(anyhow::anyhow!("project table missing for {project_key}"));
    };
    proj_tbl.set_implicit(false);
    proj_tbl["trust_level"] = toml_edit::value(trust_level.to_string());
    Ok(())
}

/// 修补 `CODEX_HOME/config.toml` 中的项目状态以设置信任级别。
/// 请谨慎使用。
pub fn set_project_trust_level(
    codex_home: &Path,
    project_path: &Path,
    trust_level: TrustLevel,
) -> anyhow::Result<()> {
    use crate::config::edit::ConfigEditsBuilder;

    ConfigEditsBuilder::new(codex_home)
        .set_project_trust_level(project_path, trust_level)
        .apply_blocking()
}

/// 将默认的 OSS 提供方偏好保存到 config.toml。
pub fn set_default_oss_provider(codex_home: &Path, provider: &str) -> std::io::Result<()> {
    codex_config::config_toml::validate_oss_provider(provider)?;
    use toml_edit::value;

    let edits = [ConfigEdit::SetPath {
        segments: vec!["oss_provider".to_string()],
        value: value(provider),
    }];

    ConfigEditsBuilder::new(codex_home)
        .with_edits(edits)
        .apply_blocking()
        .map_err(|err| std::io::Error::other(format!("failed to persist config.toml: {err}")))
}

/// 解析工具建议配置（基于已反序列化的配置）。
fn resolve_tool_suggest_config(
    config_toml: &ConfigToml,
    config_layer_stack: &ConfigLayerStack,
) -> ToolSuggestConfig {
    resolve_tool_suggest_config_from_config(config_toml.tool_suggest.as_ref(), config_layer_stack)
}

/// 仅基于配置层栈解析工具建议配置。
pub(crate) fn resolve_tool_suggest_config_from_layer_stack(
    config_layer_stack: &ConfigLayerStack,
) -> ToolSuggestConfig {
    let tool_suggest = config_layer_stack
        .effective_config()
        .get("tool_suggest")
        .cloned()
        .and_then(|value| value.try_into::<ToolSuggestConfig>().ok());
    resolve_tool_suggest_config_from_config(tool_suggest.as_ref(), config_layer_stack)
}

/// 解析工具建议配置：规整可发现项，并跨各配置层合并、去重已禁用的工具。
fn resolve_tool_suggest_config_from_config(
    tool_suggest: Option<&ToolSuggestConfig>,
    config_layer_stack: &ConfigLayerStack,
) -> ToolSuggestConfig {
    let discoverables = tool_suggest
        .into_iter()
        .flat_map(|tool_suggest| tool_suggest.discoverables.iter())
        .filter_map(|discoverable| {
            let trimmed = discoverable.id.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(ToolSuggestDiscoverable {
                    kind: discoverable.kind,
                    id: trimmed.to_string(),
                })
            }
        })
        .collect();
    let mut seen_disabled_tools = HashSet::new();
    let mut disabled_tools = Vec::new();
    let mut add_disabled_tool = |disabled_tool: ToolSuggestDisabledTool| {
        if let Some(disabled_tool) = disabled_tool.normalized()
            && seen_disabled_tools.insert(disabled_tool.clone())
        {
            disabled_tools.push(disabled_tool);
        }
    };

    let mut layers = config_layer_stack.layers_low_to_high().peekable();
    if layers.peek().is_none() {
        for disabled_tool in tool_suggest
            .into_iter()
            .flat_map(|tool_suggest| tool_suggest.disabled_tools.iter().cloned())
        {
            add_disabled_tool(disabled_tool);
        }
    } else {
        for layer in layers {
            let Some(tool_suggest) = layer
                .config
                .get("tool_suggest")
                .cloned()
                .and_then(|value| value.try_into::<ToolSuggestConfig>().ok())
            else {
                continue;
            };
            for disabled_tool in tool_suggest.disabled_tools {
                add_disabled_tool(disabled_tool);
            }
        }
    }

    ToolSuggestConfig {
        discoverables,
        disabled_tools,
    }
}

/// 将 TOML 中的线程存储配置转换为运行时配置，缺省为本地存储。
fn thread_store_config(thread_store: Option<ThreadStoreToml>) -> ThreadStoreConfig {
    match thread_store {
        Some(ThreadStoreToml::Local {}) => ThreadStoreConfig::Local,
        Some(ThreadStoreToml::InMemory { id }) => ThreadStoreConfig::InMemory { id },
        None => ThreadStoreConfig::Local,
    }
}

/// 判断配置层来源是否为会话层。
fn is_session_layer(source: &ConfigLayerSource) -> bool {
    matches!(source, ConfigLayerSource::SessionFlags)
}

// 一并解析命名配置目录与所选配置标识。运行时配置约束会在该选择编译成具体的
// `PermissionProfile` 之后再应用。
#[derive(Debug)]
struct EffectivePermissionSelection<'a> {
    profiles: Option<PermissionsToml>,
    selected_profile_id: Option<&'a str>,
    persisted_profile_id_was_provided: bool,
    requirements_force_profile_selection: bool,
}

impl EffectivePermissionSelection<'_> {
    /// 是否定义了任何命名权限配置。
    fn has_profiles(&self) -> bool {
        self.profiles
            .as_ref()
            .is_some_and(|profiles| !profiles.is_empty())
    }

    /// 命名权限配置是否处于生效状态。
    fn profiles_are_active(
        &self,
        default_permissions_override: Option<&str>,
        permission_config: Option<PermissionConfig<'_>>,
    ) -> bool {
        self.persisted_profile_id_was_provided
            || self.requirements_force_profile_selection
            || default_permissions_override.is_some()
            || matches!(permission_config, Some(PermissionConfig::Named { .. }))
            || permission_config.is_none()
    }
}

/// 用户配置的可选覆盖项（例如来自 CLI 标志）。
#[derive(Default, Debug, Clone)]
pub struct ConfigOverrides {
    pub model: Option<String>,
    pub review_model: Option<String>,
    pub cwd: Option<PathBuf>,
    pub approval_policy: Option<AskForApproval>,
    pub approvals_reviewer: Option<ApprovalsReviewer>,
    pub sandbox_mode: Option<SandboxMode>,
    pub permission_profile: Option<PermissionProfile>,
    pub default_permissions: Option<String>,
    /// 从持久化线程状态恢复的权限配置标识。显式的权限覆盖优先。
    /// 已不可用的已保存配置需要显式选择。
    pub persisted_permission_profile_id: Option<String>,
    /// 来自线程自有 rollout 快照的未命名权限，或从旧历史恢复的规范只读权限。
    /// 显式覆盖与当前要求优先。
    pub persisted_permission_profile: Option<PermissionProfile>,
    pub model_provider: Option<String>,
    pub service_tier: Option<Option<String>>,
    pub codex_self_exe: Option<PathBuf>,
    pub codex_linux_sandbox_exe: Option<PathBuf>,
    /// 为仍传入已停用包装器路径的客户端保留的、被忽略的兼容字段。
    pub main_execve_wrapper_exe: Option<PathBuf>,
    pub base_instructions: Option<String>,
    pub developer_instructions: Option<String>,
    /// 已弃用：`friendly` 与 `pragmatic` 不再用于选择风格。
    pub personality: Option<Personality>,
    pub compact_prompt: Option<String>,
    pub show_raw_agent_reasoning: Option<bool>,
    pub tools_web_search_request: Option<bool>,
    pub ephemeral: Option<bool>,
    pub bypass_hook_trust: Option<bool>,
    /// 本次会话中应被视为可写根目录的额外目录。
    pub additional_writable_roots: Vec<PathBuf>,
    /// 本次会话显式指定的绝对运行时工作区根目录。设置后，它是完整的运行时根目录列表，而非追加式覆盖。
    pub workspace_roots: Option<Vec<AbsolutePathBuf>>,
}

/// 对绝对路径列表去重，保留首次出现的顺序。
fn dedupe_absolute_paths(paths: &mut Vec<AbsolutePathBuf>) {
    let mut seen = HashSet::new();
    paths.retain(|path| seen.insert(path.clone()));
}

/// 根据 CLI 覆盖或全局配置解析 OSS 提供方。
/// 若任何层级都未配置提供方，则返回 `None`。
pub fn resolve_oss_provider(
    explicit_provider: Option<&str>,
    config_toml: &ConfigToml,
) -> Option<String> {
    if let Some(provider) = explicit_provider {
        // 显式指定了提供方（例如通过 --local-provider）
        Some(provider.to_string())
    } else {
        config_toml.oss_provider.clone()
    }
}

/// 解析已配置的偏好，或选择一个被允许的隐式默认值。
fn resolve_web_search_mode(
    config_toml: &ConfigToml,
    features: &Features,
    constrained_default: &Constrained<WebSearchMode>,
) -> WebSearchMode {
    if let Some(mode) = config_toml.web_search {
        return mode;
    }
    if features.enabled(Feature::WebSearchCached) {
        return WebSearchMode::Cached;
    }
    if features.enabled(Feature::WebSearchRequest) {
        return WebSearchMode::Live;
    }
    let default_mode = constrained_default.value();
    if default_mode == WebSearchMode::Cached
        && features.enabled(Feature::WebSearchIndexedDefault)
        && constrained_default.can_set(&WebSearchMode::Indexed).is_ok()
    {
        WebSearchMode::Indexed
    } else {
        default_mode
    }
}

/// 解析网页搜索工具的附加配置。
fn resolve_web_search_config(config_toml: &ConfigToml) -> Option<WebSearchConfig> {
    config_toml
        .tools
        .as_ref()
        .and_then(|tools| tools.web_search.as_ref())
        .cloned()
        .map(Into::into)
}

/// 解析实验性 request_user_input 工具是否启用（默认启用）。
fn resolve_experimental_request_user_input_enabled(config_toml: &ConfigToml) -> bool {
    config_toml
        .tools
        .as_ref()
        .and_then(|tools| tools.experimental_request_user_input.as_ref())
        .is_none_or(|config| config.enabled)
}

/// 解析 update_plan 工具是否启用（默认关闭）。
fn resolve_update_plan_enabled(config_toml: &ConfigToml) -> bool {
    config_toml
        .tools
        .as_ref()
        .and_then(|tools| tools.update_plan.as_ref())
        .is_some_and(|config| config.enabled)
}

/// 解析功能开关是否启用（未设置时默认启用）。
fn resolve_feature_enabled(feature: Option<&codex_config::config_toml::FeatureToggleToml>) -> bool {
    feature.and_then(|feature| feature.enabled).unwrap_or(true)
}

/// 解析 code-mode 配置，缺省项取默认值。
fn resolve_code_mode_config(config_toml: &ConfigToml) -> CodeModeConfig {
    let base = code_mode_toml_config(config_toml.features.as_ref());
    let host = config_toml
        .features
        .as_ref()
        .and_then(|features| features.code_mode_host.as_ref())
        .and_then(|feature| match feature {
            FeatureToml::Enabled(_) => None,
            FeatureToml::Config(config) => Some(config),
        });

    CodeModeConfig {
        default_exec_yield_time_ms: base
            .and_then(|config| config.default_exec_yield_time_ms)
            .unwrap_or(DEFAULT_CODE_MODE_EXEC_YIELD_TIME_MS),
        experimental_show_cell_overhead: base
            .and_then(|config| config.experimental_show_cell_overhead)
            .unwrap_or_default(),
        tool_input_schema_max_bytes: base
            .and_then(|config| config.tool_input_schema_max_bytes)
            .map(NonZeroUsize::get),
        excluded_tool_namespaces: base
            .and_then(|config| config.excluded_tool_namespaces.as_ref())
            .cloned()
            .unwrap_or_default(),
        direct_only_tool_namespaces: base
            .and_then(|config| config.direct_only_tool_namespaces.as_ref())
            .cloned()
            .unwrap_or_default(),
        disable_in_process_fallback: host
            .and_then(|config| config.disable_in_process_fallback)
            .unwrap_or_default(),
        heartbeat_interval_s: config_toml
            .code_mode
            .as_ref()
            .and_then(|config| config.heartbeat_interval_s)
            .unwrap_or_default(),
    }
}

/// 解析多智能体 V2 配置，缺省项取默认值。
fn resolve_multi_agent_v2_config(config_toml: &ConfigToml) -> MultiAgentV2Config {
    let base = multi_agent_v2_toml_config(config_toml.features.as_ref());
    let max_concurrent_threads_per_session = base
        .and_then(|config| config.max_concurrent_threads_per_session)
        .or_else(|| {
            config_toml
                .agents
                .as_ref()
                .and_then(|agents| agents.max_concurrent_threads_per_session)
                .map(|max_threads| max_threads.saturating_add(1))
        })
        .unwrap_or(DEFAULT_MULTI_AGENT_V2_MAX_CONCURRENT_THREADS_PER_SESSION);
    let default =
        MultiAgentV2Config::defaults_for_max_concurrency(max_concurrent_threads_per_session);
    let min_wait_timeout_ms = base
        .and_then(|config| config.min_wait_timeout_ms)
        .unwrap_or(default.min_wait_timeout_ms);
    let max_wait_timeout_ms = base
        .and_then(|config| config.max_wait_timeout_ms)
        .unwrap_or(default.max_wait_timeout_ms);
    let default_wait_timeout_ms = base
        .and_then(|config| config.default_wait_timeout_ms)
        .unwrap_or(default.default_wait_timeout_ms);
    let usage_hint_text = base
        .and_then(|config| config.usage_hint_text.as_ref())
        .cloned()
        .or(default.usage_hint_text);
    let hide_spawn_agent_metadata = base
        .and_then(|config| config.hide_spawn_agent_metadata)
        .unwrap_or(default.hide_spawn_agent_metadata);
    let expose_spawn_agent_model_overrides = base
        .and_then(|config| config.expose_spawn_agent_model_overrides)
        .unwrap_or(default.expose_spawn_agent_model_overrides);
    let expose_spawn_agent_service_tier = base
        .and_then(|config| config.expose_spawn_agent_service_tier)
        .unwrap_or(default.expose_spawn_agent_service_tier);
    let root_agent_usage_hint_text = base
        .and_then(|config| config.root_agent_usage_hint_text.as_ref())
        .cloned();
    let subagent_usage_hint_text = base
        .and_then(|config| config.subagent_usage_hint_text.as_ref())
        .cloned();
    let wait_agent_enabled = base
        .and_then(|config| config.wait_agent_enabled)
        .unwrap_or(default.wait_agent_enabled);
    let interrupt_at_item_boundary = base
        .and_then(|config| config.interrupt_at_item_boundary)
        .unwrap_or(default.interrupt_at_item_boundary);
    let disable_native_tools = base
        .and_then(|config| config.disable_native_tools)
        .unwrap_or(default.disable_native_tools);
    let disable_direct_message = base
        .and_then(|config| config.disable_direct_message)
        .unwrap_or(default.disable_direct_message);
    let message_board_in_memory = base
        .and_then(|config| config.message_board_in_memory)
        .unwrap_or(default.message_board_in_memory);
    let subagent_developer_instructions = base
        .and_then(|config| config.subagent_developer_instructions.as_ref())
        .map(|instructions| instructions.trim().to_string());
    let preserve_fork_prefix = base
        .and_then(|config| config.preserve_fork_prefix)
        .unwrap_or(default.preserve_fork_prefix);
    let multi_agent_mode_hint_text = base
        .and_then(|config| config.multi_agent_mode_hint_text.as_ref())
        .cloned()
        .or(default.multi_agent_mode_hint_text);
    let tool_namespace = base
        .and_then(|config| config.tool_namespace.as_ref())
        .cloned()
        .or(default.tool_namespace);
    let non_code_mode_only = base
        .and_then(|config| config.non_code_mode_only)
        .unwrap_or(default.non_code_mode_only);

    MultiAgentV2Config {
        max_concurrent_threads_per_session,
        min_wait_timeout_ms,
        max_wait_timeout_ms,
        default_wait_timeout_ms,
        usage_hint_text,
        root_agent_usage_hint_text,
        subagent_usage_hint_text,
        subagent_developer_instructions,
        preserve_fork_prefix,
        multi_agent_mode_hint_text,
        tool_namespace,
        hide_spawn_agent_metadata,
        expose_spawn_agent_model_overrides,
        expose_spawn_agent_service_tier,
        wait_agent_enabled,
        interrupt_at_item_boundary,
        disable_native_tools,
        disable_direct_message,
        message_board_in_memory,
        message_board_remote: base.and_then(|config| config.message_board_remote.clone()),
        non_code_mode_only,
    }
}

/// 解析 token 预算配置；功能未启用时返回 `None`，并校验取值。
pub(crate) fn resolve_token_budget_config(
    config_toml: &ConfigToml,
    features: &ManagedFeatures,
) -> std::io::Result<Option<TokenBudgetConfig>> {
    if !features.enabled(Feature::TokenBudget) {
        return Ok(None);
    }

    let token_budget_config = token_budget_toml_config(config_toml.features.as_ref());
    let use_history_notes_extension = token_budget_config
        .and_then(|config| config.use_history_notes_extension)
        .unwrap_or_default();
    let reminder_threshold_tokens =
        token_budget_config.and_then(|config| config.reminder_threshold_tokens);
    let reminder_message_template = token_budget_config
        .and_then(|config| config.reminder_message_template.clone())
        .unwrap_or_else(|| {
            ResolvedModelMessages::bundled()
                .token_budget_reminder_template()
                .to_owned()
        });
    let guidance_message = token_budget_config
        .and_then(|config| config.guidance_message.clone())
        .filter(|message| !message.trim().is_empty());
    let auto_compact_fallback_prompt = token_budget_config
        .and_then(|config| config.auto_compact_fallback_prompt.as_deref())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let auto_compact_fallback_buffer_tokens =
        token_budget_config.and_then(|config| config.auto_compact_fallback_buffer_tokens);

    let token_budget = TokenBudgetConfig {
        use_history_notes_extension,
        context_window_as_tool_output: token_budget_config
            .and_then(|config| config.context_window_as_tool_output)
            .unwrap_or_default(),
        reminder_threshold_tokens,
        reminder_message_template,
        guidance_message,
        auto_compact_fallback_prompt,
        auto_compact_fallback_buffer_tokens,
    };
    token_budget.validate()?;
    Ok(Some(token_budget))
}

/// 解析 rollout 预算配置；功能未启用时返回 `None`，并校验额度、提醒阈值与权重。
fn resolve_rollout_budget_config(
    config_toml: &ConfigToml,
    features: &ManagedFeatures,
) -> std::io::Result<Option<RolloutBudgetConfig>> {
    let config = config_toml
        .features
        .as_ref()
        .and_then(|features| features.rollout_budget.as_ref());
    if let Some(FeatureToml::Config(config)) = config
        && config.limit_tokens.is_some()
        && config.limit_budget.is_some()
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "features.rollout_budget.limit_tokens and limit_budget cannot both be set",
        ));
    }
    if !features.enabled(Feature::RolloutBudget) {
        return Ok(None);
    }
    let missing_limit_error = || {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "features.rollout_budget requires limit_tokens or limit_budget when enabled",
        )
    };
    let Some(FeatureToml::Config(config)) = config else {
        return Err(missing_limit_error());
    };
    let limit_budget = config
        .limit_budget
        .or_else(|| config.limit_tokens.map(|tokens| tokens as f64))
        .ok_or_else(missing_limit_error)?;
    if !limit_budget.is_finite() || limit_budget <= 0.0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "features.rollout_budget allowance must be finite and positive",
        ));
    }
    let reminder_at_context_start = config.reminder_at_context_start.unwrap_or(true);
    let reminder_at_remaining_tokens =
        config
            .reminder_at_remaining_tokens
            .clone()
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "features.rollout_budget.reminder_at_remaining_tokens is required when rollout_budget is enabled",
                )
            })?;
    if reminder_at_remaining_tokens.iter().any(|&tokens| {
        // 持久化的 token 额度与阈值是精确整数，包括大于 2^53 的情况。
        tokens <= 0
            || match config.limit_tokens {
                Some(limit) => tokens >= limit,
                None => rollout_budget_threshold_reached(limit_budget, tokens),
            }
    }) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "features.rollout_budget.reminder_at_remaining_tokens must contain only positive values below the rollout allowance",
        ));
    }
    let sampling_token_weight = config.sampling_token_weight.unwrap_or(1.0);
    let prefill_token_weight = config.prefill_token_weight.unwrap_or(1.0);
    for (field, weight) in [
        ("sampling_token_weight", sampling_token_weight),
        ("prefill_token_weight", prefill_token_weight),
    ] {
        if !weight.is_finite() || weight < 0.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("features.rollout_budget.{field} must be finite and non-negative"),
            ));
        }
    }
    Ok(Some(RolloutBudgetConfig {
        enforce_limit: config.enforce_limit.unwrap_or(true),
        limit_budget,
        reminder_at_context_start,
        reminder_at_remaining_tokens,
        sampling_token_weight,
        prefill_token_weight,
    }))
}

/// 解析当前时间提醒配置；功能未启用时返回 `None`。
fn resolve_current_time_reminder_config(
    config_toml: &ConfigToml,
    features: &ManagedFeatures,
) -> std::io::Result<Option<CurrentTimeReminderConfig>> {
    if !features.enabled(Feature::CurrentTimeReminder) {
        return Ok(None);
    }

    let base = current_time_reminder_toml_config(config_toml.features.as_ref());
    let default = CurrentTimeReminderConfig::default();
    let reminder_interval_seconds = base
        .and_then(|config| config.reminder_interval_seconds)
        .unwrap_or(default.reminder_interval_seconds);

    Ok(Some(CurrentTimeReminderConfig {
        reminder_interval_seconds,
        clock_source: base
            .and_then(|config| config.clock_source)
            .unwrap_or(default.clock_source),
        delivery_mode: base
            .and_then(|config| config.delivery_mode)
            .unwrap_or(default.delivery_mode),
        sleep_tool: base
            .and_then(|config| config.sleep_tool)
            .unwrap_or(default.sleep_tool),
    }))
}

/// 解析 Guardian V3 配置，并校验指令的估算 token 数不超过上限。
fn resolve_guardian_v3_config(
    feature: Option<FeatureToml<GuardianV3ConfigToml>>,
) -> std::io::Result<Option<Arc<GuardianV3ConfigToml>>> {
    let Some(FeatureToml::Config(settings)) = feature else {
        return Ok(None);
    };
    if let Some(limit) = settings.max_instruction_tokens {
        for (key, prompt) in [
            (
                "housekeeper.routing_instructions",
                settings
                    .housekeeper
                    .as_ref()
                    .and_then(|housekeeper| housekeeper.routing_instructions.as_deref()),
            ),
            (
                "reviewer.retrieval_instructions",
                settings
                    .reviewer
                    .as_ref()
                    .and_then(|reviewer| reviewer.retrieval_instructions.as_deref()),
            ),
        ] {
            let Some(prompt) = prompt else { continue };
            let tokens = codex_utils_string::approx_token_count(prompt.trim());
            if tokens > limit {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "features.guardianv3.{key} is {tokens} estimated tokens, exceeding max_instruction_tokens = {limit}"
                    ),
                ));
            }
        }
    }
    Ok(Some(Arc::new(settings)))
}

/// 解析终端缩放重排配置。
fn resolve_terminal_resize_reflow_config(config_toml: &ConfigToml) -> TerminalResizeReflowConfig {
    let Some(tui) = config_toml.tui.as_ref() else {
        return TerminalResizeReflowConfig::default();
    };

    TerminalResizeReflowConfig {
        max_rows: match tui.terminal_resize_reflow_max_rows {
            Some(0) => TerminalResizeReflowMaxRows::Disabled,
            Some(rows) => TerminalResizeReflowMaxRows::Limit(rows),
            None => TerminalResizeReflowMaxRows::Auto,
        },
    }
}

/// 提取 code_mode 功能的详细配置（若为配置表形式）。
fn code_mode_toml_config(features: Option<&FeaturesToml>) -> Option<&CodeModeConfigToml> {
    match features?.code_mode.as_ref()? {
        FeatureToml::Enabled(_) => None,
        FeatureToml::Config(config) => Some(config),
    }
}

/// 提取 multi_agent_v2 功能的详细配置（若为配置表形式）。
fn multi_agent_v2_toml_config(features: Option<&FeaturesToml>) -> Option<&MultiAgentV2ConfigToml> {
    match features?.multi_agent_v2.as_ref()? {
        FeatureToml::Enabled(_) => None,
        FeatureToml::Config(config) => Some(config),
    }
}

/// 提取 token_budget 功能的详细配置（若为配置表形式）。
fn token_budget_toml_config(features: Option<&FeaturesToml>) -> Option<&TokenBudgetConfigToml> {
    match features?.token_budget.as_ref()? {
        FeatureToml::Enabled(_) => None,
        FeatureToml::Config(config) => Some(config),
    }
}

/// 提取 current_time_reminder 功能的详细配置（若为配置表形式）。
fn current_time_reminder_toml_config(
    features: Option<&FeaturesToml>,
) -> Option<&CurrentTimeReminderConfigToml> {
    match features?.current_time_reminder.as_ref()? {
        FeatureToml::Enabled(_) => None,
        FeatureToml::Config(config) => Some(config),
    }
}

/// 提取 network_proxy 功能的详细配置（若为配置表形式）。
fn network_proxy_toml_config(features: Option<&FeaturesToml>) -> Option<&NetworkProxyConfigToml> {
    match features?.network_proxy.as_ref()? {
        FeatureToml::Enabled(_) => None,
        FeatureToml::Config(config) => Some(config),
    }
}

/// 仅用于引导阶段的解析器，服务于云配置的获取。
///
/// 在云配置包可用之前调用。最终的 [`Config`] 加载会在所有配置层都就绪后，解析有效的功能取值。
pub fn resolve_bootstrap_respect_system_proxy(
    cfg: &ConfigToml,
    feature_requirements: Option<&Sourced<FeatureRequirementsToml>>,
) -> std::io::Result<bool> {
    resolve_bootstrap_http_client_factory(cfg, feature_requirements)
        .map(|factory| factory.outbound_proxy_policy() == OutboundProxyPolicy::RespectSystemProxy)
}

/// 为初始云配置引导解析认证路由设置。
pub fn resolve_bootstrap_auth_route_config(
    cfg: &ConfigToml,
    feature_requirements: Option<&Sourced<FeatureRequirementsToml>>,
) -> std::io::Result<AuthRouteConfig> {
    resolve_bootstrap_http_client_factory(cfg, feature_requirements)
        .map(AuthRouteConfig::from_http_client_factory)
}

/// 为最终 [`Config`] 加载之前运行的启动工作，解析共享的 HTTP 路由。
pub fn resolve_bootstrap_http_client_factory(
    cfg: &ConfigToml,
    feature_requirements: Option<&Sourced<FeatureRequirementsToml>>,
) -> std::io::Result<HttpClientFactory> {
    let configured_features = Features::from_sources(
        FeatureConfigSource {
            features: cfg.features.as_ref(),
            experimental_use_unified_exec_tool: cfg.experimental_use_unified_exec_tool,
        },
        FeatureConfigSource::default(),
        FeatureOverrides::default(),
    );
    let features =
        ManagedFeatures::from_configured(configured_features, feature_requirements.cloned())?;
    let outbound_proxy_policy = if features.enabled(Feature::RespectSystemProxy) {
        OutboundProxyPolicy::RespectSystemProxy
    } else {
        OutboundProxyPolicy::ReqwestDefault
    };
    let mut factory = HttpClientFactory::new(outbound_proxy_policy);
    if outbound_proxy_policy == OutboundProxyPolicy::ReqwestDefault
        && features.enabled(Feature::SystemProxyFallback)
    {
        factory = factory.with_system_proxy_fallback();
    }
    Ok(factory)
}

/// 为单轮请求解析最终网页搜索模式，综合考虑偏好、提供方能力、约束与完全访问权限。
pub(crate) fn resolve_web_search_mode_for_turn(
    web_search_mode: &Constrained<WebSearchMode>,
    web_search_mode_was_explicit: bool,
    permission_profile: &PermissionProfile,
    provider_capabilities: ProviderCapabilities,
) -> WebSearchMode {
    let preferred = web_search_mode.value();
    let is_allowed = |mode: WebSearchMode| {
        let provider_supports_mode = match mode {
            WebSearchMode::Live | WebSearchMode::Indexed => {
                provider_capabilities.external_web_access
            }
            WebSearchMode::Cached | WebSearchMode::Disabled => true,
        };

        provider_supports_mode && web_search_mode.can_set(&mode).is_ok()
    };

    let full_access_promotes_to_live = matches!(permission_profile, PermissionProfile::Disabled)
        && match preferred {
            WebSearchMode::Cached | WebSearchMode::Live => true,
            WebSearchMode::Indexed => {
                !web_search_mode_was_explicit
                    && web_search_mode.can_set(&WebSearchMode::Cached).is_ok()
            }
            WebSearchMode::Disabled => false,
        };
    if full_access_promotes_to_live && is_allowed(WebSearchMode::Live) {
        return WebSearchMode::Live;
    }
    if is_allowed(preferred) {
        return preferred;
    }
    for mode in [
        WebSearchMode::Cached,
        WebSearchMode::Live,
        WebSearchMode::Disabled,
    ] {
        if is_allowed(mode) {
            return mode;
        }
    }

    WebSearchMode::Disabled
}

/// 校验多智能体 V2 的等待超时取值位于硬性上下限之内。
fn validate_multi_agent_v2_wait_timeout(label: &str, value: i64) -> std::io::Result<()> {
    if value < HARD_MIN_MULTI_AGENT_V2_TIMEOUT_MS {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{label} must be at least {HARD_MIN_MULTI_AGENT_V2_TIMEOUT_MS}"),
        ));
    }
    if value > HARD_MAX_MULTI_AGENT_V2_TIMEOUT_MS {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{label} must be at most {HARD_MAX_MULTI_AGENT_V2_TIMEOUT_MS}"),
        ));
    }
    Ok(())
}

/// 校验多智能体 V2 的工具命名空间：非空、无首尾空白、字符合法、长度受限且不是保留命名空间。
fn validate_multi_agent_v2_tool_namespace(namespace: Option<&str>) -> std::io::Result<()> {
    const LABEL: &str = "features.multi_agent_v2.tool_namespace";
    const MAX_LEN: usize = 64;
    const RESERVED_RESPONSES_NAMESPACES: &[&str] = &[
        "api_tool",
        "browser",
        "computer",
        "container",
        "file_search",
        "functions",
        ImageGenerationSettings::NAMESPACE,
        "multi_tool_use",
        "python",
        "python_user_visible",
        "submodel_delegator",
        "terminal",
        "tool_search",
        "web",
    ];

    let Some(namespace) = namespace else {
        return Ok(());
    };
    if namespace.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{LABEL} must not be empty"),
        ));
    }
    if namespace.trim() != namespace {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{LABEL} must not have leading or trailing whitespace"),
        ));
    }
    if !namespace
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{LABEL} must match ^[a-zA-Z0-9_-]+$"),
        ));
    }
    if namespace.chars().count() > MAX_LEN {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{LABEL} must be at most {MAX_LEN} characters"),
        ));
    }
    if namespace == "mcp"
        || namespace.starts_with("mcp__")
        || RESERVED_RESPONSES_NAMESPACES.contains(&namespace)
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{LABEL} uses a reserved namespace: {namespace}"),
        ));
    }

    Ok(())
}

impl Config {
    /// 测试专用：基于基础配置与覆盖项加载配置。
    #[cfg(test)]
    async fn load_from_base_config_with_overrides(
        cfg: ConfigToml,
        overrides: ConfigOverrides,
        codex_home: AbsolutePathBuf,
    ) -> std::io::Result<Self> {
        // 注意：测试中会忽略 requirements.toml 的强制要求。
        let config_layer_stack = ConfigLayerStack::default();
        Self::load_config_with_layer_stack(
            LOCAL_FS.as_ref(),
            cfg,
            overrides,
            codex_home,
            config_layer_stack,
        )
        .await
    }

    /// 基于配置、覆盖项与配置层栈，完成校验、要求应用与最终 [`Config`] 的构造。
    pub(crate) fn load_config_with_layer_stack(
        fs: &dyn ExecutorFileSystem,
        mut cfg: ConfigToml,
        overrides: ConfigOverrides,
        codex_home: AbsolutePathBuf,
        config_layer_stack: ConfigLayerStack,
    ) -> BoxFuture<'_, std::io::Result<Self>> {
        // 避免庞大的 future 占用较小的测试线程栈，并让各调用方共享其 poll 代码。
        async move {
        config_layer_stack.validate_project_mitm_profiles()?;
        if cfg.experimental_thread_store_endpoint.is_some() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "`experimental_thread_store_endpoint` is no longer supported; remove it from config.toml",
            ));
        }

        validate_model_providers(&cfg.model_providers)
            .map_err(|message| std::io::Error::new(std::io::ErrorKind::InvalidInput, message))?;
        for (slot, dial) in cfg.tui.iter().flat_map(|tui| &tui.quick_dials) {
            if !matches!(slot.as_bytes(), [b'0'..=b'9']) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("tui.presets.{slot}: slot must be a single digit from 0 to 9"),
                ));
            }
            dial.validate().map_err(|reason| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("tui.presets.{slot}: {reason}"),
                )
            })?;
        }
        if cfg.model_post_turn_compact_threshold_percent.is_some_and(|percent| percent > 100) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "model_post_turn_compact_threshold_percent must be between 0 and 100",
            ));
        }
        let async_compaction_threshold_percent = cfg.features.as_ref()
            .and_then(|features| features.async_compaction.as_ref())
            .and_then(|feature| match feature {
                FeatureToml::Enabled(_) => None,
                FeatureToml::Config(config) => config.model_async_compact_threshold_percent,
            })
            .unwrap_or(DEFAULT_ASYNC_COMPACTION_THRESHOLD_PERCENT);
        if !(1..=100).contains(&async_compaction_threshold_percent) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "model_async_compact_threshold_percent must be between 1 and 100",
            ));
        }
        if let Some(responses_api_metadata) = cfg.responses_api_metadata.as_ref() {
            validate_extra_metadata(responses_api_metadata.iter()).map_err(|message| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, message)
            })?;
        }
        validate_managed_developer_instructions(
            config_layer_stack
                .requirements()
                .additional_developer_instructions
                .as_ref(),
        )?;
        let orchestrator = cfg.orchestrator.as_ref();
        let cloud_skill_enabled = cfg
            .cloud
            .as_ref()
            .and_then(|cloud| cloud.skills.as_ref())
            .and_then(|skills| skills.enabled)
            .unwrap_or(true);
        let orchestrator_mcp_enabled =
            resolve_feature_enabled(orchestrator.and_then(|value| value.mcp.as_ref()));
        let mut startup_warnings = config_layer_stack
            .startup_warnings()
            .unwrap_or_default()
            .to_vec();
        let configured_sqlite_home = cfg.sqlite_home.clone();
        requirements::apply_to_config(
            &mut cfg,
            config_layer_stack.requirements(),
            &mut startup_warnings,
        );
        // 即使没有配置任何覆盖，打包的默认值也会提供一个 URL。
        let chatgpt_base_url_is_explicit =
            config_layer_stack.requirements().chatgpt_base_url.is_some()
                || config_layer_stack
                    .layers_high_to_low()
                    .find(|layer| layer.config.get("chatgpt_base_url").is_some())
                    .map_or(cfg.chatgpt_base_url.is_some(), |layer| {
                        !matches!(layer.name, ConfigLayerSource::PackagedDefaults { .. })
                    });
        // 解构每个字段，确保 ConfigRequirements 新增的字段要么在上面被应用，要么在构造最终 Config 时被处理。
        let ConfigRequirements {
            allowed_login_methods: _,
            allowed_chatgpt_workspaces: _,
            cli_auth_credentials_store,
            chatgpt_base_url: _,
            sqlite_home: _,
            unsafe_enforce_sqlite_journal_mode,
            log_dir: _,
            model_catalog_json: _,
            model_provider: _,
            model_providers: _,
            check_for_update_on_startup: _,
            allow_login_shell: _,
            feedback: _,
            otel: _,
            approval_policy: mut constrained_approval_policy,
            approvals_reviewer: mut constrained_approvals_reviewer,
            auto_review_required_models: _,
            permission_profile: mut constrained_permission_profile,
            windows_sandbox_mode: mut constrained_windows_sandbox_mode,
            web_search_mode: mut constrained_web_search_mode,
            allow_managed_hooks_only: _,
            allow_appshots: _,
            allow_remote_control: _,
            computer_use: _,
            feature_requirements,
            managed_hooks: _,
            mcp_servers,
            plugins: _,
            marketplaces: _,
            exec_policy: _,
            enforce_residency,
            network: network_requirements,
            application: _,
            filesystem: filesystem_requirements,
            additional_developer_instructions: _,
            guardian_policy_config_source: _,
            guardian_extra_policy_source: _,
        } = config_layer_stack.requirements().clone();

        // 完整解构 ConfigOverrides，确保所有覆盖项都被应用。
        let ConfigOverrides {
            model,
            review_model: override_review_model,
            cwd,
            approval_policy: approval_policy_override,
            approvals_reviewer: approvals_reviewer_override,
            sandbox_mode,
            permission_profile,
            default_permissions: default_permissions_override,
            persisted_permission_profile_id,
            persisted_permission_profile,
            model_provider,
            service_tier: service_tier_override,
            codex_self_exe,
            codex_linux_sandbox_exe,
            main_execve_wrapper_exe: _,
            base_instructions,
            developer_instructions,
            personality,
            compact_prompt,
            show_raw_agent_reasoning,
            tools_web_search_request: override_tools_web_search_request,
            ephemeral,
            bypass_hook_trust,
            additional_writable_roots,
            workspace_roots: workspace_roots_override,
        } = overrides;
        let bypass_hook_trust = bypass_hook_trust.unwrap_or_default();

        if bypass_hook_trust {
            startup_warnings.push(
                "`--dangerously-bypass-hook-trust` is enabled. Enabled hooks may run without review for this invocation."
                    .to_string(),
            );
        }

        if sandbox_mode.is_some() && permission_profile.is_some() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "`sandbox_mode` and `permission_profile` overrides cannot both be set",
            ));
        }
        if sandbox_mode.is_some() && default_permissions_override.is_some() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "`sandbox_mode` and `default_permissions` overrides cannot both be set",
            ));
        }
        if permission_profile.is_some() && default_permissions_override.is_some() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "`permission_profile` and `default_permissions` overrides cannot both be set",
            ));
        }
        if let Some(profile) = cfg.profile.as_deref() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "legacy `profile = \"{profile}\"` config is no longer supported; use `--profile {profile}` with `{profile}.config.toml` instead"
                ),
            ));
        }

        let tool_suggest = resolve_tool_suggest_config(&cfg, &config_layer_stack);
        let feature_overrides = FeatureOverrides {
            web_search_request: override_tools_web_search_request,
        };

        let mut configured_features = Features::from_sources(
            FeatureConfigSource {
                features: cfg.features.as_ref(),
                experimental_use_unified_exec_tool: cfg.experimental_use_unified_exec_tool,
            },
            FeatureConfigSource {
                ..Default::default()
            },
            feature_overrides,
        );
        if cfg.agents.as_ref().and_then(|agents| agents.enabled) == Some(true)
            && !configured_features.enabled(Feature::Collab)
            && managed_features::project_overrides_legacy_subagent_opt_out(&config_layer_stack)
        {
            configured_features.enable(Feature::Collab);
        }
        let runtime_auth_mode = managed_features::resolve_runtime_auth_mode(
            &cfg, feature_requirements.as_ref(),
        )?;
        let features = ManagedFeatures::from_configured_with_warnings(
            configured_features,
            feature_requirements,
            &mut startup_warnings,
        )?;
        if let Some(FeatureToml::Config(guardian)) = cfg
            .features
            .as_ref()
            .and_then(|features| features.guardianv2.as_ref())
            && guardian.async_classifier_mode.is_some()
        {
            startup_warnings.push(
                "`[features.guardianv2].async_classifier_mode` is deprecated and ignored. Async classification always uses conversations; remove this setting from config.toml or profile configuration files.".to_owned(),
            );
        }
        let mcp_enterprise_managed_auth = McpEnterpriseManagedAuthConfig::resolve(
            &config_layer_stack,
            cfg.mcp_enterprise_managed_auth.as_ref(),
            &cfg.mcp_servers,
            features.enabled(Feature::UseXaa),
        )?;
        let non_prefixed_mcp_tool_servers = if features.enabled(Feature::NonPrefixedMcpToolNames) {
            cfg.features
                .as_ref()
                .and_then(|features| features.non_prefixed_mcp_tool_names.as_ref())
                .and_then(|feature| match feature {
                    FeatureToml::Enabled(_) => None,
                    FeatureToml::Config(config) => config.server_names.clone(),
                })
        } else {
            None
        };
        let respect_system_proxy = features.enabled(Feature::RespectSystemProxy);
        let enable_network_proxy = features.enabled(Feature::NetworkProxy);
        let allow_mxc =
            cfg.windows.as_ref().and_then(|windows| windows.allow_mxc) != Some(false);
        if !allow_mxc && resolve_windows_sandbox_mode(&cfg) == Some(WindowsSandboxModeToml::Mxc) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "windows.sandbox = \"mxc\" is not allowed when windows.allow_mxc = false",
            ));
        }
        let PreparedWindowsSandboxConfig {
            mode: windows_sandbox_mode,
            sandbox_type: windows_sandbox_type,
            level: windows_sandbox_level,
        } = prepare_windows_sandbox_config(
            resolve_windows_sandbox_mode(&cfg),
            WindowsSandboxLevel::from_features(&features),
            &mut constrained_windows_sandbox_mode,
            &mut startup_warnings,
        )?;
        let resolved_cwd = AbsolutePathBuf::try_from(normalize_for_native_workdir({
            use std::env;

            match cwd {
                None => {
                    tracing::info!("cwd not set, using current dir");
                    env::current_dir()?
                }
                Some(p) if p.is_absolute() => p,
                Some(p) => {
                    // 相对于当前工作目录解析相对路径。
                    tracing::info!("cwd is relative, resolving against current dir");
                    let mut current = env::current_dir()?;
                    current.push(p);
                    current
                }
            }
        }))?;
        let requested_additional_writable_roots: Vec<AbsolutePathBuf> = additional_writable_roots
            .into_iter()
            .map(|path| AbsolutePathBuf::resolve_path_against_base(path, resolved_cwd.as_path()))
            .collect();
        let repo_root = resolve_root_git_project_for_trust(fs, &resolved_cwd).await;
        let active_project = cfg
            .get_active_project(
                resolved_cwd.as_path(),
                repo_root.as_ref().map(AbsolutePathBuf::as_path),
            )
            .unwrap_or(ProjectConfig { trust_level: None });
        let permission_config = resolve_permission_config(
            &config_layer_stack,
            &cfg,
            sandbox_mode,
        );
        let requirements_toml = config_layer_stack.requirements_toml();
        let restore_persisted_profile = sandbox_mode.is_none()
            && permission_profile.is_none()
            && default_permissions_override.is_none()
            && persisted_permission_profile_id.is_none();
        let persisted_read_only = restore_persisted_profile
            && persisted_permission_profile
                .as_ref()
                .is_some_and(|profile| *profile == PermissionProfile::read_only());
        if persisted_read_only
            && !permission_profile_is_allowed(
                &config_layer_stack,
                BUILT_IN_READ_ONLY_PROFILE,
                &PermissionProfile::read_only(),
            )
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "The saved read-only permission profile is disallowed by requirements. Select a permission profile explicitly to continue.",
            ));
        }
        let persisted_permission_profile = persisted_permission_profile.filter(|profile| {
            restore_persisted_profile
                && (persisted_read_only || requirements_toml.allowed_permission_profiles.is_none())
                // 由执行器持有的强制执行方式与已物化的授权不是可移植的线程默认值。
                // 在保留拒绝规则之前先拒绝原始模式。
                && !matches!(profile, PermissionProfile::External { .. })
                && !profile.file_system_sandbox_policy().entries.iter().any(|entry| {
                    entry.access.can_read()
                        && matches!(entry.path, FileSystemPath::Path { .. } | FileSystemPath::GlobPattern { .. })
                })
                && permission_profile_catalog::permission_profile_satisfies_requirements(
                    &config_layer_stack,
                    profile,
                )
        });
        let persisted_permission_profile_id = if sandbox_mode.is_some()
            || permission_profile.is_some()
            || default_permissions_override.is_some()
        {
            None
        } else {
            persisted_permission_profile_id.as_deref()
        };
        let permission_path_context = ConfigPathContext::new(
            PathConvention::native(),
            Some(PathUri::from_abs_path(&resolved_cwd)),
            AbsolutePathBufGuard::home_directory()
                .and_then(|home| PathUri::from_host_native_path(home).ok()),
        );
        let effective_permission_selection = resolve_effective_permission_selection(
            cfg.permissions.as_ref(),
            default_permissions_override.as_deref(),
            persisted_permission_profile_id.map(|profile_id| (profile_id, &permission_path_context)),
            cfg.default_permissions.as_deref(),
            requirements_toml,
            &mut startup_warnings,
        )?;
        if effective_permission_selection.has_profiles()
            && !matches!(
                permission_config,
                Some(PermissionConfig::Legacy { .. })
            )
            && effective_permission_selection.selected_profile_id.is_none()
            && !effective_permission_selection.requirements_force_profile_selection
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "config defines `[permissions]` profiles but does not set `default_permissions`",
            ));
        }

        let mut memories = cfg.memories.clone().unwrap_or_default();
        // 全新的配置没有需要保留或预热的 V1 上下文，可直接使用 V2。
        // 保留显式选择与过渡期的退出设置，并在 IO 错误时保持失败即关闭。
        if features.enabled(Feature::MemoryTool)
            && memories.version.is_none()
            && memories.dual_write != Some(false)
            && matches!(
                tokio::fs::try_exists(codex_home.join(MemoryVersion::V1.directory_name())).await,
                Ok(false)
            )
        {
            memories.version = Some(MemoryVersion::V2);
        }
        let memories_config: MemoriesConfig = memories.into();
        let memories_root = codex_home.join(memories_config.version.directory_name());

        let profiles_are_active = effective_permission_selection.profiles_are_active(
            default_permissions_override.as_deref(),
            permission_config,
        );
        let prefer_mxc = features.enabled(Feature::PreferMxc)
            && config_allows_mxc(
                &constrained_windows_sandbox_mode,
                &effective_permission_selection,
                profiles_are_active,
                permission_profile.as_ref(),
                network_requirements.as_ref(),
                &cfg,
                enable_network_proxy,
            )?
            && codex_sandboxing::windows_mxc_available();
        let local_windows_sandbox_type =
            resolve_windows_sandbox_type(windows_sandbox_type, prefer_mxc);
        let legacy_windows_sandbox_level = windows_sandbox_level_for_legacy_checks(
            local_windows_sandbox_type,
            windows_sandbox_level,
        );
        let explicit_permission_profile_mode = effective_permission_selection
            .persisted_profile_id_was_provided
            || default_permissions_override.is_some()
            || matches!(
                permission_config,
                Some(PermissionConfig::Named { .. })
            );
        let custom_permission_profiles = permission_profile_catalog_from_permissions(
            &config_layer_stack,
            effective_permission_selection.profiles.as_ref(),
            &permission_path_context,
        )?
        .into_iter()
        .filter(|profile| !is_builtin_permission_profile_name(&profile.id))
        .collect();
        let using_implicit_builtin_profile = !effective_permission_selection
            .persisted_profile_id_was_provided
            && permission_config.is_none()
            && effective_permission_selection.selected_profile_id.is_none();
        let should_seed_legacy_workspace_roots = effective_permission_selection
            .selected_profile_id
            .is_none()
            && matches!(
                permission_config,
                None | Some(PermissionConfig::Legacy { .. })
            );
        let legacy_workspace_roots_explicit = should_seed_legacy_workspace_roots
            && cfg
                .sandbox_workspace_write
                .as_ref()
                .is_some_and(|sandbox_workspace_write| {
                    !sandbox_workspace_write.writable_roots.is_empty()
                });
        let workspace_roots_explicit = workspace_roots_override.is_some()
            || !requested_additional_writable_roots.is_empty()
            || legacy_workspace_roots_explicit;
        let mut workspace_roots = match workspace_roots_override {
            Some(workspace_roots) => workspace_roots,
            None => {
                let mut workspace_roots = vec![resolved_cwd.clone()];
                workspace_roots.extend(requested_additional_writable_roots.clone());
                if should_seed_legacy_workspace_roots
                    && let Some(sandbox_workspace_write) = cfg.sandbox_workspace_write.as_ref()
                {
                    workspace_roots.extend(sandbox_workspace_write.writable_roots.clone());
                }
                workspace_roots
            }
        };
        dedupe_absolute_paths(&mut workspace_roots);
        let (
            mut configured_network_proxy_config,
            mut permission_profile,
            mut file_system_sandbox_policy,
            mut active_permission_profile,
            mut profile_workspace_roots,
        ) = if let Some(permission_profile) = permission_profile {
            let (file_system_sandbox_policy, _network_sandbox_policy) =
                permission_profile.to_runtime_permissions();
            let configured_network_proxy_config =
                if profile_allows_configured_network_proxy(&permission_profile)
                    && profiles_are_active
                {
                    // PermissionProfile 携带的是生效的网络沙箱标志，而非已配置的代理/允许列表策略。
                    // 保留该配置，使生效的配置可以往返而不扩大网络行为。
                    let default_permissions = effective_permission_selection
                        .selected_profile_id
                        .unwrap_or_else(|| {
                            default_builtin_permission_profile_name(
                                &active_project,
                                legacy_windows_sandbox_level,
                            )
                        });
                    network_proxy_config_for_profile_selection(
                        effective_permission_selection.profiles.as_ref(),
                        default_permissions,
                    )?
                } else {
                    NetworkProxyConfig::default()
                };
            (
                configured_network_proxy_config,
                permission_profile,
                file_system_sandbox_policy,
                None,
                Vec::new(),
            )
        } else if profiles_are_active {
            let default_permissions = effective_permission_selection
                .selected_profile_id
                .unwrap_or_else(|| {
                    default_builtin_permission_profile_name(
                        &active_project,
                        legacy_windows_sandbox_level,
                    )
                });
            let builtin_workspace_write_settings = if using_implicit_builtin_profile {
                cfg.sandbox_workspace_write.as_ref().map(|settings| WorkspaceWriteSettings {
                    writable_roots: settings.writable_roots.iter().map(PathUri::from_abs_path).collect(),
                    network_access: settings.network_access,
                    exclude_tmpdir_env_var: settings.exclude_tmpdir_env_var,
                    exclude_slash_tmp: settings.exclude_slash_tmp,
                })
            } else {
                None
            };
            let configured_network_proxy_config = network_proxy_config_for_profile_selection(
                effective_permission_selection.profiles.as_ref(),
                default_permissions,
            )?;
            let CompiledPermissionProfile {
                permission_profile,
                workspace_roots: configured_workspace_roots,
            } = compile_permission_profile(
                effective_permission_selection.profiles.as_ref(),
                default_permissions,
                &permission_path_context,
                builtin_workspace_write_settings.as_ref(),
                &mut startup_warnings,
            )?;
            let file_system_sandbox_policy = permission_profile.file_system_sandbox_policy();
            let active_permission_profile = if using_implicit_builtin_profile
                && default_permissions == BUILT_IN_WORKSPACE_PROFILE
                && cfg.sandbox_workspace_write.is_some()
            {
                // 隐式内置配置会保留旧版 `[sandbox_workspace_write]` 的自定义项，
                // 而显式选择 `:workspace` 则有意忽略这些旧版设置。
                // 当这样做会丢失根目录、网络或 tmp 设置时，不要宣称存在可重新选择的生效配置。
                None
            } else {
                let selected_profile_extends = cfg
                    .permissions
                    .as_ref()
                    .and_then(|permissions| permissions.entries.get(default_permissions))
                    .and_then(|profile| profile.extends.clone());
                Some(ActivePermissionProfile {
                    id: default_permissions.to_string(),
                    extends: selected_profile_extends,
                })
            };
            (
                configured_network_proxy_config,
                permission_profile,
                file_system_sandbox_policy,
                active_permission_profile,
                configured_workspace_roots,
            )
        } else {
            let configured_network_proxy_config = NetworkProxyConfig::default();
            let mut permission_profile = if let Some(PermissionConfig::Legacy { mode, workspace_write }) = permission_config {
                translate_legacy_permissions(
                    mode,
                    workspace_write,
                    Platform::native(),
                    legacy_windows_sandbox_level,
                )
            } else {
                cfg.derive_permission_profile(
                    sandbox_mode,
                    legacy_windows_sandbox_level,
                    Some(&active_project),
                    Some(&constrained_permission_profile),
                )
                .await
            };
            // 上面由旧版推导出的配置预期都能表示为 `SandboxPolicy`。
            // 此保护用于在未来的改动使该分支推导出带有仅拆分语义的配置时
            // （例如带例外的根目录写入，或无法表示为工作区写入根目录的写入），保持旧有的安全回退行为。
            if let Err(err) = permission_profile.to_legacy_sandbox_policy(resolved_cwd.as_path()) {
                tracing::warn!(
                    error = %err,
                    "derived permission profile cannot be represented as a legacy sandbox policy; falling back to read-only"
                );
                permission_profile = PermissionProfile::read_only();
            }
            let (file_system_sandbox_policy, _network_sandbox_policy) =
                permission_profile.to_runtime_permissions();
            (
                configured_network_proxy_config,
                permission_profile,
                file_system_sandbox_policy,
                None,
                Vec::new(),
            )
        };
        if let Some(saved) = persisted_permission_profile {
            // 规范的只读恢复可以移除写权限，但不会替换当前配置中更窄的读取允许列表。
            let saved = if persisted_read_only
                && (!file_system_sandbox_policy.has_full_disk_read_access()
                    || matches!(permission_profile, PermissionProfile::External { .. }))
            {
                permission_profile.intersect_with_read_only().ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "Could not restore the saved read-only permission profile under external enforcement. Select a permission profile explicitly to continue.",
                    )
                })?
            } else {
                saved
            };
            let (mut saved_file_system, saved_network) = saved.to_runtime_permissions();
            saved_file_system.preserve_deny_read_restrictions_from(&file_system_sandbox_policy);
            let restored = PermissionProfile::from_runtime_permissions_with_enforcement(
                saved.enforcement(),
                &saved_file_system,
                saved_network,
            );
            if permission_profile_catalog::permission_profile_satisfies_requirements(
                &config_layer_stack,
                &restored,
            ) {
                permission_profile = restored;
                file_system_sandbox_policy = saved_file_system;
                if persisted_read_only {
                    configured_network_proxy_config = NetworkProxyConfig::default();
                }
                active_permission_profile = None;
                profile_workspace_roots.clear();
            }
        }
        let prepared_network = PreparedNetworkConfig::from_inputs(NetworkConfigInputs {
            configured_proxy: configured_network_proxy_config,
            feature_enabled: enable_network_proxy,
            features: cfg.features.as_ref(),
            candidate_permission_profile: &permission_profile,
            credential_broker_base_url: cfg.openai_base_url.as_deref(),
        });
        if cfg.approval_policy == Some(AskForApproval::UnlessTrusted) {
            return Err(std::io::Error::new(
                ErrorKind::InvalidData,
                UnsupportedUntrustedApprovalPolicyError,
            ));
        }
        let approval_policy_was_explicit =
            approval_policy_override.is_some() || cfg.approval_policy.is_some();
        let mut approval_policy = approval_policy_override
            .or(cfg.approval_policy)
            .unwrap_or_else(|| {
                if active_project.is_trusted() {
                    AskForApproval::OnRequest
                } else if active_project.is_untrusted() {
                    AskForApproval::UnlessTrusted
                } else {
                    AskForApproval::default()
                }
            });
        if !approval_policy_was_explicit
            && let Err(err) = constrained_approval_policy.can_set(&approval_policy)
        {
            tracing::warn!(
                error = %err,
                "default approval policy is disallowed by requirements; falling back to required default"
            );
            approval_policy = constrained_approval_policy.value();
        }
        let approvals_reviewer_was_explicit =
            approvals_reviewer_override.is_some() || cfg.approvals_reviewer.is_some();
        let mut approvals_reviewer = approvals_reviewer_override
            .or(cfg.approvals_reviewer)
            .unwrap_or(ApprovalsReviewer::User);
        let requested_approvals_reviewer = approvals_reviewer;
        if !approvals_reviewer_was_explicit
            && let Err(err) = constrained_approvals_reviewer.can_set(&approvals_reviewer)
        {
            tracing::warn!(
                error = %err,
                "default approvals reviewer is disallowed by requirements; falling back to required default"
            );
            approvals_reviewer = constrained_approvals_reviewer.value();
        }
        let web_search_mode = resolve_web_search_mode(&cfg, &features, &constrained_web_search_mode);
        let web_search_config = resolve_web_search_config(&cfg);
        let experimental_request_user_input_enabled =
            resolve_experimental_request_user_input_enabled(&cfg);
        let update_plan_enabled = resolve_update_plan_enabled(&cfg);
        let response_process_mode = cfg.responses.as_ref().and_then(|responses| responses.process_mode);
        let response_process_mode = response_process_mode.unwrap_or_default();
        let tool_registry = ToolRegistryConfig {
            error_on_tool_collisions: cfg
                .features
                .as_ref()
                .and_then(|features| features.tool_registry.as_ref())
                .and_then(|config| config.error_on_tool_collisions)
                .unwrap_or_default(),
            turn_metadata_includes_tool_info: cfg
                .features
                .as_ref()
                .and_then(|features| features.tool_registry.as_ref())
                .and_then(|config| config.turn_metadata_includes_tool_info)
                .unwrap_or_default(),
        };
        let code_mode = resolve_code_mode_config(&cfg);
        let multi_agent_v2 = resolve_multi_agent_v2_config(&cfg);
        let token_budget = resolve_token_budget_config(&cfg, &features)?;
        let rollout_budget = resolve_rollout_budget_config(&cfg, &features)?;
        let current_time_reminder = resolve_current_time_reminder_config(&cfg, &features)?;
        let sleep_tool_mode = cfg
            .features
            .as_ref()
            .and_then(|features| features.sleep_tool.as_ref())
            .and_then(|feature| match feature {
                FeatureToml::Enabled(_) => None,
                FeatureToml::Config(config) => config.mode,
            })
            .unwrap_or_default();
        let terminal_resize_reflow = resolve_terminal_resize_reflow_config(&cfg);

        let agent_roles =
            load_agent_roles(fs, &cfg, &config_layer_stack, &mut startup_warnings).await?;

        let openai_base_url = cfg
            .openai_base_url
            .clone()
            .filter(|value| !value.is_empty());

        let mut model_providers =
            merge_configured_model_providers(built_in_model_providers(openai_base_url), cfg.model_providers)
                .map_err(|message| std::io::Error::new(std::io::ErrorKind::InvalidData, message))?;

        if let Some(provider) = model_providers.get_mut(GCP_PROVIDER_ID) {
            apply_default_gcp_auth(provider, &resolved_cwd);
        }

        let model_provider_id = config_layer_stack.required_model_provider().map(str::to_string)
            .or(model_provider)
            .or(cfg.model_provider)
            .unwrap_or_else(|| "openai".to_string());
        let model_provider = model_providers
            .get(&model_provider_id)
            .ok_or_else(|| {
                let message = if model_provider_id == LEGACY_OLLAMA_CHAT_PROVIDER_ID {
                    OLLAMA_CHAT_PROVIDER_REMOVED_ERROR.to_string()
                } else {
                    format!("Model provider `{model_provider_id}` not found")
                };
                std::io::Error::new(std::io::ErrorKind::NotFound, message)
            })?
            .clone();

        let shell_environment_policy = ShellEnvironmentPolicy::from(cfg.shell_environment_policy);
        let allow_login_shell = cfg.allow_login_shell.unwrap_or(true);

        let history = cfg.history.unwrap_or_default();
        let rollout_trace = cfg.rollout_trace.unwrap_or_default();
        let defaults = TraceCaptureLimits::default();
        let rollout_trace_limits = TraceCaptureLimits {
            max_payload_bytes: rollout_trace.max_payload_bytes.unwrap_or(defaults.max_payload_bytes),
            max_bytes: rollout_trace.max_bytes.unwrap_or(defaults.max_bytes),
        };

        if multi_agent_v2.max_concurrent_threads_per_session == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "features.multi_agent_v2.max_concurrent_threads_per_session must be at least 1",
            ));
        }
        validate_multi_agent_v2_wait_timeout(
            "features.multi_agent_v2.min_wait_timeout_ms",
            multi_agent_v2.min_wait_timeout_ms,
        )?;
        validate_multi_agent_v2_wait_timeout(
            "features.multi_agent_v2.max_wait_timeout_ms",
            multi_agent_v2.max_wait_timeout_ms,
        )?;
        validate_multi_agent_v2_wait_timeout(
            "features.multi_agent_v2.default_wait_timeout_ms",
            multi_agent_v2.default_wait_timeout_ms,
        )?;
        if multi_agent_v2.min_wait_timeout_ms > multi_agent_v2.max_wait_timeout_ms {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "features.multi_agent_v2.min_wait_timeout_ms must be at most features.multi_agent_v2.max_wait_timeout_ms",
            ));
        }
        if multi_agent_v2.default_wait_timeout_ms < multi_agent_v2.min_wait_timeout_ms {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "features.multi_agent_v2.default_wait_timeout_ms must be at least features.multi_agent_v2.min_wait_timeout_ms",
            ));
        }
        if multi_agent_v2.default_wait_timeout_ms > multi_agent_v2.max_wait_timeout_ms {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "features.multi_agent_v2.default_wait_timeout_ms must be at most features.multi_agent_v2.max_wait_timeout_ms",
            ));
        }
        validate_multi_agent_v2_tool_namespace(multi_agent_v2.tool_namespace.as_deref())?;
        let agents_enabled = cfg
            .agents
            .as_ref()
            .and_then(|agents| agents.enabled)
            .unwrap_or(true);
        let agent_max_threads = cfg
            .agents
            .as_ref()
            .and_then(|agents| agents.max_concurrent_threads_per_session);
        if agent_max_threads == Some(0) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "agents.max_concurrent_threads_per_session must be at least 1",
            ));
        }
        let agent_max_depth = cfg
            .agents
            .as_ref()
            .and_then(|agents| agents.max_depth)
            .unwrap_or(DEFAULT_AGENT_MAX_DEPTH);
        let agent_default_subagent_model = cfg
            .agents
            .as_ref()
            .and_then(|agents| agents.default_subagent_model.clone());
        let agent_default_subagent_reasoning_effort = cfg
            .agents
            .as_ref()
            .and_then(|agents| agents.default_subagent_reasoning_effort.clone());
        let agent_interrupt_message_enabled = cfg
            .agents
            .as_ref()
            .and_then(|agents| agents.interrupt_message)
            .unwrap_or(true);
        let background_terminal_max_timeout = cfg
            .background_terminal_max_timeout
            .unwrap_or(DEFAULT_MAX_BACKGROUND_TERMINAL_TIMEOUT_MS)
            .max(MIN_EMPTY_YIELD_TIME_MS);
        let thread_unload_delay =
            Duration::from_secs(cfg.thread_unload_delay_secs.unwrap_or(/*default*/ 60));
        if std::time::Instant::now()
            .checked_add(thread_unload_delay)
            .is_none()
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "thread_unload_delay_secs is too large",
            ));
        }

        let ghost_snapshot = {
            let mut config = GhostSnapshotConfig::default();
            if let Some(ghost_snapshot) = cfg.ghost_snapshot.as_ref()
                && let Some(ignore_over_bytes) = ghost_snapshot.ignore_large_untracked_files
            {
                config.ignore_large_untracked_files = if ignore_over_bytes > 0 {
                    Some(ignore_over_bytes)
                } else {
                    None
                };
            }
            if let Some(ghost_snapshot) = cfg.ghost_snapshot.as_ref()
                && let Some(threshold) = ghost_snapshot.ignore_large_untracked_dirs
            {
                config.ignore_large_untracked_dirs =
                    if threshold > 0 { Some(threshold) } else { None };
            }
            if let Some(ghost_snapshot) = cfg.ghost_snapshot.as_ref()
                && let Some(disable_warnings) = ghost_snapshot.disable_warnings
            {
                config.disable_warnings = disable_warnings;
            }
            config
        };

        let forced_chatgpt_workspace_id = cfg
            .forced_chatgpt_workspace_id
            .clone()
            .map(codex_config::config_toml::ForcedChatgptWorkspaceIds::into_vec)
            .map(|values| {
                values
                    .into_iter()
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
                    .collect::<Vec<_>>()
            })
            .filter(|values| !values.is_empty());

        let forced_login_method = cfg.forced_login_method;

        let model = model.or(cfg.model);
        let notices = cfg.notice.unwrap_or_default();
        let service_tier = match service_tier_override {
            Some(Some(service_tier)) => Some(service_tier),
            Some(None) => Some(SERVICE_TIER_DEFAULT_REQUEST_VALUE.to_string()),
            None => cfg.service_tier,
        };
        let service_tier = service_tier.and_then(|service_tier| {
            match ServiceTier::from_request_value(&service_tier) {
                Some(ServiceTier::Fast) => features
                    .enabled(Feature::FastMode)
                    .then(|| ServiceTier::Fast.request_value().to_string()),
                Some(ServiceTier::Flex) => Some(ServiceTier::Flex.request_value().to_string()),
                None if service_tier == "ultrafast" => features
                    .enabled(Feature::UltrafastMode)
                    .then_some(service_tier),
                None => Some(service_tier),
            }
        });

        let compact_prompt = compact_prompt.or(cfg.compact_prompt).and_then(|value| {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        });

        // 若指定了文件，则从文件加载基础指令覆盖。相对路径基于有效的 cwd 解析，
        // 使其行为与其他类路径的配置值一致。
        let model_instructions_path = cfg.model_instructions_file.as_ref();
        let file_base_instructions = Self::try_read_non_empty_file(
            fs,
            model_instructions_path,
            "model instructions file",
        )
        .await?;
        let base_instructions = base_instructions
            .or(file_base_instructions)
            .or(cfg.instructions.clone());
        let base_instructions_provenance = base_instructions
            .as_ref()
            .map(|_| BaseInstructionsProvenance::Custom);
        let developer_instructions = developer_instructions.or(cfg.developer_instructions);
        let include_permissions_instructions = cfg.include_permissions_instructions.unwrap_or(true);
        let include_apps_instructions = cfg.include_apps_instructions.unwrap_or(true);
        let include_collaboration_mode_instructions =
            cfg.include_collaboration_mode_instructions.unwrap_or(true);
        let include_skill_instructions = cfg
            .skills
            .as_ref()
            .and_then(|skills| skills.include_instructions)
            .unwrap_or(true);
        let skill_max_context_tokens = cfg
            .skills
            .as_ref()
            .and_then(|skills| skills.max_context_tokens);
        let include_environment_context = cfg.include_environment_context.unwrap_or(true);
        let include_environment_context_time = cfg.include_environment_context_time.unwrap_or(true);
        let (guardian_policy_config, guardian_extra_policy) = resolve_guardian_policy_text(
            config_layer_stack.requirements_toml(), cfg.auto_review.as_ref(),
        );
        let guardian_transcript_mode = cfg
            .features
            .as_ref()
            .and_then(|features| features.guardianv2.as_ref())
            .and_then(|feature| match feature {
                FeatureToml::Config(config) => config.transcript_mode,
                FeatureToml::Enabled(_) => None,
            })
            .unwrap_or_default();
        let resolve_elastic_budget = |named_sections: Option<&BTreeMap<String, codex_features::GuardianElasticSectionConfigToml>>, prefix: &str| {
                let sections = named_sections.filter(|sections| !sections.is_empty())
                    .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData,
                        format!("{prefix}_elastic_sections is required when {prefix}_elastic_budgeting is enabled")))?;
                let mut policy = codex_guardian_context::ElasticBudgetConfig::default();
                for (name, limits) in sections {
                    let section = codex_guardian_context::ElasticSection::deserialize(name.as_str().into_deserializer())
                        .map_err(|error: serde::de::value::Error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
                    if section == codex_guardian_context::ElasticSection::TranscriptSelectedExecResults {
                        if prefix == "async" {
                            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "transcript_selected_exec_results is only supported for sync elastic budgeting"));
                        }
                        if limits.nested_tool_names.is_empty() || limits.nested_tool_names.iter().any(|name| name.trim().is_empty()) {
                            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,
                                "transcript_selected_exec_results requires nonempty nested_tool_names"));
                        }
                        policy.selected_exec_tool_names.clone_from(&limits.nested_tool_names);
                    } else if !limits.nested_tool_names.is_empty() {
                        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,
                            format!("nested_tool_names is only supported for transcript_selected_exec_results, found in {name}")));
                    }
                    let mut section_limits = codex_guardian_context::ElasticSectionLimits::new(
                        limits.min_total_section_tokens,
                        limits.max_section_entry_tokens,
                    ).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
                    if let Some(maximum) = limits.max_total_section_tokens {
                        section_limits = section_limits.with_max_total_section_tokens(maximum)
                            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
                    }
                    if policy.sections.insert(section, section_limits).is_some() {
                        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,
                            format!("duplicate {prefix}_elastic_sections section: {name}")));
                    }
                }
                policy.validate().map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
                Ok::<_, std::io::Error>(policy)
            };
        let guardian = cfg.features.as_ref()
            .and_then(|features| features.guardianv2.as_ref())
            .and_then(|feature| match feature {
                FeatureToml::Config(guardian) => Some(guardian),
                FeatureToml::Enabled(_) => None,
            });
        let guardian_sync_elastic_budget = guardian
            .filter(|guardian| guardian.sync_elastic_budgeting == Some(true))
            .map(|guardian| resolve_elastic_budget(guardian.sync_elastic_sections.as_ref(), "sync"))
            .transpose()?;
        let guardian_async_elastic_budget = guardian
            .filter(|guardian| guardian.async_elastic_budgeting == Some(true))
            .map(|guardian| resolve_elastic_budget(guardian.async_elastic_sections.as_ref(), "async"))
            .transpose()?;
        let guardian_conversation_history_prompt = cfg.auto_review.as_ref().and_then(|auto_review| {
            normalize_guardian_policy_config(
                auto_review.experimental_conversation_history_prompt.as_deref(),
            )
        });
        let guardian_conversation_history_max_output_tokens = cfg
            .auto_review
            .as_ref()
            .and_then(|auto_review| auto_review.conversation_history_max_output_tokens);
        let personality = personality.or(cfg.personality);

        let experimental_compact_prompt_path = cfg.experimental_compact_prompt_file.as_ref();
        let file_compact_prompt = Self::try_read_non_empty_file(
            fs,
            experimental_compact_prompt_path,
            "experimental compact prompt file",
        )
        .await?;
        let compact_prompt = compact_prompt.or(file_compact_prompt);
        let review_model = override_review_model.or(cfg.review_model);

        let check_for_update_on_startup = cfg.check_for_update_on_startup.unwrap_or(true);
        let model_catalog = load_model_catalog(cfg.model_catalog_json.clone())?;

        let log_dir = cfg
            .log_dir
            .as_ref()
            .map(AbsolutePathBuf::to_path_buf)
            .unwrap_or_else(|| codex_home.join("log").to_path_buf());
        let sqlite_home_env = resolve_sqlite_home_env(&resolved_cwd);
        requirements::push_sqlite_home_env_override_warning(
            configured_sqlite_home.as_ref(),
            sqlite_home_env.as_deref(),
            config_layer_stack.requirements().sqlite_home.as_ref(),
            &mut startup_warnings,
        );
        let sqlite_home = cfg
            .sqlite_home
            .as_ref()
            .cloned()
            .or(sqlite_home_env)
            .unwrap_or_else(|| codex_home.clone());
        let enforce_delete_on_nfs =
            unsafe_enforce_sqlite_journal_mode.is_some_and(|required| required.value);
        let mut sqlite = codex_state::SqliteConfig::from_sqlite_home_with_nfs_enforcement(
            sqlite_home,
            enforce_delete_on_nfs,
        );
        let requirements = config_layer_stack.requirements_toml();
        if cfg.log_dir.is_some() && requirements.sqlite_home.is_none() {
            sqlite = sqlite.with_local_logs_home(log_dir.clone());
        }
        let original_permission_profile = permission_profile.clone();
        apply_requirement_constrained_value(
            "approval_policy",
            approval_policy,
            &mut constrained_approval_policy,
            &mut startup_warnings,
        )?;
        if let Some(Sourced {
            value: filesystem_requirements,
            source: filesystem_requirements_source,
        }) = filesystem_requirements.as_ref()
            && !filesystem_requirements.deny_read.is_empty()
        {
            let requirement_source = filesystem_requirements_source.clone();
            constrained_permission_profile
                .value
                .add_validator(move |permission_profile| {
                    validate_permission_profile_for_deny_read(
                        permission_profile,
                        &requirement_source,
                    )
                })
                .map_err(std::io::Error::from)?;
        }
        apply_requirement_constrained_value(
            "approvals_reviewer",
            approvals_reviewer,
            &mut constrained_approvals_reviewer,
            &mut startup_warnings,
        )?;
        let permission_profile_was_constrained = apply_requirement_constrained_value(
            "permission_profile",
            permission_profile,
            &mut constrained_permission_profile,
            &mut startup_warnings,
        )?;
        if permission_profile_was_constrained
            && sandbox_mode_requirement_for_permission_profile(&original_permission_profile)
                == SandboxModeRequirement::DangerFullAccess
            && constrained_permission_profile.get() == &PermissionProfile::read_only()
            && constrained_approval_policy.value() == AskForApproval::Never
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "`approval_policy = \"never\"` cannot be used because requirements do not allow `sandbox_mode = \"danger-full-access\"`; Codex would fall back to read-only permissions with approvals disabled. Choose an `approval_policy` based on what you need, such as `on-request`, or choose an allowed sandbox mode.",
            ));
        }
        if permission_profile_was_constrained {
            // 要求强制回退之后，所选配置已不再描述有效权限。
            active_permission_profile = None;
            profile_workspace_roots.clear();
        }
        apply_requirement_constrained_value(
            "web_search_mode",
            web_search_mode,
            &mut constrained_web_search_mode,
            &mut startup_warnings,
        )?;
        let web_search_mode_was_explicit =
            cfg.web_search == Some(constrained_web_search_mode.value());

        let mcp_servers = constrain_mcp_servers(cfg.mcp_servers.clone(), mcp_servers.as_ref())
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{e}")))?;

        let network_permission_profile = constrained_permission_profile.get().clone();
        let network = build_network_proxy_spec(
            prepared_network.configured_proxy,
            network_requirements,
            &network_permission_profile,
            &shell_environment_policy.r#set,
            &features,
            cfg.features.as_ref(),
        )?;
        let mut helper_readable_roots: Vec<_> = std::env::var_os("PATH")
            .as_deref()
            .and_then(|path| permissions::active_arg0_helper_dir(&codex_home, path))
            .into_iter()
            .collect();
        if features.enabled(Feature::MemoryTool) && memories_config.use_memories {
            helper_readable_roots.push(memories_root);
        }
        let effective_permission_profile = constrained_permission_profile.value.get().clone();
        let (mut effective_file_system_sandbox_policy, effective_network_sandbox_policy) =
            effective_permission_profile.to_runtime_permissions();
        if effective_permission_profile != original_permission_profile {
            effective_file_system_sandbox_policy
                .preserve_deny_read_restrictions_from(&file_system_sandbox_policy);
        }
        let managed_deny_read_policy = filesystem_requirements
            .as_ref()
            .filter(|Sourced { value, .. }| !value.deny_read.is_empty())
            .map(|Sourced { value, .. }| -> std::io::Result<_> {
                let mut policy = FileSystemSandboxPolicy::restricted(Vec::new());
                value.apply_to_policy(&mut policy, codex_utils_path_uri::PathConvention::native())?;
                Ok(Arc::new(policy))
            })
            .transpose()?;
        if let Some(managed_deny_read_policy) = managed_deny_read_policy.as_ref() {
            effective_file_system_sandbox_policy
                .preserve_deny_read_restrictions_from(managed_deny_read_policy);
        }
        let effective_file_system_sandbox_policy = effective_file_system_sandbox_policy
            .with_additional_readable_roots(resolved_cwd.as_path(), &helper_readable_roots);
        let effective_permission_profile = PermissionProfile::from_runtime_permissions_with_enforcement(
            effective_permission_profile.enforcement(),
            &effective_file_system_sandbox_policy,
            effective_network_sandbox_policy,
        );
        constrained_permission_profile
            .value
            .set(effective_permission_profile)
            .map_err(std::io::Error::from)?;
        if let Some(Sourced {
            source: requirement_source,
            ..
        }) = filesystem_requirements.as_ref()
            && let Some(managed_file_system_policy) = managed_deny_read_policy.as_ref()
        {
            let cwd = PathUri::from_abs_path(&resolved_cwd);
            let user_home_dir = PathUri::from_host_native_path("~").ok();
            let temporary_directories = std::env::var_os("TMPDIR")
                .filter(|path| !path.is_empty())
                .and_then(|path| AbsolutePathBuf::from_absolute_path(PathBuf::from(path)).ok())
                .map(PathUri::from)
                .into_iter()
                .collect::<Vec<_>>();
            let context = FileSystemSandboxPolicyContext {
                cwd: &cwd,
                workspace_roots: std::slice::from_ref(&cwd),
                user_home_dir: user_home_dir.as_ref(),
                temporary_directories: Some(&temporary_directories),
            };
            let validator = DenyReadValidator::new(managed_file_system_policy, &context)
                .map_err(std::io::Error::other)?;
            let requirement_source = requirement_source.clone();
            constrained_permission_profile
                .value
                .add_validator(move |permission_profile| {
                    let mut file_system_policy = permission_profile.file_system_sandbox_policy();
                    // 在共享的 URI 检查之前，保留原生转换边界。
                    // 强制条目都是 Deny 条目，因此其标识保持不变。
                    file_system_policy.entries.retain_mut(|entry| {
                        if entry.access.can_read()
                            && let FileSystemPath::Path { path } = &mut entry.path
                        {
                            let Ok(native_path) = path.to_abs_path() else {
                                return false;
                            };
                            *path = PathUri::from(native_path);
                        }
                        true
                    });
                    let context = FileSystemSandboxPolicyContext {
                        cwd: &cwd,
                        workspace_roots: std::slice::from_ref(&cwd),
                        user_home_dir: user_home_dir.as_ref(),
                        temporary_directories: Some(&temporary_directories),
                    };
                    validator.validate(&file_system_policy, &context).map_err(|violation| {
                        let candidate = match violation {
                            DenyReadViolation::MissingRequiredDeny => "missing managed deny".to_string(),
                            DenyReadViolation::ReadablePath(path) => path.to_abs_path().map_or_else(
                                |_| path.to_string(),
                                |path| path.to_string_lossy().into_owned(),
                            ),
                        };
                        ConstraintError::InvalidValue {
                            field_name: "permissions.filesystem",
                            candidate,
                            allowed: "all managed deny_read restrictions".to_string(),
                            requirement_source: requirement_source.clone(),
                        }
                    })
                })
                .map_err(std::io::Error::from)?;
        }

        let permission_profile_state = PermissionProfileState::from_constrained_active_profile(
            constrained_permission_profile.value,
            active_permission_profile,
            profile_workspace_roots,
        )
        .map_err(std::io::Error::from)?;
        let otel = otel::resolve_config(cfg.otel.unwrap_or_default(), &mut startup_warnings);
        let mut config = Self {
            plugins: cfg.plugins,
            prefer_mxc,
            model,
            daybreak_enabled: cfg.daybreak.unwrap_or(false),
            service_tier,
            review_model,
            model_context_window: cfg.model_context_window,
            model_auto_compact_token_limit: cfg.model_auto_compact_token_limit,
            model_auto_compact_token_limit_scope: cfg
                .model_auto_compact_token_limit_scope
                .unwrap_or_default(),
            model_post_turn_compact_threshold_percent: cfg
                .model_post_turn_compact_threshold_percent
                .unwrap_or_default(),
            async_compaction_threshold_percent,
            model_provider_id,
            model_provider,
            guardian_model_provider: None,
            cwd: resolved_cwd,
            workspace_roots: workspace_roots.clone(),
            workspace_roots_explicit,
            startup_warnings,
            permissions: Permissions {
                approval_policy: constrained_approval_policy.value,
                permission_profile_state,
                managed_deny_read_policy,
                workspace_roots,
                network,
                allow_login_shell,
                shell_environment_policy,
                windows_sandbox_mode,
                windows_sandbox_type,
            },
            explicit_permission_profile_mode,
            custom_permission_profiles,
            approvals_reviewer: constrained_approvals_reviewer.value(),
            requested_approvals_reviewer: (requested_approvals_reviewer
                != constrained_approvals_reviewer.value())
            .then_some(requested_approvals_reviewer),
            enforce_residency: enforce_residency.value,
            notify: cfg.notify,
            base_instructions,
            base_instructions_provenance,
            personality,
            developer_instructions,
            compact_prompt,
            include_permissions_instructions,
            include_apps_instructions,
            include_collaboration_mode_instructions,
            include_skill_instructions,
            skill_max_context_tokens,
            cloud_skill_enabled,
            orchestrator_mcp_enabled,
            include_environment_context,
            include_environment_context_time,
            // config.toml 省略了 "_mode"，因为它是配置文件。但在代码中 "_mode" 很重要，
            // 用于区分模式与存储实现。
            cli_auth_credentials_store_mode: match cli_auth_credentials_store {
                Some(required) => required.value,
                None => resolve_cli_auth_credentials_store_mode(
                    cfg.cli_auth_credentials_store.unwrap_or_default(),
                    env!("CARGO_PKG_VERSION"),
                ),
            },
            mcp_servers,
            non_prefixed_mcp_tool_servers,
            mcp_enterprise_managed_auth,
            // config.toml 省略了 "_mode"，因为它是配置文件。但在代码中 "_mode" 很重要，
            // 用于区分模式与存储实现。
            mcp_oauth_credentials_store_mode: resolve_mcp_oauth_credentials_store_mode(
                cfg.mcp_oauth_credentials_store.unwrap_or_default(),
                env!("CARGO_PKG_VERSION"),
            ),
            mcp_oauth_callback_port: cfg.mcp_oauth_callback_port,
            mcp_oauth_callback_url: cfg.mcp_oauth_callback_url.clone(),
            mcp_optional_startup_grace: cfg
                .mcp_optional_startup_grace_ms
                .map(Duration::from_millis)
                .unwrap_or(DEFAULT_OPTIONAL_MCP_STARTUP_GRACE),
            model_providers,
            project_doc_max_bytes: cfg.project_doc_max_bytes.unwrap_or(AGENTS_MD_MAX_BYTES),
            project_doc_fallback_filenames: cfg
                .project_doc_fallback_filenames
                .unwrap_or_default()
                .into_iter()
                .filter_map(|name| {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_string())
                    }
                })
                .collect(),
            tool_output_token_limit: cfg.tool_output_token_limit,
            agents_enabled,
            agent_max_threads,
            agent_default_subagent_model,
            agent_default_subagent_reasoning_effort,
            agent_max_depth,
            agent_roles,
            max_goal_token_budget: cfg
                .goals
                .as_ref()
                .and_then(|goals| goals.max_goal_token_budget)
                .map(|max_goal_token_budget| {
                    i64::try_from(max_goal_token_budget.get()).map_err(|_| {
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            "goals.max_goal_token_budget exceeds the maximum supported token budget",
                        )
                    })
                })
                .transpose()?,
            memories: memories_config,
            agent_interrupt_message_enabled,
            codex_home,
            sqlite,
            log_dir,
            config_layer_stack,
            application_network_policy: Default::default(),
            application_auth_route_config: None,
            history,
            rollout_trace_limits,
            ephemeral: ephemeral.unwrap_or_default(),
            allow_persistent_dynamic_tool_updates: false,
            extra_config: None,
            bypass_hook_trust,
            file_opener: cfg.file_opener.unwrap_or(UriBasedFileOpener::VsCode),
            mcp_launch_cwds: Arc::default(),
            codex_self_exe,
            codex_linux_sandbox_exe,
            main_execve_wrapper_exe: None,
            zsh_path: None,

            hide_agent_reasoning: cfg.hide_agent_reasoning.unwrap_or(false),
            show_raw_agent_reasoning: cfg
                .show_raw_agent_reasoning
                .or(show_raw_agent_reasoning)
                .unwrap_or(false),
            guardian_policy_config,
            guardian_policy_revision: 0,
            guardian_extra_policy,
            guardian_policy_template: None,
            guardian_transcript_mode,
            guardian_v3: resolve_guardian_v3_config(cfg.features.and_then(|features| features.guardianv3))?,
            guardian_sync_elastic_budget,
            guardian_async_elastic_budget,
            guardian_conversation_history_prompt,
            guardian_conversation_history_max_output_tokens,
            guardian_review_timeout: cfg
                .auto_review
                .as_ref()
                .and_then(|auto_review| auto_review.timeout_ms)
                .map_or(Some(codex_guardian_reviewer::REVIEW_TIMEOUT), |timeout_ms| {
                    (timeout_ms != 0).then(|| Duration::from_millis(u64::from(timeout_ms)))
                }),
            guardian_circuit_break_action: cfg
                .auto_review
                .as_ref()
                .and_then(|auto_review| auto_review.circuit_break_action)
                .unwrap_or_default(),
            model_reasoning_effort: cfg.model_reasoning_effort,
            plan_mode_reasoning_effort: cfg.plan_mode_reasoning_effort,
            model_reasoning_summary: cfg.model_reasoning_summary,
            model_catalog,
            model_verbosity: cfg.model_verbosity,
            chatgpt_base_url_is_explicit,
            chatgpt_base_url: cfg
                .chatgpt_base_url
                .unwrap_or_else(|| DEFAULT_CHATGPT_BASE_URL.to_string()),
            respect_system_proxy,
            apps_mcp_product_sku: cfg.apps_mcp_product_sku.clone(),
            responses_api_metadata: cfg.responses_api_metadata.unwrap_or_default(),
            realtime_audio: cfg
                .audio
                .map_or_else(RealtimeAudioConfig::default, |audio| RealtimeAudioConfig {
                    microphone: audio.microphone,
                    microphone_channel: audio.microphone_channel,
                    speaker: audio.speaker,
                }),
            experimental_realtime_ws_base_url: cfg.experimental_realtime_ws_base_url,
            experimental_realtime_webrtc_call_base_url: cfg
                .experimental_realtime_webrtc_call_base_url,
            experimental_realtime_ws_model: cfg.experimental_realtime_ws_model,
            realtime: cfg
                .realtime
                .map_or_else(RealtimeConfig::default, |realtime| {
                    let defaults = RealtimeConfig::default();
                    RealtimeConfig {
                        version: realtime.version.unwrap_or(defaults.version),
                        session_type: realtime.session_type.unwrap_or(defaults.session_type),
                        transport: realtime.transport.unwrap_or(defaults.transport),
                    }
                }),
            experimental_realtime_ws_backend_prompt: cfg.experimental_realtime_ws_backend_prompt,
            experimental_realtime_ws_startup_context: cfg.experimental_realtime_ws_startup_context,
            experimental_realtime_start_instructions: cfg.experimental_realtime_start_instructions,
            experimental_thread_store: thread_store_config(cfg.experimental_thread_store),
            forced_chatgpt_workspace_id,
            forced_login_method,
            web_search_mode: constrained_web_search_mode.value,
            web_search_mode_was_explicit,
            web_search_config,
            experimental_request_user_input_enabled,
            update_plan_enabled,
            tool_registry,
            response_process_mode,
            code_mode,
            background_terminal_max_timeout,
            thread_unload_delay,
            ghost_snapshot,
            multi_agent_v2,
            token_budget,
            token_budget_startup_config: None,
            rollout_budget,
            current_time_reminder,
            sleep_tool_mode,
            runtime_auth_mode,
            features,
            runtime_feature_defaults: BTreeMap::new(),
            suppress_unstable_features_warning: cfg
                .suppress_unstable_features_warning
                .unwrap_or(false),
            active_project,
            notices,
            check_for_update_on_startup,
            disable_paste_burst: cfg
                .tui
                .as_ref()
                .and_then(|tui| tui.disable_paste_burst)
                .or(cfg.disable_paste_burst)
                .unwrap_or(false),
            analytics_enabled: cfg.analytics.as_ref().and_then(|a| a.enabled),
            feedback_enabled: cfg
                .feedback
                .as_ref()
                .and_then(|feedback| feedback.enabled)
                .unwrap_or(true),
            tool_suggest,
            tui_notifications: cfg
                .tui
                .as_ref()
                .map(|t| t.notification_settings.clone())
                .unwrap_or_default(),
            animations: cfg.tui.as_ref().map(|t| t.animations).unwrap_or(true),
            tui_effects: cfg.tui.as_ref().map(|t| t.effects).unwrap_or_default(),
            tui_rendering: cfg.tui.as_ref().map(|t| t.rendering).unwrap_or_default(),
            show_tooltips: cfg.tui.as_ref().map(|t| t.show_tooltips).unwrap_or(true),
            tui_show_server_version_notice: cfg
                .tui
                .as_ref()
                .map(|t| t.show_server_version_notice)
                .unwrap_or(true),
            tui_auto_recap: cfg.tui.as_ref().map(|t| t.auto_recap).unwrap_or(/*default*/ true),
            model_availability_nux: cfg
                .tui
                .as_ref()
                .map(|t| t.model_availability_nux.clone())
                .unwrap_or_default(),
            tui_question_esc_back: cfg.tui.as_ref().map(|t| t.question_esc_back).unwrap_or(true),
            tui_vim_mode_default: cfg
                .tui
                .as_ref()
                .map(|t| t.vim_mode_default)
                .unwrap_or(false),
            tui_raw_output_mode: cfg
                .tui
                .as_ref()
                .map(|t| t.raw_output_mode)
                .unwrap_or(false),
            tui_collapse_turn_details: cfg.tui.as_ref().is_none_or(|tui| tui.collapse_turn_details),
            tui_fullscreen_transcript: cfg
                .tui
                .as_ref()
                .is_none_or(|tui| tui.fullscreen_transcript),
            tui_sidebar_width_percent: cfg.tui.as_ref().and_then(|tui| tui.sidebar_width_percent),
            tui_mouse_scroll_speed: cfg.tui.as_ref().and_then(|tui| tui.mouse_scroll_speed),
            tui_copy_on_select: cfg
                .tui
                .as_ref()
                .map(|tui| tui.copy_on_select)
                .unwrap_or_default(),
            tui_copy_on_select_clear_selection: cfg
                .tui
                .as_ref()
                .is_some_and(|tui| tui.copy_on_select_clear_selection),
            tui_right_click_paste: cfg
                .tui
                .as_ref()
                .map(|tui| tui.right_click_paste)
                .unwrap_or_default(),
            tui_alternate_screen: cfg
                .tui
                .as_ref()
                .map(|t| t.alternate_screen)
                .unwrap_or_default(),
            tui_status_line: cfg.tui.as_ref().and_then(|t| t.status_line.clone()),
            tui_status_line_provider: cfg.tui.as_ref().and_then(|t| t.status_line_provider.clone()),
            tui_status_line_use_colors: cfg
                .tui
                .as_ref()
                .map(|t| t.status_line_use_colors)
                .unwrap_or(true),
            tui_terminal_title: cfg.tui.as_ref().and_then(|t| t.terminal_title.clone()),
            tui_theme: cfg.tui.as_ref().and_then(|t| t.theme.clone()),
            tui_pet: cfg.tui.as_ref().and_then(|t| t.pet.clone()),
            tui_pet_anchor: cfg
                .tui
                .as_ref()
                .map(|t| t.pet_anchor)
                .unwrap_or_default(),
            tui_session_picker_view: cfg
                .tui
                .as_ref()
                .and_then(|t| t.session_picker_view)
                .unwrap_or_default(),
            tui_agents_overview_grouping: cfg.tui.as_ref().map(|t| t.agents_overview_grouping).unwrap_or_default(),
            tui_resume_cwd: cfg.tui.as_ref().and_then(|t| t.resume_cwd),
            terminal_resize_reflow,
            tui_keymap: cfg
                .tui
                .as_ref()
                .map(|t| t.keymap.clone())
                .unwrap_or_default(),
            tui_quick_dials: cfg
                .tui
                .as_ref()
                .map(|t| t.quick_dials.clone())
                .unwrap_or_default(),
            otel,
        };
        if let Some(message) = config.credential_masking_warning(config.permissions.permission_profile()) {
            tracing::warn!("{message}");
            config.startup_warnings.push(message.to_string());
        }
        Ok(config)
        }
        .boxed()
    }

    /// 若 `path` 为 `Some`，则尝试读取该路径的文件，并以去除首尾空白的 `String` 返回其内容。
    /// 若文件为空，或为 `Some` 但无法读取，则返回 `Err`。
    async fn try_read_non_empty_file(
        fs: &dyn ExecutorFileSystem,
        path: Option<&AbsolutePathBuf>,
        context: &str,
    ) -> std::io::Result<Option<String>> {
        let Some(path) = path else {
            return Ok(None);
        };

        let path_uri = PathUri::from_abs_path(path);
        let contents = fs
            .read_file_text(&path_uri, ReadFileOptions::default(), /*sandbox*/ None)
            .await
            .map_err(|e| {
                std::io::Error::new(
                    e.kind(),
                    format!("failed to read {context} {}: {e}", path.display()),
                )
            })?;

        let s = contents.trim().to_string();
        if s.is_empty() {
            Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{context} is empty: {}", path.display()),
            ))
        } else {
            Ok(Some(s))
        }
    }

    /// 启用或关闭非提权的 Windows 沙箱。
    pub fn set_windows_sandbox_enabled(&mut self, value: bool) {
        self.permissions.windows_sandbox_mode = if value {
            Some(WindowsSandboxModeToml::Unelevated)
        } else if matches!(
            self.permissions.windows_sandbox_mode,
            Some(WindowsSandboxModeToml::Unelevated)
        ) {
            None
        } else {
            self.permissions.windows_sandbox_mode
        };
    }

    /// 启用或关闭提权的 Windows 沙箱。
    pub fn set_windows_elevated_sandbox_enabled(&mut self, value: bool) {
        self.permissions.windows_sandbox_mode = if value {
            Some(WindowsSandboxModeToml::Elevated)
        } else if matches!(
            self.permissions.windows_sandbox_mode,
            Some(WindowsSandboxModeToml::Elevated)
        ) {
            None
        } else {
            self.permissions.windows_sandbox_mode
        };
    }

    /// 托管的网络要求是否生效（沙箱未被禁用且存在网络要求）。
    pub fn managed_network_requirements_enabled(&self) -> bool {
        !matches!(
            self.permissions.permission_profile(),
            PermissionProfile::Disabled
        ) && self.config_layer_stack.requirements().network.is_some()
    }

    /// 从有效配置与托管要求中解析命名权限配置。
    pub fn resolve_permission_profile(
        &self,
        profile_name: &str,
    ) -> std::io::Result<PermissionProfileToml> {
        let cfg =
            ConfigToml::try_from(self.config_layer_stack.effective_config()).map_err(|err| {
                std::io::Error::new(
                    ErrorKind::InvalidInput,
                    format!(
                        "failed to read effective config for selected permission profile: {err}"
                    ),
                )
            })?;
        let permissions = merge_managed_permission_profiles(
            cfg.permissions.as_ref(),
            self.config_layer_stack.requirements_toml(),
        )?
        .unwrap_or_default();

        permissions::resolve_permission_profile(&permissions, profile_name)
    }

    /// 为当前生效的权限配置构建网络代理规格。
    pub fn network_proxy_spec_for_active_permission_profile(
        &self,
        active_permission_profile: &ActivePermissionProfile,
        permission_profile: &PermissionProfile,
    ) -> std::io::Result<Option<NetworkProxySpec>> {
        let profile_allows_network_proxy =
            profile_allows_configured_network_proxy(permission_profile);
        let cfg =
            ConfigToml::try_from(self.config_layer_stack.effective_config()).map_err(|err| {
                std::io::Error::new(
                    ErrorKind::InvalidInput,
                    format!(
                        "failed to read effective config for selected permission profile: {err}"
                    ),
                )
            })?;
        let configured_network_proxy_config = if profile_allows_network_proxy {
            let permissions = merge_managed_permission_profiles(
                cfg.permissions.as_ref(),
                self.config_layer_stack.requirements_toml(),
            )?;
            network_proxy_config_for_profile_selection(
                permissions.as_ref(),
                active_permission_profile.id.as_str(),
            )?
        } else {
            NetworkProxyConfig::default()
        };
        let prepared_network = PreparedNetworkConfig::from_inputs(NetworkConfigInputs {
            configured_proxy: configured_network_proxy_config,
            feature_enabled: profile_allows_network_proxy
                && self.features.enabled(Feature::NetworkProxy),
            features: cfg.features.as_ref(),
            candidate_permission_profile: permission_profile,
            credential_broker_base_url: cfg.openai_base_url.as_deref(),
        });
        build_network_proxy_spec(
            prepared_network.configured_proxy,
            self.config_layer_stack.requirements().network.clone(),
            permission_profile,
            &self.permissions.shell_environment_policy.r#set,
            &self.features,
            cfg.features.as_ref(),
        )
    }

    /// 凭据遮蔽未生效时返回对应的警告信息；生效则返回 `None`。
    pub(crate) fn credential_masking_warning(
        &self,
        permission_profile: &PermissionProfile,
    ) -> Option<&'static str> {
        if !self.features.enabled(Feature::CredentialMasking) {
            return None;
        }
        // 即使托管要求让代理规格保持启用，会话在无沙箱执行时也会绕过已配置的代理。
        if matches!(permission_profile, PermissionProfile::Disabled) {
            return Some(
                "Credential masking is inactive because sandboxing is disabled. Commands will receive unmasked credentials. Select a sandboxed permission profile to use credential masking.",
            );
        }
        if self
            .permissions
            .network
            .as_ref()
            .is_some_and(NetworkProxySpec::credential_broker_enabled)
        {
            return None;
        }
        if self
            .permissions
            .network
            .as_ref()
            .is_some_and(NetworkProxySpec::enabled)
        {
            Some(
                "Credential masking is inactive because shell environment overrides contain conflicting case-insensitive provider keys. Commands will receive unmasked credentials. Remove the conflicting entries from `shell_environment_policy.set`.",
            )
        } else {
            Some(
                "Credential masking is inactive because the network proxy is disabled. Commands will receive unmasked credentials. Enable `features.network_proxy` or configure managed network requirements to use credential masking.",
            )
        }
    }

    /// 内置技能是否启用。
    pub fn bundled_skills_enabled(&self) -> bool {
        codex_config::bundled_skills_enabled_from_stack(&self.config_layer_stack)
    }

    /// 返回有效要求是否允许选择某个具体的权限配置。
    pub fn is_permission_profile_allowed(
        &self,
        profile_id: &str,
        permission_profile: &PermissionProfile,
    ) -> bool {
        permission_profile_is_allowed(&self.config_layer_stack, profile_id, permission_profile)
    }
}

/// 从托管要求中提取并规整 Guardian 策略配置。
fn guardian_policy_config_from_requirements(
    requirements_toml: &ConfigRequirementsToml,
) -> Option<String> {
    normalize_guardian_policy_config(requirements_toml.guardian_policy_config.as_deref())
}

/// 将托管的权限配置合并到用户配置中；同名冲突时报错。
fn merge_managed_permission_profiles(
    configured_permissions: Option<&PermissionsToml>,
    requirements_toml: &ConfigRequirementsToml,
) -> std::io::Result<Option<PermissionsToml>> {
    let managed_profiles = requirements_toml
        .permissions
        .as_ref()
        .map(|permissions| &permissions.profiles)
        .filter(|profiles| !profiles.is_empty());
    let Some(managed_profiles) = managed_profiles else {
        return Ok(configured_permissions.cloned());
    };

    let mut merged_permissions = configured_permissions.cloned().unwrap_or_default();
    for (profile_id, managed_profile) in managed_profiles {
        if merged_permissions.entries.contains_key(profile_id) {
            return Err(std::io::Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "requirements.toml permissions profile `{profile_id}` conflicts with a config-defined profile of the same name"
                ),
            ));
        }
        merged_permissions
            .entries
            .insert(profile_id.clone(), managed_profile.clone());
    }

    Ok(Some(merged_permissions))
}

/// 解析有效的权限配置选择：合并托管配置、校验目录、验证已保存的配置并确定所选配置标识。
fn resolve_effective_permission_selection<'a>(
    configured_profiles: Option<&PermissionsToml>,
    default_permissions_override: Option<&'a str>,
    persisted_profile_id: Option<(&'a str, &ConfigPathContext)>,
    configured_default_profile_id: Option<&'a str>,
    requirements_toml: &'a ConfigRequirementsToml,
    startup_warnings: &mut Vec<String>,
) -> std::io::Result<EffectivePermissionSelection<'a>> {
    let profiles = merge_managed_permission_profiles(configured_profiles, requirements_toml)?;
    validate_user_permission_profile_names(profiles.as_ref())?;
    validate_required_permission_profile_catalog(requirements_toml, profiles.as_ref())?;
    if let Some((profile_id, context)) = persisted_profile_id {
        compile_permission_profile(
            profiles.as_ref(),
            profile_id,
            context,
            /*workspace_write*/ None,
            &mut Vec::new(),
        )
        .map_err(|err| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "Could not load saved permission profile `{profile_id}`: {err}. Select a permission profile explicitly to continue."
                ),
            )
        })?;
    }
    let selected_profile_id = resolve_default_permissions(
        default_permissions_override.or(persisted_profile_id.map(|(profile_id, _)| profile_id)),
        configured_default_profile_id,
        requirements_toml,
        startup_warnings,
    )?;

    Ok(EffectivePermissionSelection {
        profiles,
        selected_profile_id,
        persisted_profile_id_was_provided: default_permissions_override.is_none()
            && persisted_profile_id.is_some(),
        requirements_force_profile_selection: requirements_toml
            .allowed_permission_profiles
            .is_some(),
    })
}

/// 解析默认权限配置：在托管要求限制允许的配置时，必要时回退到要求的默认配置并记录警告。
fn resolve_default_permissions<'a>(
    default_permissions_override: Option<&'a str>,
    configured_default_permissions: Option<&'a str>,
    requirements_toml: &'a ConfigRequirementsToml,
    startup_warnings: &mut Vec<String>,
) -> std::io::Result<Option<&'a str>> {
    let selected_permissions = default_permissions_override.or(configured_default_permissions);
    let Some(allowed_permission_profiles) = requirements_toml.allowed_permission_profiles.as_ref()
    else {
        return Ok(selected_permissions);
    };
    let Some(fallback_permissions) = requirements_toml
        .default_permissions
        .as_deref()
        .or_else(|| implicit_default_permissions(allowed_permission_profiles))
    else {
        return Err(std::io::Error::new(
            ErrorKind::InvalidInput,
            "requirements.toml default_permissions must be set unless allowed_permission_profiles allows both `:workspace` and `:read-only`",
        ));
    };

    match selected_permissions {
        None => Ok(Some(fallback_permissions)),
        Some(selected_permissions)
            if is_permission_allowed(allowed_permission_profiles, selected_permissions) =>
        {
            Ok(Some(selected_permissions))
        }
        Some(selected_permissions) => {
            startup_warnings.push(format!(
                "Configured value for `permission_profile` is disallowed by requirements; falling back from `{selected_permissions}` to required value `{fallback_permissions}`."
            ));
            Ok(Some(fallback_permissions))
        }
    }
}

/// 校验托管要求中的权限配置目录：引用的配置必须已定义，且默认配置必须被允许。
fn validate_required_permission_profile_catalog(
    requirements_toml: &ConfigRequirementsToml,
    available_permissions: Option<&PermissionsToml>,
) -> std::io::Result<()> {
    let is_known_profile = |profile_id: &str| {
        is_builtin_permission_profile_name(profile_id)
            || available_permissions
                .as_ref()
                .is_some_and(|permissions| permissions.entries.contains_key(profile_id))
    };

    let Some(allowed_permission_profiles) = requirements_toml.allowed_permission_profiles.as_ref()
    else {
        if requirements_toml.default_permissions.is_some() {
            return Err(std::io::Error::new(
                ErrorKind::InvalidInput,
                "requirements.toml default_permissions requires allowed_permission_profiles",
            ));
        }
        return Ok(());
    };
    for profile_id in allowed_permission_profiles.keys() {
        if !is_known_profile(profile_id) {
            return Err(std::io::Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "requirements.toml allowed_permission_profiles refers to undefined profile `{profile_id}`"
                ),
            ));
        }
    }

    let Some(default_permissions) = requirements_toml
        .default_permissions
        .as_deref()
        .or_else(|| implicit_default_permissions(allowed_permission_profiles))
    else {
        return Err(std::io::Error::new(
            ErrorKind::InvalidInput,
            "requirements.toml default_permissions must be set unless allowed_permission_profiles allows both `:workspace` and `:read-only`",
        ));
    };
    if !is_permission_allowed(allowed_permission_profiles, default_permissions) {
        return Err(std::io::Error::new(
            ErrorKind::InvalidInput,
            format!(
                "requirements.toml default_permissions `{default_permissions}` must be allowed by allowed_permission_profiles"
            ),
        ));
    }

    Ok(())
}

/// 当 `:workspace` 与 `:read-only` 都被允许时，隐式默认使用 `:workspace`。
fn implicit_default_permissions(
    allowed_permission_profiles: &BTreeMap<String, bool>,
) -> Option<&'static str> {
    (is_permission_allowed(allowed_permission_profiles, BUILT_IN_WORKSPACE_PROFILE)
        && is_permission_allowed(allowed_permission_profiles, BUILT_IN_READ_ONLY_PROFILE))
    .then_some(BUILT_IN_WORKSPACE_PROFILE)
}

/// 判断某个权限配置是否在允许列表中被允许（未列出则视为不允许）。
fn is_permission_allowed(
    allowed_permission_profiles: &BTreeMap<String, bool>,
    profile_id: &str,
) -> bool {
    allowed_permission_profiles
        .get(profile_id)
        .copied()
        .unwrap_or(false)
}

/// 规整 Guardian 策略配置：去除首尾空白，空值视为未设置。
fn normalize_guardian_policy_config(value: Option<&str>) -> Option<String> {
    value.and_then(|value| {
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    })
}

/// 返回 Codex 配置目录的路径，可通过 `CODEX_HOME` 环境变量指定；未设置时默认为 `~/.codex`。
///
/// - 若设置了 `CODEX_HOME`，其值必须存在且是一个目录。该值会被规范化，否则此函数返回 Err。
/// - 若未设置 `CODEX_HOME`，此函数不会验证该目录是否存在。
pub fn find_codex_home() -> std::io::Result<AbsolutePathBuf> {
    codex_utils_home_dir::find_codex_home()
}

/// 返回存放 Codex 日志的文件夹路径。不会验证该目录是否存在。
pub fn log_dir(cfg: &Config) -> std::io::Result<PathBuf> {
    Ok(cfg.log_dir.clone())
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "config_loader_tests.rs"]
mod config_loader_tests;

#[cfg(test)]
#[path = "runtime_auth_tests.rs"]
mod runtime_auth_tests;