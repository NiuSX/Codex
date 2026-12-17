// 配置加载测试模块：验证 ConfigBuilder / load_config_layers_state 的各类行为，
// 包括 CLI 覆盖、错误处理、层合并、托管配置/要求、权限档案、云配置包与项目层等。

use crate::config::ConfigBuilder;                      // 配置构建器
use crate::config::ConfigOverrides;                    // 配置覆盖（harness 级）
use crate::config::ConstraintError;                    // 约束错误（要求校验失败）
use crate::config::PermissionProfileCatalogEntry;      // 权限档案目录条目
use crate::config::permission_profile_catalog;         // 权限档案目录
use codex_config::CONFIG_TOML_FILE;                    // 配置文件名（config.toml）
use codex_config::CloudConfigBundleLoadError;          // 云配置包加载错误
use codex_config::CloudConfigBundleLoader;             // 云配置包加载器
use codex_config::ConfigError;                         // 配置错误
use codex_config::ConfigLayerEntry;                    // 配置层条目
use codex_config::ConfigLayerSource;                   // 配置层来源
use codex_config::ConfigLoadError;                     // 配置加载错误
use codex_config::ConfigLoadOptions;                   // 配置加载选项
use codex_config::ConfigPathContext;                   // 配置路径上下文
use codex_config::ConfigRequirements;                  // 配置要求
use codex_config::ConfigRequirementsToml;              // 配置要求的 TOML 表示
use codex_config::ConfigRequirementsWithSources;       // 带来源的配置要求
use codex_config::FilesystemDenyReadPattern;           // 文件系统拒绝读取模式
use codex_config::LoaderOverrides;                     // 加载器覆盖
use codex_config::RequirementSource;                   // 要求来源
use codex_config::RequirementsLayerEntry;              // 要求层条目
use codex_config::SessionThreadConfig;                 // 会话线程配置
use codex_config::StaticThreadConfigLoader;            // 静态线程配置加载器
use codex_config::ThreadConfigSource;                  // 线程配置来源
use codex_config::compose_requirements;                // 合并要求
use codex_config::config_error_from_ignored_toml_fields; // 从被忽略字段构造错误
use codex_config::config_error_from_toml;              // 从 TOML 构造错误
use codex_config::config_error_from_typed_toml;        // 从类型化 TOML 构造错误
use codex_config::config_toml::ConfigToml;             // 配置 TOML 结构
use codex_config::config_toml::ProjectConfig;          // 项目配置
use codex_config::loader::load_config_layers_state;    // 加载配置层状态
use codex_config::loader::load_requirements_toml;      // 加载 requirements.toml
use codex_config::permissions_toml::PermissionProfileToml; // 权限档案 TOML
use codex_config::test_support::CloudConfigBundleFixture; // 云配置包测试夹具
use codex_exec_server::LOCAL_FS;                       // 本地文件系统访问器
use codex_features::Feature;                           // 特性开关
use codex_protocol::config_types::EnvironmentVariablePattern; // 环境变量模式（大小写不敏感）
use codex_protocol::config_types::TrustLevel;          // 信任级别
use codex_protocol::config_types::WebSearchMode;       // Web 搜索模式
use codex_protocol::models::ActivePermissionProfile;   // 活动权限档案
use codex_protocol::models::BUILT_IN_PERMISSION_PROFILE_DANGER_FULL_ACCESS; // 内置：完全访问
use codex_protocol::models::BUILT_IN_PERMISSION_PROFILE_WORKSPACE;          // 内置：workspace
use codex_protocol::models::ManagedFileSystemPermissions; // 托管文件系统权限
use codex_protocol::models::PermissionProfile;         // 权限档案
use codex_protocol::permissions::NetworkSandboxPolicy; // 网络沙箱策略
use codex_protocol::protocol::AskForApproval;          // 审批策略
use codex_utils_absolute_path::AbsolutePathBuf;        // 绝对路径
use codex_utils_path_uri::PathConvention;              // 路径约定
use codex_utils_path_uri::PathUri;                     // 路径 URI
use codex_utils_path_uri::Platform;                    // 平台
use pretty_assertions::assert_eq;                      // 更友好的断言差异输出
use std::collections::BTreeMap;                        // 有序映射
use std::collections::HashMap;                         // 哈希表
use std::path::Path;                                   // 路径
use tempfile::tempdir;                                 // 临时目录
use toml::Value as TomlValue;                          // TOML 值

/// 从 IO 错误中提取底层的 `ConfigError`。
fn config_error_from_io(err: &std::io::Error) -> &ConfigError {
    err.get_ref()
        .and_then(|err| err.downcast_ref::<ConfigLoadError>())
        .map(ConfigLoadError::config_error)
        .expect("expected ConfigLoadError")
}

/// 构造一个表示“企业托管要求”的来源标识（测试用）。
fn cloud_config_bundle_requirement_source() -> RequirementSource {
    RequirementSource::EnterpriseManaged {
        id: "req_1".to_string(),
        name: "Base requirements".to_string(),
    }
}

/// 加载单个 requirements.toml 文件并返回带来源的配置要求。
async fn load_single_requirements_toml(
    requirements_file: &AbsolutePathBuf,
) -> anyhow::Result<ConfigRequirementsWithSources> {
    let layer = load_requirements_toml(LOCAL_FS.as_ref(), requirements_file)
        .await?
        .expect("requirements.toml should load");
    Ok(compose_requirements(vec![layer])?.expect("requirements should be present"))
}

/// 测试辅助：写入一个 config.toml，仅设置给定项目路径的信任级别与可选的根标记。
async fn make_config_for_test(
    codex_home: &Path,
    project_path: &Path,
    trust_level: TrustLevel,
    project_root_markers: Option<Vec<String>>,
) -> std::io::Result<()> {
    tokio::fs::write(
        codex_home.join(CONFIG_TOML_FILE),
        toml::to_string(&ConfigToml {
            projects: Some(HashMap::from([(
                project_path.to_string_lossy().to_string(),
                ProjectConfig {
                    trust_level: Some(trust_level),
                },
            )])),
            project_root_markers,
            ..Default::default()
        })
        .expect("serialize config"),
    )
    .await
}

/// 测试辅助：写入一个 linked worktree 的 `.git` 指针文件（gitdir / commondir）。
async fn write_linked_worktree_pointer(
    repo_root: &Path,
    worktree_root: &Path,
) -> std::io::Result<()> {
    let worktree_git_dir = repo_root.join(".git/worktrees/feature-x");
    tokio::fs::create_dir_all(&worktree_git_dir).await?;
    tokio::fs::write(
        worktree_root.join(".git"),
        format!("gitdir: {}\n", worktree_git_dir.display()),
    )
    .await?;
    tokio::fs::write(
        worktree_git_dir.join("gitdir"),
        format!("{}\n", worktree_root.join(".git").display()),
    )
    .await?;
    tokio::fs::write(worktree_git_dir.join("commondir"), "../..\n").await
}

/// 测试辅助：在给定 `.codex` 目录写入一个含 hook 的项目配置（可附加 foo 字段）。
async fn write_project_hook_config(
    dot_codex_folder: &Path,
    foo: Option<&str>,
    command: &str,
) -> std::io::Result<()> {
    tokio::fs::create_dir_all(dot_codex_folder).await?;
    let foo = foo
        .map(|value| format!("foo = \"{value}\"\n\n"))
        .unwrap_or_default();
    tokio::fs::write(
        dot_codex_folder.join(CONFIG_TOML_FILE),
        format!(
            r#"{foo}[hooks]

[[hooks.PreToolUse]]
matcher = "Bash"

[[hooks.PreToolUse.hooks]]
type = "command"
command = "{command}"
"#
        ),
    )
    .await
}

// ---- 以下为测试用例 ----

/// 测试：CLI 覆盖中的相对路径应相对于 `cwd` 解析（`log_dir = "run-logs"`）。
#[tokio::test]
async fn cli_overrides_resolve_relative_paths_against_cwd() -> std::io::Result<()> {
    let codex_home = tempdir().expect("tempdir");
    let cwd_dir = tempdir().expect("tempdir");
    let cwd_path = cwd_dir.path().to_path_buf();

    let config = ConfigBuilder::default()
        .codex_home(codex_home.path().to_path_buf())
        .cli_overrides(vec![(
            "log_dir".to_string(),
            TomlValue::String("run-logs".to_string()),
        )])
        .harness_overrides(ConfigOverrides {
            cwd: Some(cwd_path.clone()),
            ..Default::default()
        })
        .build()
        .await?;

    let expected = AbsolutePathBuf::resolve_path_against_base("run-logs", cwd_path);
    assert_eq!(config.log_dir, expected.to_path_buf());
    Ok(())
}

/// 测试：用户 config.toml 为非法 TOML 时，应返回与 `config_error_from_toml`
/// 构造结果一致的 `ConfigError`。
#[tokio::test]
async fn returns_config_error_for_invalid_user_config_toml() {
    let tmp = tempdir().expect("tempdir");
    let contents = r#"model = "gpt-4"
invalid = ["#;
    let config_path = tmp.path().join(CONFIG_TOML_FILE);
    std::fs::write(&config_path, contents).expect("write config");

    let cwd = AbsolutePathBuf::try_from(tmp.path()).expect("cwd");
    let err = load_config_layers_state(
        LOCAL_FS.as_ref(),
        tmp.path(),
        Some(cwd),
        &[] as &[(String, TomlValue)],
        LoaderOverrides::default(),
        &codex_config::NoopThreadConfigLoader,
    )
    .await
    .expect_err("expected error");

    let config_error = config_error_from_io(&err);
    let expected_toml_error = toml::from_str::<TomlValue>(contents).expect_err("parse error");
    let expected_config_error = config_error_from_toml(&config_path, contents, expected_toml_error);
    assert_eq!(config_error, &expected_config_error);
}

/// 测试：忽略用户配置时仍保留一个空的用户层（仅含层元数据，不含配置内容）。
#[tokio::test]
async fn ignore_user_config_keeps_empty_user_layer() -> std::io::Result<()> {
    let tmp = tempdir().expect("tempdir");
    // 写入非法用户配置，但通过 `ignore_user_config` 忽略它。
    std::fs::write(
        tmp.path().join(CONFIG_TOML_FILE),
        r#"model = "from-user-config"
invalid = ["#,
    )
    .expect("write config");

    let cwd = AbsolutePathBuf::try_from(tmp.path()).expect("cwd");
    let layers = load_config_layers_state(
        LOCAL_FS.as_ref(),
        tmp.path(),
        Some(cwd),
        &[] as &[(String, TomlValue)],
        LoaderOverrides {
            ignore_user_config: true,
            ..Default::default()
        },
        &codex_config::NoopThreadConfigLoader,
    )
    .await?;

    // 用户层仍然存在，但配置为空表。
    let user_layer = layers
        .get_active_user_layer()
        .expect("expected a user layer even when CODEX_HOME/config.toml is ignored");
    assert_eq!(
        user_layer.config,
        TomlValue::Table(toml::map::Map::new()),
        "expected ignored user config to preserve only layer metadata"
    );
    // 生效配置中不含被忽略的 model 键。
    assert_eq!(layers.effective_config().get("model"), None);
    Ok(())
}

/// 测试：忽略项目配置时应跳过项目层发现（不读取 .codex/config.toml）。
#[tokio::test]
async fn ignore_project_config_skips_project_discovery() -> std::io::Result<()> {
    let tmp = tempdir().expect("tempdir");
    let codex_home = tmp.path().join("home");
    let workspace = tmp.path().join("workspace");
    tokio::fs::create_dir_all(codex_home.as_path()).await?;
    tokio::fs::create_dir_all(workspace.join(".git")).await?;
    make_config_for_test(
        &codex_home,
        &workspace,
        TrustLevel::Trusted,
        /*project_root_markers*/ None,
    )
    .await?;
    // 写入一个带非法内容的项目配置。
    let project_config_dir = workspace.join(".codex");
    tokio::fs::create_dir_all(&project_config_dir).await?;
    tokio::fs::write(
        project_config_dir.join(CONFIG_TOML_FILE),
        r#"model = "from-project"
invalid = ["#,
    )
    .await?;

    let cwd = AbsolutePathBuf::from_absolute_path(&workspace)?;
    let layers = load_config_layers_state(
        LOCAL_FS.as_ref(),
        &codex_home,
        Some(cwd),
        &[(
            "model".to_string(),
            TomlValue::String("from-session".to_string()),
        )],
        ConfigLoadOptions {
            loader_overrides: LoaderOverrides {
                ignore_project_config: true,
                ..LoaderOverrides::without_managed_config_for_tests()
            },
            // 云配置包提供 review_model，用于验证云层仍生效。
            cloud_config_bundle: CloudConfigBundleFixture::loader_with_enterprise_config(
                r#"review_model = "from-cloud""#,
            ),
            ..Default::default()
        },
        &codex_config::NoopThreadConfigLoader,
    )
    .await?;

    // 层栈中不应出现 Project 层。
    assert!(
        layers
            .layers_low_to_high()
            .all(|layer| !matches!(layer.name, ConfigLayerSource::Project { .. }))
    );
    // 生效配置：model 来自会话覆盖，review_model 来自云配置。
    assert_eq!(
        layers.effective_config().get("model"),
        Some(&TomlValue::String("from-session".to_string()))
    );
    assert_eq!(
        layers.effective_config().get("review_model"),
        Some(&TomlValue::String("from-cloud".to_string()))
    );
    Ok(())
}

/// 测试：设置 `ignore_user_and_project_exec_policy_rules` 后，层栈应标记为跳过
/// 用户/项目的 exec 策略规则。
#[tokio::test]
async fn ignore_rules_marks_config_stack_for_exec_policy_rule_skip() -> std::io::Result<()> {
    let tmp = tempdir().expect("tempdir");
    let cwd = AbsolutePathBuf::try_from(tmp.path()).expect("cwd");

    let layers = load_config_layers_state(
        LOCAL_FS.as_ref(),
        tmp.path(),
        Some(cwd),
        &[] as &[(String, TomlValue)],
        LoaderOverrides {
            ignore_user_and_project_exec_policy_rules: true,
            ..Default::default()
        },
        &codex_config::NoopThreadConfigLoader,
    )
    .await?;

    assert!(layers.ignore_user_and_project_exec_policy_rules());
    Ok(())
}

/// 测试：托管配置（managed_config.toml）非法 TOML 时应返回对应的 ConfigError。
#[tokio::test]
async fn returns_config_error_for_invalid_managed_config_toml() {
    let tmp = tempdir().expect("tempdir");
    let managed_path = tmp.path().join("managed_config.toml");
    let contents = r#"model = "gpt-4"
invalid = ["#;
    std::fs::write(&managed_path, contents).expect("write managed config");

    let overrides = LoaderOverrides::with_managed_config_path_for_tests(managed_path.clone());

    let cwd = AbsolutePathBuf::try_from(tmp.path()).expect("cwd");
    let err = load_config_layers_state(
        LOCAL_FS.as_ref(),
        tmp.path(),
        Some(cwd),
        &[] as &[(String, TomlValue)],
        overrides,
        &codex_config::NoopThreadConfigLoader,
    )
    .await
    .expect_err("expected error");

    let config_error = config_error_from_io(&err);
    let expected_toml_error = toml::from_str::<TomlValue>(contents).expect_err("parse error");
    let expected_config_error =
        config_error_from_toml(&managed_path, contents, expected_toml_error);
    assert_eq!(config_error, &expected_config_error);
}

/// 测试：用户配置中的 schema 错误（类型不匹配）应返回对应的类型化 ConfigError。
#[tokio::test]
async fn returns_config_error_for_schema_error_in_user_config() {
    let tmp = tempdir().expect("tempdir");
    // model_context_window 应为数字，这里给字符串。
    let contents = "model_context_window = \"not_a_number\"";
    let config_path = tmp.path().join(CONFIG_TOML_FILE);
    std::fs::write(&config_path, contents).expect("write config");

    let err = ConfigBuilder::default()
        .codex_home(tmp.path().to_path_buf())
        .fallback_cwd(Some(tmp.path().to_path_buf()))
        .build()
        .await
        .expect_err("expected error");

    let config_error = config_error_from_io(&err);
    let _guard = codex_utils_absolute_path::AbsolutePathBufGuard::new(tmp.path());
    let expected_config_error =
        codex_config::config_error_from_typed_toml(&config_path, contents).expect("schema error");
    assert_eq!(config_error, &expected_config_error);
}

/// 测试：用户配置中的 `allow_managed_hooks_only = true` 不应启用“要求（requirements）策略”
/// 中的同一字段（即用户配置不能自行声明托管策略）。
#[tokio::test]
async fn top_level_allow_managed_hooks_only_in_user_config_does_not_enable_requirements_policy()
-> std::io::Result<()> {
    let tmp = tempdir().expect("tempdir");
    std::fs::write(
        tmp.path().join(CONFIG_TOML_FILE),
        "allow_managed_hooks_only = true",
    )
    .expect("write config");

    let cwd = AbsolutePathBuf::try_from(tmp.path()).expect("cwd");
    let layers = load_config_layers_state(
        LOCAL_FS.as_ref(),
        tmp.path(),
        Some(cwd),
        &[] as &[(String, TomlValue)],
        LoaderOverrides::default(),
        &codex_config::NoopThreadConfigLoader,
    )
    .await?;

    // requirements 中的该字段仍为空。
    assert_eq!(layers.requirements_toml().allow_managed_hooks_only, None);
    assert!(layers.requirements().allow_managed_hooks_only.is_none());

    Ok(())
}

/// 测试：用户配置 `[hooks] allow_managed_hooks_only = true` 与实际 hook 定义均可反序列化，
/// 但同样不会启用 requirements 策略。
#[tokio::test]
async fn hooks_allow_managed_hooks_only_in_user_config_does_not_enable_requirements_policy()
-> std::io::Result<()> {
    let tmp = tempdir().expect("tempdir");
    let contents = r#"
[hooks]
allow_managed_hooks_only = true

[[hooks.PreToolUse]]
matcher = "^Bash$"

[[hooks.PreToolUse.hooks]]
type = "command"
command = "python3 /tmp/user-hook.py"
"#;
    std::fs::write(tmp.path().join(CONFIG_TOML_FILE), contents).expect("write config");

    let cwd = AbsolutePathBuf::try_from(tmp.path()).expect("cwd");
    let layers = load_config_layers_state(
        LOCAL_FS.as_ref(),
        tmp.path(),
        Some(cwd),
        &[] as &[(String, TomlValue)],
        LoaderOverrides::default(),
        &codex_config::NoopThreadConfigLoader,
    )
    .await?;

    // hooks 仍能反序列化（存在于用户层配置中）。
    assert!(
        layers
            .get_active_user_layer()
            .and_then(|layer| layer.config.get("hooks"))
            .is_some(),
        "hooks should still deserialize from config.toml"
    );
    // 但 requirements 策略未被启用。
    assert_eq!(layers.requirements_toml().allow_managed_hooks_only, None);
    assert!(layers.requirements().allow_managed_hooks_only.is_none());

    Ok(())
}

/// 测试：strict 模式下拒绝用户配置中的未知键。
#[tokio::test]
async fn strict_config_rejects_unknown_user_config_key() {
    let tmp = tempdir().expect("tempdir");
    let contents = r#"model = "gpt-5"
unknown_key = true"#;
    let config_path = tmp.path().join(CONFIG_TOML_FILE);
    std::fs::write(&config_path, contents).expect("write config");

    let err = ConfigBuilder::default()
        .codex_home(tmp.path().to_path_buf())
        .fallback_cwd(Some(tmp.path().to_path_buf()))
        .loader_overrides(LoaderOverrides::without_managed_config_for_tests())
        .strict_config(/*strict_config*/ true)
        .build()
        .await
        .expect_err("expected error");

    let config_error = config_error_from_io(&err);
    let expected_config_error =
        config_error_from_ignored_toml_fields::<ConfigToml>(&config_path, contents)
            .expect("unknown field error");
    assert_eq!(config_error, &expected_config_error);
}