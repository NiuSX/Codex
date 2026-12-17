use super::ConfigEditsBuilder;                           // 配置编辑构建器（本实现为其中的方法）
use crate::config::Config;                               // 会话配置
use codex_model_provider_info::AMAZON_BEDROCK_PROVIDER_ID;        // Amazon Bedrock provider ID
use codex_model_provider_info::AMAZON_BEDROCK_RUNTIME_PROVIDER_ID; // Amazon Bedrock Runtime provider ID

impl ConfigEditsBuilder {
    /// 返回针对所选 Bedrock provider 需要从**用户配置**中清除的路径列表。
    ///
    /// 返回 `None` 的情形：
    /// - 当前 provider 不是 Amazon Bedrock（或 Bedrock Runtime）；
    /// - 用户配置层（active user layer）中未显式设置 `model_provider`；
    /// - 用户配置层的 `model_provider` 值与当前 provider ID 不一致。
    ///
    /// 返回 `Some(paths)` 时，`paths` 中每个路径都是一个字符串段序列（用于定位要清除的配置键），
    /// 依次清除：
    /// 1. `model_provider`（顶层键）；
    /// 2. `model_providers.<provider_id>.aws`（该 provider 的 AWS 配置子表）；
    /// 3. `model`（顶层键）。
    pub fn bedrock_provider_config_paths_to_clear(config: &Config) -> Option<Vec<Vec<String>>> {
        // 当前 provider ID。
        let provider_id = config.model_provider_id.as_str();
        // 仅处理 Amazon Bedrock（或 Bedrock Runtime）provider。
        if !matches!(
            provider_id,
            AMAZON_BEDROCK_PROVIDER_ID | AMAZON_BEDROCK_RUNTIME_PROVIDER_ID
        ) {
            return None;
        }

        // 读取当前生效的用户配置层；不存在则返回 None。
        let user_layer = config.config_layer_stack.get_active_user_layer()?;
        // 用户配置层必须显式将 `model_provider` 设为当前 provider ID，否则不处理。
        if user_layer
            .config
            .get("model_provider")
            .and_then(toml::Value::as_str)
            != Some(provider_id)
        {
            return None;
        }

        // 返回需要清除的路径列表。
        Some(vec![
            // 顶层 `model_provider`。
            vec!["model_provider".to_string()],
            // `model_providers.<provider_id>.aws` 子表。
            vec![
                "model_providers".to_string(),
                provider_id.to_string(),
                "aws".to_string(),
            ],
            // 顶层 `model`。
            vec!["model".to_string()],
        ])
    }
}