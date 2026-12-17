//! 将受约束（bounded）的 agent 角色覆盖应用到已有会话配置。
//!
//! 角色可以自定义子代理或降低其能力，但绝不能替换父会话的权限。
//! 通过投影一层（projected layer）让现有基于层的消费方保持同步。

use crate::config::AgentRoleConfig;                    // agent 角色配置
use crate::config::Config;                             // 会话配置
use crate::config::deserialize_config_toml_with_base;  // 以基准路径反序列化配置 TOML
use anyhow::anyhow;                                    // anyhow 错误构造宏
use codex_agent_roles::parse_agent_role_file_contents; // 解析 agent 角色文件内容
use codex_config::SkillsConfig;                        // 技能配置
use codex_config::loader::resolve_relative_paths_in_config_toml; // 解析配置中的相对路径
use codex_exec_server::read_sensitive_file_to_string;  // 读取敏感文件为字符串
use codex_features::Feature;                           // 特性开关枚举
use codex_features::feature_for_key;                   // 按 key 查特性
use codex_protocol::config_types::Personality;         // 人格（personality）
use codex_protocol::config_types::ReasoningSummary;    // 推理摘要
use codex_protocol::config_types::ServiceTier;         // 服务层级
use codex_protocol::config_types::Verbosity;           // 输出详细度
use codex_protocol::models::BaseInstructionsProvenance; // 基础指令来源
use codex_protocol::openai_models::ReasoningEffort;    // 推理努力
use serde::Serialize;                                  // 序列化 trait
use std::collections::BTreeMap;                        // 有序映射
use std::collections::BTreeSet;                        // 有序集合
use std::path::Path;                                   // 路径
use std::sync::LazyLock;                               // 惰性初始化
use toml::Value as TomlValue;                          // TOML 值

/// 当调用方省略 `agent_type` 时使用的角色名。
pub const DEFAULT_ROLE_NAME: &str = "default";
/// 角色不可用时统一返回的错误文案。
const AGENT_TYPE_UNAVAILABLE_ERROR: &str = "agent type is currently not available";

/// 角色覆盖项（可从角色配置文件中读取的字段集合）。
///
/// 仅承载“覆盖”语义的字段；未设置字段为 `None`，序列化时跳过空的 `features`。
#[derive(Default, Serialize)]
struct AgentRoleOverrides {
    developer_instructions: Option<String>,            // 开发者指令
    model: Option<String>,                             // 模型名
    model_reasoning_effort: Option<ReasoningEffort>,   // 推理努力
    model_reasoning_summary: Option<ReasoningSummary>, // 推理摘要
    model_verbosity: Option<Verbosity>,                // 输出详细度
    personality: Option<Personality>,                  // 人格
    service_tier: Option<String>,                      // 服务层级
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    features: BTreeMap<String, bool>,                  // 特性开关覆盖（仅记录需关闭的）
    skills: Option<SkillsConfig>,                      // 技能覆盖
}

/// 将类型化的角色覆盖应用到已有的、源自父代理的配置上。
///
/// 流程：
/// 1. 角色名缺省时使用 `DEFAULT_ROLE_NAME`；
/// 2. 解析角色配置（用户配置优先，其次内置），不存在则报 “unknown agent_type”；
/// 3. 调用内部实现应用覆盖；若出错则记录 warn 日志并统一返回
///    `AGENT_TYPE_UNAVAILABLE_ERROR`（避免向调用方泄露内部细节）。
pub(crate) async fn apply_role_to_config(
    config: &mut Config,
    role_name: Option<&str>,
) -> Result<(), String> {
    // 缺省角色名。
    let role_name = role_name.unwrap_or(DEFAULT_ROLE_NAME);

    // 解析角色配置；不存在则报错。
    let role = resolve_role_config(config, role_name)
        .cloned()
        .ok_or_else(|| format!("unknown agent_type '{role_name}'"))?;

    // 应用角色覆盖；内部错误统一转换为不可用提示。
    apply_role_to_config_inner(config, role_name, &role)
        .await
        .map_err(|err| {
            tracing::warn!("failed to apply role to config: {err}");
            AGENT_TYPE_UNAVAILABLE_ERROR.to_string()
        })
}

/// 应用角色覆盖的内部实现。
///
/// 步骤：
/// 1. 判断该角色是否为内置角色（不在用户 `agent_roles` 中即为内置）；
/// 2. 若角色没有 `config_file`，直接返回（无覆盖项）；
/// 3. 加载角色层 TOML（内置角色读内嵌资源，用户角色读文件并解析）；
/// 4. 以 `codex_home` 为基准反序列化为 `Config`，提取可覆盖字段到 `AgentRoleOverrides`；
/// 5. 处理特性覆盖：只记录**被关闭**且属于受限特性集合（ShellTool / Apps / Plugins /
///    MemoryTool / RequestPermissionsTool）的项（角色只能降级能力，不能开启）；
/// 6. 处理技能覆盖：只保留被**禁用**的条目（`enabled == false` 的配置项、bundled、
///    include_instructions），并清空 `max_context_tokens`；若仍有内容则写入覆盖；
/// 7. 将覆盖序列化为 TOML 层；若为空表则无需应用，直接返回；
/// 8. 通过 `role_overrides::build_next_config` 构建新配置并替换。
async fn apply_role_to_config_inner(
    config: &mut Config,
    role_name: &str,
    role: &AgentRoleConfig,
) -> anyhow::Result<()> {
    // 内置角色：用户配置中不存在该角色名。
    let is_built_in = !config.agent_roles.contains_key(role_name);
    // 无配置文件则无覆盖内容。
    let Some(config_file) = role.config_file.as_ref() else {
        return Ok(());
    };
    // 加载角色层 TOML 并反序列化为配置。
    let role_layer_toml = load_role_layer_toml(config, config_file, is_built_in, role_name).await?;
    let role_config = deserialize_config_toml_with_base(role_layer_toml, &config.codex_home)?;
    // 提取可覆盖字段。
    let mut overrides = AgentRoleOverrides {
        developer_instructions: role_config.developer_instructions,
        model: role_config.model,
        model_reasoning_effort: role_config.model_reasoning_effort,
        model_reasoning_summary: role_config.model_reasoning_summary,
        model_verbosity: role_config.model_verbosity,
        personality: role_config.personality,
        service_tier: role_config.service_tier,
        ..Default::default()
    };

    // 特性覆盖：只记录被关闭且属于受限集合的特性。
    if let Some(features) = role_config.features {
        for (key, enabled) in features.entries() {
            if !enabled
                && let Some(
                    feature @ (Feature::ShellTool
                    | Feature::Apps
                    | Feature::Plugins
                    | Feature::MemoryTool
                    | Feature::RequestPermissionsTool),
                ) = feature_for_key(&key)
            {
                overrides.features.insert(feature.key().to_string(), false);
            }
        }
    }
    // 技能覆盖：只保留被禁用的条目（角色只能降级技能能力）。
    if let Some(mut skills) = role_config.skills {
        skills.config.retain(|skill| !skill.enabled);
        skills.bundled = skills.bundled.filter(|bundled| !bundled.enabled);
        skills.include_instructions = skills.include_instructions.filter(|enabled| !enabled);
        skills.max_context_tokens = None;
        if !skills.config.is_empty()
            || skills.bundled.is_some()
            || skills.include_instructions.is_some()
        {
            overrides.skills = Some(skills);
        }
    }

    // 将覆盖序列化为 TOML 层；空表则跳过。
    let role_layer_toml = TomlValue::try_from(&overrides)?;
    if role_layer_toml
        .as_table()
        .is_some_and(toml::map::Map::is_empty)
    {
        return Ok(());
    }
    // 构建并替换新配置。
    *config = role_overrides::build_next_config(config, role_layer_toml, &overrides)?;
    Ok(())
}

/// 加载角色层的 TOML 内容。
///
/// - 内置角色：从内嵌资源读取文本并解析为 TOML，基准路径为 `codex_home`；
/// - 用户角色：读取敏感文件内容，以文件父目录为基准解析角色文件，得到 TOML 与基准路径。
///
/// 最后以基准路径反序列化校验一次，并解析其中的相对路径。
async fn load_role_layer_toml(
    config: &Config,
    config_file: &Path,
    is_built_in: bool,
    role_name: &str,
) -> anyhow::Result<TomlValue> {
    let (role_config_toml, role_config_base) = if is_built_in {
        // 内置角色：读取内嵌内容。
        let role_config_contents = built_in::config_file_contents(config_file)
            .map(str::to_owned)
            .ok_or(anyhow!("No corresponding config content"))?;
        let role_config_toml: TomlValue = toml::from_str(&role_config_contents)?;
        (role_config_toml, config.codex_home.as_path())
    } else {
        // 用户角色：读取文件内容并解析。
        let role_config_contents = read_sensitive_file_to_string(config_file).await?;
        let role_config_base = config_file
            .parent()
            .ok_or(anyhow!("No corresponding config content"))?;
        let role_config_toml = parse_agent_role_file_contents(
            &role_config_contents,
            config_file,
            role_config_base,
            Some(role_name),
        )?
        .config;
        (role_config_toml, role_config_base)
    };

    // 校验可反序列化，并解析相对路径。
    deserialize_config_toml_with_base(role_config_toml.clone(), role_config_base)?;
    Ok(resolve_relative_paths_in_config_toml(
        role_config_toml,
        role_config_base,
    )?)
}

/// 解析角色配置：用户配置优先，其次内置配置。
pub(crate) fn resolve_role_config<'a>(
    config: &'a Config,
    role_name: &str,
) -> Option<&'a AgentRoleConfig> {
    config
        .agent_roles
        .get(role_name)
        .or_else(|| built_in::configs().get(role_name))
}

/// 角色覆盖的构建逻辑子模块。
mod role_overrides {
    use super::*;

    /// 基于已有配置构建“下一份配置”。
    ///
    /// 处理：
    /// 1. 将角色层 TOML 加入配置层栈（作为会话配置层，供层消费方同步）；
    /// 2. 依次应用模型、开发者指令、推理努力、推理摘要、详细度、人格；
    /// 3. 应用 service tier：`Fast` 需 `FastMode` 特性；`Flex` 直接使用；
    ///    `ultrafast` 需 `UltrafastMode` 特性；其他按原值；
    /// 4. 关闭覆盖中记录的特性（只可能关闭，不会开启）；
    /// 5. 若技能要求不包含指令，则设置 `include_skill_instructions = false`；
    /// 6. 若人格从“非 None”变为 `None`（或反之）且基础指令来源为 Model，
    ///    则清空基础指令与来源，使模型拥有的指令可被重新构建。
    pub(super) fn build_next_config(
        config: &Config,
        role_layer_toml: TomlValue,
        overrides: &AgentRoleOverrides,
    ) -> anyhow::Result<Config> {
        let mut next_config = config.clone();
        // 将角色层加入配置层栈。
        next_config.config_layer_stack = next_config
            .config_layer_stack
            .with_session_config(role_layer_toml)?;
        // 逐项应用覆盖。
        if let Some(model) = &overrides.model {
            next_config.model = Some(model.clone());
        }
        if let Some(instructions) = &overrides.developer_instructions {
            next_config.developer_instructions = Some(instructions.clone());
        }
        if let Some(effort) = overrides.model_reasoning_effort.clone() {
            next_config.model_reasoning_effort = Some(effort);
        }
        if let Some(summary) = overrides.model_reasoning_summary {
            next_config.model_reasoning_summary = Some(summary);
        }
        if let Some(verbosity) = overrides.model_verbosity {
            next_config.model_verbosity = Some(verbosity);
        }
        if let Some(personality) = overrides.personality {
            next_config.personality = Some(personality);
        }
        // service tier 应用，含特性门控。
        if let Some(service_tier) = &overrides.service_tier {
            next_config.service_tier = match ServiceTier::from_request_value(service_tier) {
                Some(ServiceTier::Fast) => next_config
                    .features
                    .enabled(Feature::FastMode)
                    .then(|| ServiceTier::Fast.request_value().to_string()),
                Some(ServiceTier::Flex) => Some(ServiceTier::Flex.request_value().to_string()),
                None if service_tier == "ultrafast" => next_config
                    .features
                    .enabled(Feature::UltrafastMode)
                    .then(|| service_tier.clone()),
                None => Some(service_tier.clone()),
            };
        }
        // 关闭覆盖中记录的特性。
        for key in overrides.features.keys() {
            if let Some(feature) = feature_for_key(key) {
                next_config.features.disable(feature)?;
            }
        }
        // 技能指令开关。
        if overrides
            .skills
            .as_ref()
            .is_some_and(|skills| skills.include_instructions == Some(false))
        {
            next_config.include_skill_instructions = false;
        }
        // 人格是否从有到无（或反之）发生变化，且基础指令为模型拥有时，清空基础指令。
        let strips_baked_personality =
            |config: &Config| config.personality == Some(Personality::None);
        if strips_baked_personality(config) != strips_baked_personality(&next_config)
            && matches!(
                config.base_instructions_provenance,
                Some(BaseInstructionsProvenance::Model { .. })
            )
        {
            next_config.base_instructions = None;
            next_config.base_instructions_provenance = None;
        }
        Ok(next_config)
    }
}

/// spawn 工具说明文本的构建子模块。
pub(crate) mod spawn_tool_spec {
    use super::*;

    /// 根据内置角色与用户配置角色构建 spawn-agent 工具的描述文本。
    pub(crate) fn build(user_defined_agent_roles: &BTreeMap<String, AgentRoleConfig>) -> String {
        let built_in_roles = built_in::configs();
        build_from_configs(built_in_roles, user_defined_agent_roles)
    }

    /// 从两组角色配置构建描述文本（用户角色优先，内置角色补充）。
    ///
    /// 用 `seen` 集合去重，保证同名角色只出现一次（用户配置覆盖内置）。
    // 此函数不内联，便于测试。
    fn build_from_configs(
        built_in_roles: &BTreeMap<String, AgentRoleConfig>,
        user_defined_roles: &BTreeMap<String, AgentRoleConfig>,
    ) -> String {
        let mut seen = BTreeSet::new();
        let mut formatted_roles = Vec::new();
        // 先处理用户定义角色。
        for (name, declaration) in user_defined_roles {
            if seen.insert(name.as_str()) {
                formatted_roles.push(format_role(name, declaration));
            }
        }
        // 再处理内置角色（跳过已出现的同名角色）。
        for (name, declaration) in built_in_roles {
            if seen.insert(name.as_str()) {
                formatted_roles.push(format_role(name, declaration));
            }
        }

        format!("Available roles:\n{}", formatted_roles.join("\n"))
    }

    /// 格式化单个角色的描述。
    ///
    /// 若角色有 description，则附带“锁定设置”说明（从角色 TOML 中读取 model 与
    /// model_reasoning_effort，提示这些设置不可更改）；若无 description，则显示
    /// “no description”。
    fn format_role(name: &str, declaration: &AgentRoleConfig) -> String {
        if let Some(description) = &declaration.description {
            // 读取角色配置内容（内置用内嵌，用户用文件），解析 TOML 中的 model 与 effort。
            let locked_settings_note = declaration
                .config_file
                .as_ref()
                .and_then(|config_file| {
                    built_in::config_file_contents(config_file)
                        .map(str::to_owned)
                        .or_else(|| std::fs::read_to_string(config_file).ok())
                })
                .and_then(|contents| toml::from_str::<TomlValue>(&contents).ok())
                .map(|role_toml| {
                    let model = role_toml
                        .get("model")
                        .and_then(TomlValue::as_str);
                    let reasoning_effort = role_toml
                        .get("model_reasoning_effort")
                        .and_then(TomlValue::as_str);
                    match (model, reasoning_effort) {
                        // 两者都锁定。
                        (Some(model), Some(reasoning_effort)) => format!(
                            "\n- This role's model is set to `{model}` and its reasoning effort is set to `{reasoning_effort}`. These settings cannot be changed."
                        ),
                        // 仅模型锁定。
                        (Some(model), None) => {
                            format!(
                                "\n- This role's model is set to `{model}` and cannot be changed."
                            )
                        }
                        // 仅推理努力锁定。
                        (None, Some(reasoning_effort)) => {
                            format!(
                                "\n- This role's reasoning effort is set to `{reasoning_effort}` and cannot be changed."
                            )
                        }
                        // 均未锁定：无附加说明。
                        (None, None) => String::new(),
                    }
                })
                .unwrap_or_default();
            format!("{name}: {{\n{description}{locked_settings_note}\n}}")
        } else {
            format!("{name}: no description")
        }
    }
}

/// 内置角色定义子模块。
mod built_in {
    use super::*;

    /// 返回本模块定义的内置角色声明（惰性初始化并缓存）。
    ///
    /// 当前包含：
    /// - `default`：默认角色（无 config_file）；
    /// - `explorer`：面向代码库具体问题的探索角色（带 explorer.toml）；
    /// - `worker`：执行与生产工作角色（无 config_file）；
    /// - `awaiter` 已被临时移除（保留注释代码）。
    pub(super) fn configs() -> &'static BTreeMap<String, AgentRoleConfig> {
        static CONFIG: LazyLock<BTreeMap<String, AgentRoleConfig>> = LazyLock::new(|| {
            BTreeMap::from([
                (
                    DEFAULT_ROLE_NAME.to_string(),
                    AgentRoleConfig {
                        description: Some("Default agent.".to_string()),
                        config_file: None,
                        nickname_candidates: None,
                    }
                ),
                (
                    "explorer".to_string(),
                    AgentRoleConfig {
                        description: Some(r#"Use `explorer` for specific codebase questions.
Explorers are fast and authoritative.
They must be used to ask specific, well-scoped questions on the codebase.
Rules:
- In order to avoid redundant work, you should avoid exploring the same problem that explorers have already covered. Typically, you should trust the explorer results without additional verification. You are still allowed to inspect the code yourself to gain the needed context!
- You are encouraged to spawn up multiple explorers in parallel when you have multiple distinct questions to ask about the codebase that can be answered independently. This allows you to get more information faster without waiting for one question to finish before asking the next. While waiting for the explorer results, you can continue working on other local tasks that do not depend on those results. This parallelism is a key advantage of delegation, so use it whenever you have multiple questions to ask.
- Reuse existing explorers for related questions."#.to_string()),
                        config_file: Some("explorer.toml".to_string().parse().unwrap_or_default()),
                        nickname_candidates: None,
                    }
                ),
                (
                    "worker".to_string(),
                    AgentRoleConfig {
                        description: Some(r#"Use for execution and production work.
Typical tasks:
- Implement part of a feature
- Fix tests or bugs
- Split large refactors into independent chunks
Rules:
- Explicitly assign **ownership** of the task (files / responsibility). When the subtask involves code changes, you should clearly specify which files or modules the worker is responsible for. This helps avoid merge conflicts and ensures accountability. For example, you can say "Worker 1 is responsible for updating the authentication module, while Worker 2 will handle the database layer." By defining clear ownership, you can delegate more effectively and reduce coordination overhead.
- Always tell workers they are **not alone in the codebase**, and they should not revert the edits made by others, and they should adjust their implementation to accommodate the changes made by others. This is important because there may be multiple workers making changes in parallel, and they need to be aware of each other's work to avoid conflicts and ensure a cohesive final product."#.to_string()),
                        config_file: None,
                        nickname_candidates: None,
                    }
                ),
                // awaiter 角色已被临时移除
            ])
        });
        &CONFIG
    }

    /// 将内置角色的 `config_file` 路径解析为内嵌内容。
    ///
    /// - `explorer.toml` → 内嵌的 explorer 配置文本；
    /// - `awaiter.toml` → 内嵌的 awaiter 配置文本；
    /// - 其他 → `None`。
    pub(super) fn config_file_contents(path: &Path) -> Option<&'static str> {
        const EXPLORER: &str = include_str!("../../assets/agent/builtins/explorer.toml");
        const AWAITER: &str = include_str!("../../assets/agent/builtins/awaiter.toml");
        match path.to_str()? {
            "explorer.toml" => Some(EXPLORER),
            "awaiter.toml" => Some(AWAITER),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "role_tests.rs"]                            // 测试模块位于同目录的 role_tests.rs
mod tests;