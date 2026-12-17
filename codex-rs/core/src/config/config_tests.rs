// 配置加载的测试模块（本文件）：验证 Config::load_from_base_config_with_overrides 的各类行为，
// 包括 TOML 解析、默认值、校验、权限档案、MCP、网络代理、模型 provider 等。

use crate::config::edit::ConfigEdit;                   // 配置编辑（单个编辑操作）
use crate::config::edit::ConfigEditsBuilder;           // 配置编辑构建器
use crate::config::edit::apply_blocking;               // 阻塞式应用编辑
use crate::context::ContextualUserFragment;            // 上下文用户片段 trait
use crate::plugins::plugins_manager_for_config;        // 按配置构造插件管理器
use crate::session::multi_agents::resolve_usage_hints; // 解析多 agent 用量提示
use assert_matches::assert_matches;                    // 模式匹配断言宏
use codex_config::CONFIG_TOML_FILE;                    // 配置文件名（config.toml）
use codex_config::ConfigLayerEntry;                    // 配置层条目
use codex_config::ConfigLayerSource;                   // 配置层来源
use codex_config::ConfigLayerStack;                    // 配置层栈
use codex_config::McpServerCommandMatcher;             // MCP 服务器命令匹配器（托管要求）
use codex_config::McpServerDisabledReason;             // MCP 服务器被禁用原因
use codex_config::McpServerIdentity;                   // MCP 服务器身份
use codex_config::McpServerRequirement;                // MCP 服务器要求
use codex_config::McpServerValueMatcher;               // MCP 服务器值匹配器
use codex_config::ProfileV2Name;                       // profile-v2 名称
use codex_config::RequirementSource;                   // 要求来源
use codex_config::Sourced;                             // 带来源的值
use codex_config::config_toml::AgentRoleToml;          // agent 角色 TOML
use codex_config::config_toml::AgentsToml;             // agents TOML
use codex_config::config_toml::AutoReviewToml;         // 自动审查 TOML
use codex_config::config_toml::ConfigToml;             // 配置 TOML 结构（核心类型）
use codex_config::config_toml::ExperimentalRequestUserInput; // 实验性用户输入请求
use codex_config::config_toml::ProjectConfig;          // 项目配置
use codex_config::config_toml::RealtimeConfig;         // 实时配置
use codex_config::config_toml::RealtimeToml;           // 实时 TOML
use codex_config::config_toml::RealtimeTransport;      // 实时传输
use codex_config::config_toml::RealtimeWsMode;         // 实时 WebSocket 模式
use codex_config::config_toml::RealtimeWsVersion;      // 实时 WebSocket 版本
use codex_config::config_toml::ToolsToml;              // tools 配置 TOML
use codex_config::loader::project_trust_key;           // 项目信任键
use codex_config::permissions_toml::FilesystemPermissionToml; // 文件系统权限 TOML
use codex_config::permissions_toml::FilesystemPermissionsToml; // 文件系统权限集合 TOML
use codex_config::permissions_toml::NetworkDomainPermissionToml; // 网络域权限 TOML
use codex_config::permissions_toml::NetworkDomainPermissionsToml; // 网络域权限集合 TOML
use codex_config::permissions_toml::NetworkMitmActionToml; // MITM 动作 TOML
use codex_config::permissions_toml::NetworkMitmHookToml;   // MITM 钩子 TOML
use codex_config::permissions_toml::NetworkMitmToml;       // MITM 配置 TOML
use codex_config::permissions_toml::NetworkToml;           // 网络配置 TOML
use codex_config::permissions_toml::PermissionProfileToml; // 权限档案 TOML
use codex_config::permissions_toml::PermissionsToml;       // 权限集合 TOML
use codex_config::permissions_toml::WorkspaceRootsToml;    // 工作区根 TOML
use codex_config::types::AppToolApproval;              // 应用工具审批模式
use codex_config::types::ApprovalsReviewer;            // 审批复核人
use codex_config::types::BundledSkillsConfig;          // 内置技能配置
use codex_config::types::FeedbackConfigToml;           // 反馈配置 TOML
use codex_config::types::HistoryPersistence;           // 历史持久化
use codex_config::types::McpServerEnvVar;              // MCP 环境变量
use codex_config::types::McpServerOAuthConfig;         // MCP OAuth 配置
use codex_config::types::McpServerToolConfig;          // MCP 工具配置
use codex_config::types::McpServerTransportConfig;     // MCP 传输配置
use codex_config::types::MemoriesConfig;               // 记忆配置
use codex_config::types::MemoriesToml;                 // 记忆 TOML
use codex_config::types::ModelAvailabilityNuxConfig;   // 模型可用性提示配置
use codex_config::types::Notice;                       // 通知
use codex_config::types::NotificationCondition;        // 通知条件
use codex_config::types::NotificationMethod;           // 通知方式
use codex_config::types::Notifications;                // 通知集合
use codex_config::types::OtelConfigToml;               // OpenTelemetry 配置 TOML
use codex_config::types::OtelExporterKind;             // OTel 导出器类型
use codex_config::types::ResumeCwdMode;                // 恢复时 cwd 模式
use codex_config::types::SandboxWorkspaceWrite;        // 沙箱工作区写入配置
use codex_config::types::SessionPickerViewMode;        // 会话选择器视图模式
use codex_config::types::SkillsConfig;                 // 技能配置
use codex_config::types::ToolSuggestDisabledTool;      // 工具建议禁用工具
use codex_config::types::ToolSuggestDiscoverableType;  // 工具建议可发现类型
use codex_config::types::Tui;                          // TUI 配置
use codex_config::types::TuiKeymap;                    // TUI 键位映射
use codex_config::types::TuiNotificationSettings;      // TUI 通知设置
use codex_config::types::TuiPetAnchor;                 // TUI 宠物锚点
use codex_config::types::WindowsSandboxModeToml;       // Windows 沙箱模式 TOML
use codex_config::types::WindowsToml;                  // Windows 配置 TOML
use codex_exec_server::LOCAL_FS;                       // 本地文件系统访问器
use codex_features::Feature;                           // 特性开关
use codex_features::FeaturesToml;                      // 特性 TOML
use codex_login::CodexAuth;                            // 认证信息
use codex_login::default_client::RESIDENCY_HEADER_NAME; // 驻留头名称
use codex_login::test_support::auth_manager_from_optional_auth; // 认证管理器测试辅助
use codex_model_provider::ProviderCapabilities;        // provider 能力
use codex_model_provider_info::LMSTUDIO_OSS_PROVIDER_ID; // LM Studio provider ID
use codex_model_provider_info::OLLAMA_OSS_PROVIDER_ID; // Ollama provider ID
use codex_model_provider_info::WireApi;                // Wire API 类型
use codex_models_manager::bundled_models_response;     // 内置模型响应
use codex_network_proxy::NetworkMode;                  // 网络代理模式
use codex_prompts::ResolvedMessage;                    // 已解析的消息
use codex_protocol::config_types::ModelProviderAuthInfo; // 模型 provider 认证信息
use codex_protocol::config_types::SERVICE_TIER_DEFAULT_REQUEST_VALUE; // 默认 service tier 请求值
use codex_protocol::config_types::ServiceTier;         // 服务层级
use codex_protocol::models::ActivePermissionProfile;   // 活动权限档案
use codex_protocol::models::BUILT_IN_PERMISSION_PROFILE_DANGER_FULL_ACCESS; // 内置：完全访问
use codex_protocol::models::BUILT_IN_PERMISSION_PROFILE_READ_ONLY;          // 内置：只读
use codex_protocol::models::BUILT_IN_PERMISSION_PROFILE_WORKSPACE;          // 内置：workspace
use codex_protocol::models::ManagedFileSystemPermissions; // 托管文件系统权限
use codex_protocol::models::PermissionProfile;         // 权限档案
use codex_protocol::models::SandboxEnforcement;        // 沙箱强制方式
use codex_protocol::permissions::FileSystemAccessMode; // 文件系统访问模式
use codex_protocol::permissions::FileSystemPath;       // 文件系统路径
use codex_protocol::permissions::FileSystemSandboxEntry; // 文件系统沙箱条目
use codex_protocol::permissions::FileSystemSandboxPolicy; // 文件系统沙箱策略
use codex_protocol::permissions::FileSystemSpecialPath; // 文件系统特殊路径
use codex_protocol::permissions::NetworkSandboxPolicy; // 网络沙箱策略
use codex_protocol::protocol::MultiAgentVersion;       // 多 agent 版本
use codex_protocol::protocol::SandboxPolicy;           // 沙箱策略
use codex_protocol_test_support::ContentItemTestExt;   // 内容项测试扩展
use codex_utils_path_uri::LegacyAppPathString;         // 旧式应用路径字符串
use serde::Deserialize;                                // 反序列化 trait
use tempfile::tempdir;                                 // 临时目录

use super::*;                                          // 引入父模块（Config 等）
use core_test_support::PathBufExt;                     // PathBuf 测试扩展
use core_test_support::PathExt;                        // Path 测试扩展
use core_test_support::TempDirExt;                     // TempDir 测试扩展
use core_test_support::test_absolute_path;             // 测试绝对路径
use indexmap::IndexMap;                                // 保持插入顺序的映射
use pretty_assertions::assert_eq;                      // 更友好的断言差异输出
use rmcp::model::ElicitationCapability;                // MCP elicitation 能力
use rmcp::model::FormElicitationCapability;            // 表单 elicitation 能力
use rmcp::model::UrlElicitationCapability;             // URL elicitation 能力

use codex_config::test_support::CloudConfigBundleFixture; // 云配置包测试夹具
use std::collections::BTreeMap;                        // 有序映射
use std::collections::HashMap;                         // 哈希表
use std::path::Path;                                   // 路径
use std::time::Duration;                               // 时长
use tempfile::TempDir;                                 // 临时目录

/// 构造一个 Stdio 传输的 MCP 服务器配置（无参数）。
fn stdio_mcp(command: &str) -> McpServerConfig {
    stdio_mcp_with_args(command, &[])
}

/// 构造一个 Stdio 传输的 MCP 服务器配置（带参数）。
fn stdio_mcp_with_args(command: &str, args: &[&str]) -> McpServerConfig {
    McpServerConfig {
        auth: Default::default(),
        transport: McpServerTransportConfig::Stdio {
            command: command.to_string(),
            args: args.iter().map(ToString::to_string).collect(),
            env: None,
            env_vars: Vec::new(),
            cwd: None,
        },
        environment_id: codex_config::DEFAULT_MCP_SERVER_ENVIRONMENT_ID.to_string(),
        enabled: true,
        required: false,
        startup_readiness: Default::default(),
        supports_parallel_tool_calls: false,
        tool_input_schema_max_bytes: None,
        omit_tools_from: None,
        disabled_reason: None,
        startup_timeout_sec: None,
        tool_timeout_sec: None,
        default_tools_approval_mode: None,
        enabled_tools: None,
        disabled_tools: None,
        scopes: None,
        oauth: None,
        oauth_resource: None,
        tools: HashMap::new(),
    }
}

/// 构造一个 StreamableHttp 传输的 MCP 服务器配置。
fn http_mcp(url: &str) -> McpServerConfig {
    McpServerConfig {
        auth: Default::default(),
        transport: McpServerTransportConfig::StreamableHttp {
            url: url.to_string(),
            bearer_token_env_var: None,
            http_headers: None,
            env_http_headers: None,
            http_headers_helper: None,
        },
        environment_id: codex_config::DEFAULT_MCP_SERVER_ENVIRONMENT_ID.to_string(),
        enabled: true,
        required: false,
        startup_readiness: Default::default(),
        supports_parallel_tool_calls: false,
        tool_input_schema_max_bytes: None,
        omit_tools_from: None,
        disabled_reason: None,
        startup_timeout_sec: None,
        tool_timeout_sec: None,
        default_tools_approval_mode: None,
        enabled_tools: None,
        disabled_tools: None,
        scopes: None,
        oauth: None,
        oauth_resource: None,
        tools: HashMap::new(),
    }
}

/// 从 `ConfigToml` 推导旧式 `SandboxPolicy`（测试辅助）。
///
/// 先推导权限档案，再尝试转为旧式沙箱策略；若无法表示则记录警告并回退到只读策略。
async fn derive_legacy_sandbox_policy_for_test(
    cfg: &ConfigToml,
    sandbox_mode_override: Option<SandboxMode>,
    windows_sandbox_level: WindowsSandboxLevel,
    active_project: Option<&ProjectConfig>,
    permission_profile_constraint: Option<&Constrained<PermissionProfile>>,
) -> SandboxPolicy {
    let permission_profile = cfg
        .derive_permission_profile(
            sandbox_mode_override,
            windows_sandbox_level,
            active_project,
            permission_profile_constraint,
        )
        .await;
    permission_profile
        .to_legacy_sandbox_policy(Path::new("/"))
        .unwrap_or_else(|err| {
            tracing::warn!(
                error = %err,
                "derived permission profile cannot be represented as a legacy sandbox policy; falling back to read-only"
            );
            SandboxPolicy::new_read_only_policy()
        })
}

// ---- 以下为测试用例 ----

/// 测试：相对路径的 cwd 覆盖应被规范化为绝对路径（相对于当前目录）。
#[tokio::test]
async fn load_config_normalizes_relative_cwd_override() -> std::io::Result<()> {
    let expected_cwd = AbsolutePathBuf::relative_to_current_dir("nested")?;
    let codex_home = tempdir()?;
    let config = Config::load_from_base_config_with_overrides(
        ConfigToml::default(),
        ConfigOverrides {
            cwd: Some(PathBuf::from("nested")),
            ..Default::default()
        },
        codex_home.abs(),
    )
    .await?;

    assert_eq!(config.cwd, expected_cwd);
    Ok(())
}

/// 测试：MCP 可选启动宽限时间（`mcp_optional_startup_grace_ms`）应从 TOML 解析并生效。
#[tokio::test]
async fn load_config_applies_optional_mcp_startup_grace() -> std::io::Result<()> {
    let codex_home = tempdir()?;
    let config_toml: ConfigToml = toml::from_str("mcp_optional_startup_grace_ms = 2500")
        .expect("optional MCP startup grace should parse from config.toml");
    let config = Config::load_from_base_config_with_overrides(
        config_toml,
        ConfigOverrides::default(),
        codex_home.abs(),
    )
    .await?;

    assert_eq!(
        config.mcp_optional_startup_grace,
        Duration::from_millis(2500)
    );
    Ok(())
}

/// 测试：线程卸载延迟（`thread_unload_delay_secs`）默认 60 秒，并可被配置覆盖。
#[tokio::test]
async fn load_config_resolves_thread_unload_delay() -> anyhow::Result<()> {
    let codex_home = tempdir()?;
    for (toml, seconds) in [
        ("", 60),
        ("thread_unload_delay_secs = 0", 0),
        ("thread_unload_delay_secs = 1800", 1800),
    ] {
        let config = Config::load_from_base_config_with_overrides(
            toml::from_str(toml)?,
            ConfigOverrides::default(),
            codex_home.abs(),
        )
        .await?;
        assert_eq!(config.thread_unload_delay, Duration::from_secs(seconds));
    }
    Ok(())
}

/// 测试：`thread_unload_delay_secs` 溢出时（如 u64::MAX）应被拒绝。
#[tokio::test]
async fn load_config_rejects_thread_unload_delay_overflow() -> anyhow::Result<()> {
    let codex_home = tempdir()?;
    let error = Config::load_from_base_config_with_overrides(
        ConfigToml {
            thread_unload_delay_secs: Some(u64::MAX),
            ..Default::default()
        },
        ConfigOverrides::default(),
        codex_home.abs(),
    )
    .await
    .expect_err("idle timeout must fit in a monotonic deadline");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert_eq!(error.to_string(), "thread_unload_delay_secs is too large");
    Ok(())
}

/// 测试：TOML 解析（history 持久化模式、memories 配置及其到运行时的转换）。
#[tokio::test]
async fn test_toml_parsing() {
    // history：save-all。
    let history_with_persistence = r#"
[history]
persistence = "save-all"
"#;
    let history_with_persistence_cfg = toml::from_str::<ConfigToml>(history_with_persistence)
        .expect("TOML deserialization should succeed");
    assert_eq!(
        Some(History {
            persistence: HistoryPersistence::SaveAll,
            max_bytes: None,
        }),
        history_with_persistence_cfg.history
    );

    // history：none。
    let history_no_persistence = r#"
[history]
persistence = "none"
"#;

    let history_no_persistence_cfg = toml::from_str::<ConfigToml>(history_no_persistence)
        .expect("TOML deserialization should succeed");
    assert_eq!(
        Some(History {
            persistence: HistoryPersistence::None,
            max_bytes: None,
        }),
        history_no_persistence_cfg.history
    );

    // memories：完整字段。
    let memories = r#"
[memories]
disable_on_external_context = true
generate_memories = false
use_memories = false
dedicated_tools = true
max_raw_memories_for_consolidation = 512
max_unused_days = 21
max_rollout_age_days = 42
max_rollouts_per_startup = 9
min_rollout_idle_hours = 24
min_rate_limit_remaining_percent = 12
extract_model = "gpt-5-mini"
consolidation_model = "gpt-5.2"
consolidation_service_tier = "fast"
"#;
    let memories_cfg =
        toml::from_str::<ConfigToml>(memories).expect("TOML deserialization should succeed");
    assert_eq!(
        Some(MemoriesToml {
            dual_write: None,
            version: None,
            disable_on_external_context: Some(true),
            generate_memories: Some(false),
            use_memories: Some(false),
            dedicated_tools: Some(true),
            max_raw_memories_for_consolidation: Some(512),
            max_unused_days: Some(21),
            max_rollout_age_days: Some(42),
            max_rollouts_per_startup: Some(9),
            min_rollout_idle_hours: Some(24),
            min_rate_limit_remaining_percent: Some(12),
            extract_model: Some("gpt-5-mini".to_string()),
            consolidation_model: Some("gpt-5.2".to_string()),
            consolidation_service_tier: Some("fast".to_string()),
        }),
        memories_cfg.memories
    );

    // 加载为运行时 Config，检查 memories 转换（service tier 被解析为 "priority"）。
    let config = Config::load_from_base_config_with_overrides(
        memories_cfg,
        ConfigOverrides::default(),
        tempdir().expect("tempdir").abs(),
    )
    .await
    .expect("load config from memories settings");
    assert_eq!(
        config.memories,
        MemoriesConfig {
            dual_write: false,
            version: codex_protocol::MemoryVersion::V1,
            disable_on_external_context: true,
            generate_memories: false,
            use_memories: false,
            dedicated_tools: true,
            max_raw_memories_for_consolidation: 512,
            max_unused_days: 21,
            max_rollout_age_days: 42,
            max_rollouts_per_startup: 9,
            min_rollout_idle_hours: 24,
            min_rate_limit_remaining_percent: 12,
            extract_model: Some("gpt-5-mini".to_string()),
            consolidation_model: Some("gpt-5.2".to_string()),
            consolidation_service_tier: "priority".to_string(),
        }
    );

    // 旧式 memories 字段（no_memories_if_mcp_or_web_search）映射到 disable_on_external_context。
    let legacy_memories_cfg =
        toml::from_str::<ConfigToml>("[memories]\nno_memories_if_mcp_or_web_search = true\n")
            .expect("legacy memories TOML should deserialize");
    assert!(
        MemoriesConfig::from(
            legacy_memories_cfg
                .memories
                .expect("legacy memories config")
        )
        .disable_on_external_context
    );
}

/// 测试：新记忆配置（features.memories = true）应保留显式 version 与 transition opt-out。
///
/// 参数化覆盖四种 settings：
/// - 空 → 默认 V2；
/// - `version = 'v1'` → V1；
/// - `dual_write = false` → V1（未显式指定 version 时按 dual_write 推断）；
/// - `version = 'v2'` 且 `dual_write = false` → 显式 version 优先，保持 V2。
/// 同时断言不会在 home 下创建 memories 目录。
#[tokio::test]
async fn fresh_memory_profiles_preserve_explicit_version_and_transition_opt_out() {
    for (settings, expected) in [
        ("", codex_protocol::MemoryVersion::V2),
        ("version = 'v1'", codex_protocol::MemoryVersion::V1),
        ("dual_write = false", codex_protocol::MemoryVersion::V1),
        (
            "version = 'v2'\ndual_write = false",
            codex_protocol::MemoryVersion::V2,
        ),
    ] {
        let home = tempdir().expect("tempdir");
        let cfg = toml::from_str::<ConfigToml>(&format!(
            "[features]\nmemories = true\n[memories]\n{settings}"
        ))
        .expect("memory config");
        let config = Config::load_from_base_config_with_overrides(
            cfg,
            ConfigOverrides::default(),
            home.abs(),
        )
        .await
        .expect("load config");
        assert_eq!(config.memories.version, expected, "{settings}");
        assert!(!home.path().join("memories").exists());
    }
}

/// 测试：目标最大 token 预算必须是正整数（0、负数、小数、字符串均应拒绝）。
#[tokio::test]
async fn goal_max_token_budget_requires_positive_integer() {
    let config_toml = toml::from_str::<ConfigToml>("[goals]\nmax_goal_token_budget = 25000\n")
        .expect("positive goal token budget should deserialize");
    let config = Config::load_from_base_config_with_overrides(
        config_toml,
        ConfigOverrides::default(),
        tempdir().expect("tempdir").abs(),
    )
    .await
    .expect("positive goal token budget should load");
    assert_eq!(config.max_goal_token_budget, Some(25_000));

    for invalid in ["0", "-1", "1.5", "\"100\""] {
        let config = format!("[goals]\nmax_goal_token_budget = {invalid}\n");
        assert!(
            toml::from_str::<ConfigToml>(&config).is_err(),
            "invalid goal token budget should be rejected: {invalid}"
        );
    }
}

/// 测试：技能配置（含 bundled 开关、include_instructions、max_context_tokens）可解析，
/// 且 `max_context_tokens = 0` 应被拒绝（非零类型）。
#[test]
fn parses_bundled_skills_config() {
    let cfg: ConfigToml = toml::from_str(
        r#"
[skills]
include_instructions = false
max_context_tokens = 1200

[skills.bundled]
enabled = false
"#,
    )
    .expect("TOML deserialization should succeed");

    assert_eq!(
        cfg.skills,
        Some(SkillsConfig {
            bundled: Some(BundledSkillsConfig { enabled: false }),
            include_instructions: Some(false),
            max_context_tokens: std::num::NonZeroUsize::new(1_200),
            config: Vec::new(),
        })
    );

    assert!(toml::from_str::<ConfigToml>("[skills]\nmax_context_tokens = 0\n").is_err());
}

/// 测试：`[tools] web_search = true` 反序列化后 `web_search` 字段为 `None`（该字段已弃用）。
#[test]
fn tools_web_search_true_deserializes_to_none() {
    let cfg: ConfigToml = toml::from_str(
        r#"
[tools]
web_search = true
"#,
    )
    .expect("TOML deserialization should succeed");

    assert_eq!(
        cfg.tools,
        Some(ToolsToml {
            web_search: None,
            experimental_request_user_input: None,
            update_plan: None,
        })
    );
}

/// 测试：`[tools] web_search = false` 同样反序列化为 `None`。
#[test]
fn tools_web_search_false_deserializes_to_none() {
    let cfg: ConfigToml = toml::from_str(
        r#"
[tools]
web_search = false
"#,
    )
    .expect("TOML deserialization should succeed");

    assert_eq!(
        cfg.tools,
        Some(ToolsToml {
            web_search: None,
            experimental_request_user_input: None,
            update_plan: None,
        })
    );
}

/// 测试：`[tools.experimental_request_user_input]` 空表时默认 `enabled = true`。
#[test]
fn tools_experimental_request_user_input_defaults_to_enabled() {
    let cfg: ConfigToml = toml::from_str(
        r#"
[tools.experimental_request_user_input]
"#,
    )
    .expect("TOML deserialization should succeed");

    assert_eq!(
        cfg.tools,
        Some(ToolsToml {
            web_search: None,
            experimental_request_user_input: Some(ExperimentalRequestUserInput { enabled: true }),
            update_plan: None,
        })
    );
}

/// 测试：`[tools.experimental_request_user_input] enabled = false` 时被禁用。
#[test]
fn tools_experimental_request_user_input_can_be_disabled() {
    let cfg: ConfigToml = toml::from_str(
        r#"
[tools.experimental_request_user_input]
enabled = false
"#,
    )
    .expect("TOML deserialization should succeed");

    assert_eq!(
        cfg.tools,
        Some(ToolsToml {
            web_search: None,
            experimental_request_user_input: Some(ExperimentalRequestUserInput { enabled: false }),
            update_plan: None,
        })
    );
}

/// 测试：配置加载后 `experimental_request_user_input_enabled` 与配置一致（false）。
#[tokio::test]
async fn load_config_resolves_experimental_request_user_input_enabled() -> std::io::Result<()> {
    let codex_home = tempdir()?;
    let config = Config::load_from_base_config_with_overrides(
        ConfigToml {
            tools: Some(ToolsToml {
                web_search: None,
                experimental_request_user_input: Some(ExperimentalRequestUserInput {
                    enabled: false,
                }),
                update_plan: None,
            }),
            ..ConfigToml::default()
        },
        ConfigOverrides::default(),
        codex_home.abs(),
    )
    .await?;

    assert!(!config.experimental_request_user_input_enabled);
    Ok(())
}

/// 测试：`features.non_prefixed_mcp_tool_names` 的六种配置组合应正确解析为
/// `non_prefixed_mcp_tool_servers` 与 `prefix_mcp_tool_names()`，并传递到 MCP 配置。
#[tokio::test]
async fn load_config_resolves_non_prefixed_mcp_tool_servers() -> std::io::Result<()> {
    let cases = [
        // 布尔 false：不加前缀，servers = None。
        (
            "[features]\nnon_prefixed_mcp_tool_names = false\n",
            None,
            true,
        ),
        // 布尔 true：不加前缀，servers = None。
        (
            "[features]\nnon_prefixed_mcp_tool_names = true\n",
            None,
            false,
        ),
        // 表 enabled = true：不加前缀。
        (
            "[features.non_prefixed_mcp_tool_names]\nenabled = true\n",
            None,
            false,
        ),
        // 表 enabled = true + server_names：仅对列出的服务器不加前缀。
        (
            "[features.non_prefixed_mcp_tool_names]\nenabled = true\nserver_names = [\"history\", \"notes\"]\n",
            Some(vec!["history".to_string(), "notes".to_string()]),
            true,
        ),
        // 表 enabled = true + 空 server_names：不加前缀。
        (
            "[features.non_prefixed_mcp_tool_names]\nenabled = true\nserver_names = []\n",
            Some(Vec::new()),
            true,
        ),
        // 表 enabled = false + server_names：保持前缀，servers 忽略。
        (
            "[features.non_prefixed_mcp_tool_names]\nenabled = false\nserver_names = [\"history\"]\n",
            None,
            true,
        ),
    ];

    for (config_contents, expected_servers, expected_prefix) in cases {
        let codex_home = tempdir()?;
        let config_toml = toml::from_str::<ConfigToml>(config_contents)
            .expect("TOML deserialization should succeed");
        let config = Config::load_from_base_config_with_overrides(
            config_toml,
            ConfigOverrides::default(),
            codex_home.abs(),
        )
        .await?;

        // 断言运行时字段与辅助函数结果。
        assert_eq!(config.non_prefixed_mcp_tool_servers, expected_servers);
        assert_eq!(config.prefix_mcp_tool_names(), expected_prefix);
        // 断言传递到 MCP 配置。
        let plugins_manager =
            plugins_manager_for_config(&config, auth_manager_from_optional_auth(/*auth*/ None));
        let mcp_config = config.to_mcp_config(&plugins_manager).await;
        assert_eq!(mcp_config.prefix_mcp_tool_names, expected_prefix);
        assert_eq!(
            mcp_config.non_prefixed_mcp_tool_servers,
            expected_servers.unwrap_or_default()
        );
    }
    Ok(())
}

/// 测试：`tools.update_plan.enabled` 的四种配置组合解析结果（默认 false）。
#[tokio::test]
async fn load_config_resolves_update_plan_enabled() -> std::io::Result<()> {
    let codex_home = tempdir()?;
    for (config_toml, expected_enabled) in [
        ("", false),
        ("[tools.update_plan]", false),
        ("[tools.update_plan]\nenabled = false", false),
        ("[tools.update_plan]\nenabled = true", true),
    ] {
        let config = Config::load_from_base_config_with_overrides(
            toml::from_str(config_toml).expect("TOML deserialization should succeed"),
            ConfigOverrides::default(),
            codex_home.abs(),
        )
        .await?;

        assert_eq!(
            config.update_plan_enabled, expected_enabled,
            "{config_toml}"
        );
    }
    Ok(())
}