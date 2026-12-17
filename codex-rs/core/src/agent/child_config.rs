//! 根据捕获的步骤设置与请求的覆盖项，准备子代理配置。
//!
//! spawn 与 reload 共享存活的运行时策略；角色与模型的优先级、完整历史继承，
//! 以及校验消息，在每个多 agent 版本下保持一致。

use crate::agent::host::AgentRuntimeServices;          // 运行时协调服务（Controller / Host）
use crate::agent::role::DEFAULT_ROLE_NAME;             // 默认角色名
use crate::agent::role::apply_role_to_config;          // 将角色应用到配置
use crate::config::Config;                             // 配置
use crate::session::session::Session;                  // 会话
use crate::session::step_context::StepContext;         // 步骤上下文
use crate::session::turn_context::TurnContext;         // 回合上下文
use codex_features::Feature;                           // 特性开关
use codex_models_manager::manager::RefreshStrategy;    // 模型列表刷新策略（此处 Offline）
use codex_protocol::config_types::SERVICE_TIER_DEFAULT_REQUEST_VALUE; // 默认 service tier 请求值
use codex_protocol::models::BaseInstructions;          // 基础指令（文本 + 来源）
use codex_protocol::openai_models::ModelOrigin;        // 模型来源（Synthetic 等）
use codex_protocol::openai_models::ModelPreset;        // 模型预设
use codex_protocol::openai_models::ReasoningEffort;    // 推理努力程度
use codex_protocol::openai_models::ReasoningEffortPreset; // 支持的推理努力预设
use codex_protocol::protocol::MultiAgentVersion;       // 多 agent 协议版本

/// 模型覆盖（override）的最大数量，用于错误信息中列出可用模型。
pub(crate) const MAX_SPAWN_AGENT_MODEL_OVERRIDES: usize = 16;

/// 判断模型是否支持多 agent 后端。
///
/// 非 V2 版本总是支持；V2 版本下，若模型的 `multi_agent_version` 被显式设为
/// `Disabled`，则不支持。
pub(crate) fn model_supports_multi_agent_backend(
    model: &ModelPreset,
    multi_agent_version: MultiAgentVersion,
) -> bool {
    multi_agent_version != MultiAgentVersion::V2
        || model.multi_agent_version != Some(MultiAgentVersion::Disabled)
}

/// 选择现有 spawn 工具的角色继承规则。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SpawnConfigVersion {
    /// 第一版规则。
    V1,
    /// 第二版规则。
    V2,
}

/// 准备子代理配置时的选项。
pub(crate) struct SpawnConfigOptions<'a> {
    /// 使用的 spawn 配置版本。
    pub(crate) version: SpawnConfigVersion,
    /// 是否为完整历史 fork。
    pub(crate) full_history_fork: bool,
    /// 请求的角色名（可选）。
    pub(crate) role_name: Option<&'a str>,
    /// 请求的模型名（可选）。
    pub(crate) model: Option<&'a str>,
    /// 请求的推理努力程度（可选）。
    pub(crate) reasoning_effort: Option<ReasoningEffort>,
    /// 请求的 service tier（可选）。
    pub(crate) service_tier: Option<String>,
}

/// 已准备好的 spawn 配置。
pub(crate) struct PreparedSpawnConfig {
    /// 对该子代理的**显式**选择。配置中保留其原本会继承的 tier。
    pub(crate) service_tier: Option<String>,
    /// 准备好的配置。
    pub(crate) config: Config,
    /// 应用的角色名（若有）。
    pub(crate) role_name: Option<String>,
}

/// 在启动线程之前解析子代理设置，保留发起工具（invoking tool）的优先级。
///
/// 流程：
/// 1. 用基础指令与步骤上下文构建子代理基础配置；
/// 2. 若为 V1 且完整历史 fork，则拒绝 agent_type 覆盖（完整历史 fork 应继承父 agent 类型）；
/// 3. 应用请求的模型与推理努力覆盖（含配置中的默认子代理模型/努力）；
/// 4. 判断是否共享 service tier（Controller 恒为 true；Host 视是否有提供者）；
///    若不共享且当前回合无显式 spawn tier 覆盖，则先继承父线程的 tier 偏好；
/// 5. 若非完整历史 fork（或 V2 且指定了角色），应用角色到配置；
///    对 V2 完整历史 fork 且无开发者指令时，回退使用回合的开发者指令；
/// 6. 若共享 tier 或有请求的 tier，则应用 service tier；
/// 7. 应用运行时覆盖（审批策略、cwd、权限档案等）；
/// 8. 记录实际应用的角色名（供冷恢复时重新应用限制）。
pub(crate) async fn prepare_agent_spawn_config(
    session: &Session,
    step_context: &StepContext,
    options: SpawnConfigOptions<'_>,
) -> Result<PreparedSpawnConfig, String> {
    let turn = step_context.turn.as_ref();
    // 构建基础配置（用会话基础指令 + 步骤上下文）。
    let mut config =
        build_agent_spawn_config(&session.get_base_instructions().await, step_context)?;
    // V1 完整历史 fork 不允许覆盖 agent 类型。
    if options.version == SpawnConfigVersion::V1 && options.full_history_fork {
        reject_full_fork_agent_type_override(options.role_name)?;
    }
    // 应用请求的模型与推理努力覆盖。
    apply_requested_spawn_agent_model_overrides(
        session,
        step_context,
        &mut config,
        options.model,
        options.reasoning_effort,
    )
    .await?;
    // 判断是否共享 service tier：Controller 恒为 true；Host 视提供者是否存在。
    let shares_service_tier = match &session.agent_runtime {
        AgentRuntimeServices::Controller => true,
        AgentRuntimeServices::Host(services) => services.service_tier.is_some(),
    };
    // 不共享 tier 且回合没有显式 spawn tier 覆盖时，继承父线程的 tier 偏好。
    if !shares_service_tier
        && turn
            .initial_settings
            .spawn_service_tier_override()
            .is_none()
    {
        // 在应用子代理角色覆盖之前，先继承父线程的 tier 偏好。
        config.service_tier = session.thread_settings_snapshot().await.service_tier;
    }
    // 若非完整历史 fork，或 V2 且指定了角色，则应用角色。
    if !options.full_history_fork
        || (options.version == SpawnConfigVersion::V2 && options.role_name.is_some())
    {
        apply_spawn_agent_role(session, &mut config, options.role_name).await?;
        // V2 完整历史 fork 且无开发者指令时，回退使用回合的开发者指令。
        if options.version == SpawnConfigVersion::V2
            && options.full_history_fork
            && config.developer_instructions.is_none()
        {
            config
                .developer_instructions
                .clone_from(&turn.developer_instructions);
        }
    }
    // 计算请求的 tier（仅当配置允许暴露 spawn agent service tier 时保留）。
    let requested_tier = options
        .service_tier
        .filter(|_| turn.config.multi_agent_v2.expose_spawn_agent_service_tier);
    // 共享 tier 或有请求的 tier 时，应用 service tier。
    if shares_service_tier || requested_tier.is_some() {
        apply_spawn_agent_service_tier(session, &mut config, requested_tier.as_deref()).await?;
    }
    // 应用运行时覆盖（审批策略、cwd、权限档案等）。
    apply_spawn_agent_runtime_overrides(&mut config, turn)?;

    // 记住已应用的配置默认角色，以便冷恢复（cold reload）时重新应用其限制。
    let role_name = options
        .role_name
        .or_else(|| {
            (options.version == SpawnConfigVersion::V2
                && !options.full_history_fork
                && config
                    .agent_roles
                    .get(DEFAULT_ROLE_NAME)
                    .is_some_and(|role| role.config_file.is_some()))
            .then_some(DEFAULT_ROLE_NAME)
        })
        .map(str::to_owned);
    Ok(PreparedSpawnConfig {
        config,
        role_name,
        service_tier: requested_tier,
    })
}

/// 为新 spawn 的子代理构建基础配置快照。
///
/// 返回的配置从父代理的生效配置出发，然后刷新为**发起步骤**捕获的模型选择与推理设置，
/// 以及回合的运行时审批策略、沙箱与 cwd。角色相关的覆盖在此步骤之后叠加；
/// 跳过本辅助函数而直接克隆陈旧配置状态，可能导致子代理带着错误的 provider 或
/// 运行时策略启动。
pub(crate) fn build_agent_spawn_config(
    base_instructions: &BaseInstructions,
    step_context: &StepContext,
) -> Result<Config, String> {
    // 先构建共享配置。
    let mut config = build_agent_shared_config(step_context.turn.as_ref())?;
    let settings = &step_context.settings;
    // 模型名取自步骤设置中的模型信息。
    config.model = Some(settings.model_info.slug.clone());
    // 推理努力取步骤设置中的生效值。
    config.model_reasoning_effort = settings.effective_reasoning_effort();
    // 推理摘要取步骤设置中的值。
    config.model_reasoning_summary = Some(settings.reasoning_summary);
    // 基础指令文本与来源。
    config.base_instructions = Some(base_instructions.text.clone());
    config.base_instructions_provenance = base_instructions.provenance.clone();
    Ok(config)
}

/// 构建恢复（resume）子代理时使用的基础配置。
///
/// 与 spawn 的差别：恢复时基础指令来自 rollout/会话元数据，因此此处将
/// `base_instructions` 与其 provenance 置为 `None`。
pub(crate) fn build_agent_resume_config(turn: &TurnContext) -> Result<Config, String> {
    let mut config = build_agent_shared_config(turn)?;
    // 恢复场景：基础指令由 rollout/会话元数据提供，故此处清空。
    config.base_instructions = None;
    config.base_instructions_provenance = None;
    Ok(config)
}

/// 构建 spawn 与 resume 共用的配置部分。
fn build_agent_shared_config(turn: &TurnContext) -> Result<Config, String> {
    // 克隆回合配置作为基础。
    let base_config = turn.config.clone();
    let mut config = (*base_config).clone();
    // spawn 与 resume 都需要“普通 tier”，即便调用方使用的是自己的 tier。
    if let Some(tier) = turn.initial_settings.spawn_service_tier_override() {
        config.service_tier.clone_from(&tier.inherited_service_tier);
    }
    // 启用 SubagentDefaultContextLimits 时，清空模型上下文窗口与自动压缩限制。
    if config
        .features
        .enabled(Feature::SubagentDefaultContextLimits)
    {
        config.model_context_window = None;
        config.model_auto_compact_token_limit = None;
    }
    // 保留历史 fork 的激活状态，但不冻结父代理模型拥有的提示词；
    // 新子代理启动会从保留的快照中恢复配置偏好。
    config.token_budget = turn.configured_token_budget.clone();
    // 继承线程覆盖的仅直接（direct-only）工具命名空间。
    if let Some(thread_namespaces) = &turn.overridden_direct_only_tool_namespaces {
        config
            .code_mode
            .direct_only_tool_namespaces
            .clone_from(thread_namespaces);
    }
    // 模型与 provider。
    config.model = Some(turn.model_info().slug.clone());
    config.model_provider = turn.provider.info().clone();
    // 推理努力：优先取回合当前值，否则回退模型默认值。
    config.model_reasoning_effort = turn
        .reasoning_effort()
        .or(turn.model_info().default_reasoning_level.as_ref())
        .cloned();
    // 推理摘要取回合当前值。
    config.model_reasoning_summary = Some(turn.reasoning_summary());
    // 继承开发者指令（按原生继承规则）。
    config.developer_instructions = inherited_developer_instructions(turn);
    // 应用运行时覆盖。
    apply_spawn_agent_runtime_overrides(&mut config, turn)?;

    Ok(config)
}

/// 计算继承的开发者指令。
///
/// V2 下若配置了 `subagent_developer_instructions`，则优先使用它；
/// 否则使用回合自身的 `developer_instructions`。
pub(crate) fn inherited_developer_instructions(turn: &TurnContext) -> Option<String> {
    if turn.multi_agent_version == MultiAgentVersion::V2
        && let Some(instructions) = &turn.config.multi_agent_v2.subagent_developer_instructions
    {
        return Some(instructions.clone());
    }
    turn.developer_instructions.clone()
}

/// 拒绝完整历史 fork 时的 agent 类型覆盖。
fn reject_full_fork_agent_type_override(agent_type: Option<&str>) -> Result<(), String> {
    if agent_type.is_some() {
        return Err(
            "Full-history forked agents inherit the parent agent type; omit agent_type, or spawn without a full-history fork.".to_string());
    }
    Ok(())
}

/// 在把配置交给 `AgentControl` 之前，将仅存在于运行时的回合状态复制到子代理配置上。
///
/// 这些值由存活回合选择而非持久化配置决定，因此若保持陈旧，可能导致子代理与父代理
/// 在审批策略、cwd 或沙箱上不一致。
fn apply_spawn_agent_runtime_overrides(
    config: &mut Config,
    turn: &TurnContext,
) -> Result<(), String> {
    // 审批策略。
    config
        .permissions
        .approval_policy
        .set(turn.approval_policy())
        .map_err(|err| format!("approval_policy is invalid: {err}"))?;
    // 审批复核人。
    config.approvals_reviewer = turn.config.approvals_reviewer;
    // 当前工作目录（该字段已弃用，但此处仍使用）。
    #[allow(deprecated)]
    let turn_cwd = turn.cwd.clone();
    config.cwd = turn_cwd;
    // 权限档案（从回合配置的权限状态快照恢复）。
    config
        .permissions
        .set_permission_profile_from_session_snapshot(
            turn.config
                .permissions
                .permission_profile_state()
                .snapshot(),
        )
        .map_err(|err| format!("permission_profile is invalid: {err}"))?;
    Ok(())
}

/// 应用请求的 spawn agent 模型与推理努力覆盖。
///
/// 逻辑：
/// - 请求的模型/努力缺省时，回退到配置中的 `agent_default_subagent_model` /
///   `agent_default_subagent_reasoning_effort`；
/// - 两者均无则直接返回；
/// - 若指定了模型：
///   - 从模型管理器（离线策略）列出可用模型，按多 agent 版本筛选出匹配模型；
///   - 取该模型的模型信息；
///   - 设置模型名；若指定了推理努力则校验后设置，否则使用模型默认推理努力；
/// - 若仅指定了推理努力：
///   - 基于步骤设置中的当前模型校验并设置。
async fn apply_requested_spawn_agent_model_overrides(
    session: &Session,
    step_context: &StepContext,
    config: &mut Config,
    requested_model: Option<&str>,
    requested_reasoning_effort: Option<ReasoningEffort>,
) -> Result<(), String> {
    let turn = step_context.turn.as_ref();
    // 模型/努力请求缺省时，回退配置中的默认子代理设置。
    let requested_model = requested_model.or(turn.config.agent_default_subagent_model.as_deref());
    let requested_reasoning_effort = requested_reasoning_effort
        .or_else(|| turn.config.agent_default_subagent_reasoning_effort.clone());
    // 两者均无则无需覆盖。
    if requested_model.is_none() && requested_reasoning_effort.is_none() {
        return Ok(());
    }

    // 指定了模型时：查找、校验并设置模型与推理努力。
    if let Some(requested_model) = requested_model {
        // 离线列出可用模型。
        let available_models = session
            .services
            .models_manager
            .list_models(RefreshStrategy::Offline, config.http_client_factory())
            .await;
        // 查找匹配的模型名（并按多 agent 版本过滤）。
        let selected_model_name = find_spawn_agent_model_name(
            &available_models,
            requested_model,
            turn.multi_agent_version,
        )?;
        // 取得所选模型的模型信息。
        let selected_model_info = session
            .services
            .models_manager
            .get_model_info(&selected_model_name, &config.to_models_manager_config())
            .await;

        config.model = Some(selected_model_name.clone());
        if let Some(reasoning_effort) = requested_reasoning_effort {
            // 指定了推理努力：校验后设置。
            validate_spawn_agent_reasoning_effort(
                &selected_model_name,
                &selected_model_info.supported_reasoning_levels,
                &reasoning_effort,
            )?;
            config.model_reasoning_effort = Some(reasoning_effort);
        } else {
            // 未指定：使用模型默认推理努力。
            config.model_reasoning_effort = selected_model_info.default_reasoning_level.clone();
        }

        return Ok(());
    }

    // 仅指定了推理努力：基于当前步骤模型校验并设置。
    if let Some(reasoning_effort) = requested_reasoning_effort {
        validate_spawn_agent_reasoning_effort(
            &step_context.settings.model_info.slug,
            &step_context.settings.model_info.supported_reasoning_levels,
            &reasoning_effort,
        )?;
        config.model_reasoning_effort = Some(reasoning_effort);
    }

    Ok(())
}

/// 应用 spawn agent 的 service tier。
///
/// 逻辑：
/// - 若未显式请求 tier，则先通过 `service_tier` 读取当前共享/配置的 tier；
/// - 若最终 tier 为 `None` 或等于默认请求值（`SERVICE_TIER_DEFAULT_REQUEST_VALUE`），
///   则不做进一步校验并返回；
/// - 否则解析子代理模型，取得模型信息并校验 tier 是否受支持；
/// - 若为**显式请求**且不满足“模型支持 + 特性启用 + provider 允许”，则报错；
/// - 若模型不支持该 tier，则清空 `config.service_tier`。
pub(crate) async fn apply_spawn_agent_service_tier(
    session: &Session,
    config: &mut Config,
    requested: Option<&str>,
) -> Result<(), String> {
    // 未显式请求时，读取当前共享/配置的 tier。
    if requested.is_none() {
        config.service_tier =
            crate::agent::host::service_tier(session, config.service_tier.take()).await;
    }
    // 取最终要应用的 tier；没有或为默认请求值则直接返回。
    let Some(service_tier) = requested.or(config.service_tier.as_deref()) else {
        return Ok(());
    };
    if service_tier == SERVICE_TIER_DEFAULT_REQUEST_VALUE {
        return Ok(());
    }

    // 解析模型（用于 tier 校验）。
    let model = config.model.clone().ok_or_else(|| {
        "spawn_agent could not resolve the child model for service tier validation".to_string()
    })?;
    // 取得模型信息。
    let model_info = session
        .services
        .models_manager
        .get_model_info(model.as_str(), &config.to_models_manager_config())
        .await;

    // 判断模型是否支持该 tier。
    let supported = model_info.supports_service_tier(service_tier);
    // 显式请求但任一条件不满足时报错。
    if requested.is_some()
        && (!supported
            || !config.features.service_tier_enabled(service_tier)
            || !crate::client_common::provider_allows_service_tier(
                &config.model_provider,
                &model_info,
                service_tier,
            ))
    {
        return Err(format!(
            "Service tier `{service_tier}` is unavailable for model `{model}`. Omit service_tier to inherit the usual tier."
        ));
    }
    // 模型不支持时清空 tier（非显式请求场景）。
    if !supported {
        config.service_tier = None;
    }
    Ok(())
}

/// 将角色应用到子代理配置，并在模型或推理努力发生变化时校验推理努力。
async fn apply_spawn_agent_role(
    session: &Session,
    config: &mut Config,
    role_name: Option<&str>,
) -> Result<(), String> {
    // 记录应用角色前的模型与推理努力。
    let previous_model = config.model.clone();
    let previous_reasoning_effort = config.model_reasoning_effort.clone();
    // 应用角色到配置。
    apply_role_to_config(config, role_name).await?;
    // 模型与推理努力均未变化时，无需校验。
    if config.model == previous_model && config.model_reasoning_effort == previous_reasoning_effort
    {
        return Ok(());
    }

    // 无推理努力时无需校验。
    let Some(reasoning_effort) = config.model_reasoning_effort.clone() else {
        return Ok(());
    };
    // 解析模型（用于校验）。
    let model = config.model.clone().ok_or_else(|| {
        "spawn_agent could not resolve the child model for reasoning effort validation".to_string()
    })?;
    // 取得模型信息。
    let model_info = session
        .services
        .models_manager
        .get_model_info(&model, &config.to_models_manager_config())
        .await;
    // 合成（Synthetic）模型跳过校验。
    if model_info.origin == ModelOrigin::Synthetic {
        return Ok(());
    }

    // 校验推理努力是否受支持。
    validate_spawn_agent_reasoning_effort(
        &model,
        &model_info.supported_reasoning_levels,
        &reasoning_effort,
    )
}

/// 在可用模型列表中查找匹配的模型名。
///
/// 匹配条件：模型名相等，且该模型支持当前多 agent 后端。
/// 若找不到，则返回错误，并列出最多 `MAX_SPAWN_AGENT_MODEL_OVERRIDES` 个
/// 在模型选择器中可见且支持多 agent 后端的模型名作为可用提示。
fn find_spawn_agent_model_name(
    available_models: &[ModelPreset],
    requested_model: &str,
    multi_agent_version: MultiAgentVersion,
) -> Result<String, String> {
    available_models
        .iter()
        .find(|model| {
            model.model == requested_model
                && model_supports_multi_agent_backend(model, multi_agent_version)
        })
        .map(|model| model.model.clone())
        .ok_or_else(|| {
            // 收集可用模型名作为错误提示。
            let available = available_models
                .iter()
                .filter(|model| model.show_in_picker)
                .filter(|model| model_supports_multi_agent_backend(model, multi_agent_version))
                .take(MAX_SPAWN_AGENT_MODEL_OVERRIDES)
                .map(|model| model.model.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "Unknown model `{requested_model}` for spawn_agent. Available models: {available}"
            )
        })
}

/// 校验请求的推理努力是否在模型支持的推理努力列表中。
///
/// 支持则返回 `Ok(())`；否则返回错误，并列出模型支持的推理努力。
fn validate_spawn_agent_reasoning_effort(
    model: &str,
    supported_reasoning_levels: &[ReasoningEffortPreset],
    requested_reasoning_effort: &ReasoningEffort,
) -> Result<(), String> {
    // 在支持的列表中查找匹配项。
    if supported_reasoning_levels
        .iter()
        .any(|preset| &preset.effort == requested_reasoning_effort)
    {
        return Ok(());
    }

    // 收集支持的推理努力作为错误提示。
    let supported = supported_reasoning_levels
        .iter()
        .map(|preset| preset.effort.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "Reasoning effort `{requested_reasoning_effort}` is not supported for model `{model}`. Supported reasoning efforts: {supported}"
    ))
}