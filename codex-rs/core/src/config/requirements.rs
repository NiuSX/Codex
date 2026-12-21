// 引入配置需求类型
use codex_config::ConfigRequirements;
// 引入需求来源类型
use codex_config::RequirementSource;
// 引入带来源的配置值类型
use codex_config::Sourced;
// 引入配置 TOML 类型
use codex_config::config_toml::ConfigToml;
// 引入审批审查者类型
use codex_config::types::ApprovalsReviewer;
// 引入反馈配置 TOML 类型
use codex_config::types::FeedbackConfigToml;
// 引入特性 TOML 类型
use codex_features::FeatureToml;
// 引入居留地请求头名称常量
use codex_login::default_client::RESIDENCY_HEADER_NAME;
// 引入绝对路径缓冲类型
use codex_utils_absolute_path::AbsolutePathBuf;
// 引入哈希映射类型
use std::collections::HashMap;
// 引入路径类型
use std::path::Path;

/// 在最终配置构造前将托管需求应用到常规配置。
///
/// 托管值会替换其配置对应项，冲突时产生带来源信息的启动警告。
pub(super) fn apply_to_config(
    config: &mut ConfigToml,
    requirements: &ConfigRequirements,
    startup_warnings: &mut Vec<String>,
) {
    // 定义宏：按字段名精确应用需求
    macro_rules! apply_exact {
        ($field:ident) => {
            apply_exact_requirement(
                stringify!($field),
                &mut config.$field,
                requirements.$field.as_ref(),
                startup_warnings,
            );
        };
    }

    // 逐一应用精确匹配字段的需求
    apply_exact!(cli_auth_credentials_store);
    apply_exact!(chatgpt_base_url);
    apply_exact!(sqlite_home);
    apply_exact!(log_dir);
    apply_exact!(model_catalog_json);
    apply_exact!(model_provider);
    // 合并托管模型提供者配置
    if let Some(providers) = &requirements.model_providers {
        config.model_providers.extend(providers.value.clone());
    }
    apply_exact!(check_for_update_on_startup);
    apply_exact!(allow_login_shell);
    // 需求不允许用户作为审批审查者时禁用 guardianv2 特性
    if requirements
        .approvals_reviewer
        .can_set(&ApprovalsReviewer::User)
        .is_err()
    {
        config.features.get_or_insert_default().guardianv2 = Some(FeatureToml::Enabled(false));
    }
    // 应用反馈配置需求
    apply_feedback_requirement(
        &mut config.feedback,
        requirements.feedback.as_ref(),
        startup_warnings,
    );
    // 启用托管居留地时警告并忽略提供者中的居留地请求头
    if requirements.enforce_residency.value().is_some() {
        for (provider_name, provider) in &config.model_providers {
            // 检查提供者是否配置了居留地请求头
            let has_residency_header = provider
                .http_headers
                .iter()
                .flat_map(HashMap::keys)
                .chain(provider.env_http_headers.iter().flat_map(HashMap::keys))
                .any(|name| name.eq_ignore_ascii_case(RESIDENCY_HEADER_NAME));

            if has_residency_header {
                let warning = format!(
                    "Ignoring `{RESIDENCY_HEADER_NAME}` in `model_providers.{provider_name}` because managed residency is required."
                );
                tracing::warn!(provider = provider_name, "{warning}");
                startup_warnings.push(warning);
            }
        }
    }
    // 应用 OTEL 配置需求并报告冲突
    if let Some(Sourced { value, source }) = requirements.otel.as_deref() {
        let conflict =
            codex_config::apply_otel_requirements(config.otel.get_or_insert_default(), value);
        push_structured_requirement_override_warning("otel", conflict, source, startup_warnings);
    }
}

// 将精确需求应用到指定配置字段，冲突时记录警告
fn apply_exact_requirement<T>(
    field_name: &'static str,
    configured_value: &mut Option<T>,
    requirement: Option<&Sourced<T>>,
    startup_warnings: &mut Vec<String>,
) where
    T: Clone + PartialEq + std::fmt::Debug,
{
    // 无需求时直接返回
    let Some(Sourced { value, source }) = requirement else {
        return;
    };
    // 已配置且与需求值不同则记录覆盖警告
    if configured_value
        .as_ref()
        .is_some_and(|configured| configured != value)
    {
        tracing::warn!(
            ?source,
            ?value,
            "configured value is overridden by an exact requirement for {field_name}"
        );
        startup_warnings.push(format!(
            "Configured value for `{field_name}` is overridden by the required value {value:?} from {source}."
        ));
    }
    // 用需求值替换配置值
    *configured_value = Some(value.clone());
}

// 用需求叶子值替换配置值，返回是否发生冲突
fn replace_required_leaf<T: Clone + PartialEq>(
    configured: &mut Option<T>,
    required: &Option<T>,
) -> bool {
    // 无需求值时返回未冲突
    let Some(required) = required else {
        return false;
    };
    // 判断已配置值是否与需求值冲突
    let conflict = configured
        .as_ref()
        .is_some_and(|configured| configured != required);
    // 用需求值替换配置值
    *configured = Some(required.clone());
    conflict
}

// 应用反馈配置需求并报告冲突
fn apply_feedback_requirement(
    configured: &mut Option<FeedbackConfigToml>,
    requirement: Option<&Sourced<FeedbackConfigToml>>,
    startup_warnings: &mut Vec<String>,
) {
    // 无需求时直接返回
    let Some(Sourced { value, source }) = requirement else {
        return;
    };
    // 拆出反馈配置中的启用开关
    let FeedbackConfigToml { enabled } = value;
    let configured = configured.get_or_insert_default();
    // 替换启用开关并得到冲突标记
    let conflict = replace_required_leaf(&mut configured.enabled, enabled);
    push_structured_requirement_override_warning("feedback", conflict, source, startup_warnings);
}

// 当 sqlite_home 需求覆盖环境变量时记录警告
pub(super) fn push_sqlite_home_env_override_warning(
    configured_sqlite_home: Option<&AbsolutePathBuf>,
    sqlite_home_env: Option<&Path>,
    requirement: Option<&Sourced<AbsolutePathBuf>>,
    startup_warnings: &mut Vec<String>,
) {
    // 已配置 sqlite_home 时无需告警
    if configured_sqlite_home.is_some() {
        return;
    }
    // 无环境变量时无需告警
    let Some(sqlite_home_env) = sqlite_home_env else {
        return;
    };
    // 无需求时无需告警
    let Some(Sourced { value, source }) = requirement else {
        return;
    };
    // 环境变量与需求值一致时无需告警
    if sqlite_home_env == value.as_path() {
        return;
    }

    tracing::warn!(
        ?source,
        ?value,
        "`CODEX_SQLITE_HOME` is overridden by an exact requirement for sqlite_home"
    );
    startup_warnings.push(format!(
        "Environment value for `$CODEX_SQLITE_HOME` is overridden by the required `sqlite_home` value {value:?} from {source}."
    ));
}

/// 当结构化需求替换一个或多个配置值时发出带来源信息的警告。
fn push_structured_requirement_override_warning(
    field_name: &str,
    conflict: bool,
    source: &RequirementSource,
    startup_warnings: &mut Vec<String>,
) {
    // 无冲突时不告警
    if !conflict {
        return;
    }
    tracing::warn!(
        ?source,
        "configured values are overridden by requirements for {field_name}"
    );
    startup_warnings.push(format!(
        "Configured values under `{field_name}` are overridden by requirements from {source}."
    ));
}