//! 在启动与运行时发布两个阶段，以相同方式解析 Guardian 要求及保留的配置回退值。

use super::guardian_policy_config_from_requirements;
use super::normalize_guardian_policy_config;
use codex_config::ConfigRequirements;
use codex_config::ConfigRequirementsToml;
use codex_config::GuardianPolicySnapshot;
use codex_config::config_toml::AutoReviewToml;
use codex_protocol::config_types::ApprovalsReviewer;

impl super::Config {
    /// 应用 Guardian 策略快照，并重新计算策略文本与修订号。
    pub(crate) fn apply_guardian_policy(
        &mut self,
        snapshot: &GuardianPolicySnapshot,
    ) -> std::io::Result<()> {
        self.config_layer_stack.apply_guardian_policy(snapshot);
        let fallback = self.config_layer_stack.guardian_config()?;
        (self.guardian_policy_config, self.guardian_extra_policy) = resolve_guardian_policy_text(
            self.config_layer_stack.requirements_toml(),
            Some(&fallback),
        );
        self.guardian_policy_revision = snapshot.revision;
        Ok(())
    }
}

/// 优先使用 requirements 中的策略，缺失时回退到配置中的策略，并单独解析额外策略。
pub(crate) fn resolve_guardian_policy_text(
    requirements: &ConfigRequirementsToml,
    fallback: Option<&AutoReviewToml>,
) -> (Option<String>, Option<String>) {
    let policy = guardian_policy_config_from_requirements(requirements).or_else(|| {
        normalize_guardian_policy_config(fallback.and_then(|fallback| fallback.policy.as_deref()))
    });
    let extra = normalize_guardian_policy_config(requirements.guardian_extra_policy.as_deref());
    (policy, extra)
}

/// 解析实际生效的审核者且不改变原始请求；模型要求自动审核时强制使用 AutoReview，
/// 否则在约束允许时使用请求值，不允许则回退到约束值（受信任的私有审核者不传模型即可绕过模型强制审核）。
pub(crate) fn resolve_guardian_reviewer(
    requested: ApprovalsReviewer,
    model: Option<&str>,
    requirements: &ConfigRequirements,
) -> super::ConstraintResult<ApprovalsReviewer> {
    let reviewer = if model.is_some_and(|model| requirements.auto_review_required_for_model(model))
    {
        ApprovalsReviewer::AutoReview
    } else if requirements.approvals_reviewer.can_set(&requested).is_ok() {
        requested
    } else {
        requirements.approvals_reviewer.value()
    };
    requirements.approvals_reviewer.can_set(&reviewer)?;
    Ok(reviewer)
}