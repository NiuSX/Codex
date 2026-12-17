//! 会话启动时，基于已加载配置派生的指标。

use super::Config;
use codex_config::ConfigLayerSource;
use codex_config::ConfigLayerStack;
use codex_features::FEATURES;
use codex_features::Stage;
use codex_otel::SessionTelemetry;

/// 上报会话启动指标：对每个未移除且取值偏离默认值的功能，记录其状态计数。
pub(crate) fn emit_session_start_metrics(config: &Config, telemetry: &SessionTelemetry) {
    for feature in FEATURES {
        if matches!(feature.stage, Stage::Removed) {
            continue;
        }
        if config.features.enabled(feature.id) != feature.default_enabled {
            telemetry.counter(
                "codex.feature.state",
                /*inc*/ 1,
                &[
                    ("feature", feature.key),
                    ("value", &config.features.enabled(feature.id).to_string()),
                ],
            );
        }
    }
    #[cfg(windows)]
    crate::windows_system_config::emit_namespace_squatting_probe();
}

/// 即使已保存的关闭设置被更高优先级的会话设置覆盖，也会上报这些旧版多代理关闭来源（用户、项目、托管要求）。
pub(crate) fn legacy_multi_agent_disabled_sources(layers: &ConfigLayerStack) -> Vec<&'static str> {
    let mut user = None;
    let mut project = None;
    for layer in layers.layers_low_to_high() {
        let setting = match layer.name {
            ConfigLayerSource::User { .. } => &mut user,
            ConfigLayerSource::Project { .. } => &mut project,
            _ => continue,
        };
        if let Some(value) = layer
            .config
            .get("features")
            .and_then(|features| features.get("multi_agent"))
            .and_then(toml::Value::as_bool)
        {
            *setting = Some(value);
        }
    }
    let managed = layers
        .requirements()
        .feature_requirements
        .as_ref()
        .and_then(|requirements| requirements.value.entries.get("multi_agent"))
        .copied();
    [
        ("user", user),
        ("project", project),
        ("managed_requirement", managed),
    ]
    .into_iter()
    .filter_map(|(source, value)| (value == Some(false)).then_some(source))
    .collect()
}