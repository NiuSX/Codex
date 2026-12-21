//! 将配置的令牌预算偏好与会话启动激活分开保存。
//! 新的子会话在应用其起始模型默认值前恢复此快照；
//! 历史分叉保留父会话的生效激活状态与原始快照。

// 引入父模块的配置类型
use super::Config;
// 引入约束结果类型
use super::ConstraintResult;
// 引入令牌预算配置类型
use super::TokenBudgetConfig;
// 引入特性枚举
use codex_features::Feature;

/// 会话应用实验性或模型自有的激活前的令牌预算偏好。
#[derive(Debug, Clone, PartialEq)]
pub struct TokenBudgetStartupConfig {
    // 是否启用令牌预算
    enabled: bool,
    // 可选的令牌预算配置
    token_budget: Option<TokenBudgetConfig>,
}

// Config 的令牌预算启动处理实现块
impl Config {
    /// 捕获已配置的偏好，先移除任何继承的启动激活状态。
    pub(crate) fn prepare_token_budget_for_startup(&mut self) -> ConstraintResult<()> {
        // 已有快照时先恢复其启用状态与预算配置
        if let Some(snapshot) = self.token_budget_startup_config.as_ref() {
            self.features
                .set_enabled(Feature::TokenBudget, snapshot.enabled)?;
            self.token_budget = snapshot.token_budget.clone();
        }
        // 记录当前启用状态与预算配置作为新快照
        self.token_budget_startup_config = Some(TokenBudgetStartupConfig {
            enabled: self.features.enabled(Feature::TokenBudget),
            token_budget: self.token_budget.clone(),
        });
        Ok(())
    }
}