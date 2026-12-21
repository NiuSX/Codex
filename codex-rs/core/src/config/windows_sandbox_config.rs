//! 配置的 Windows 沙箱模式与生效的本地后端。
//! 保留配置后端供远程继承使用；使用配置加载时解析的偏好应用本地推出。
//! 仅在引导加载完整配置后校验 MXC 需求。

// 引入配置类型
use super::Config;
// 引入生效权限选择类型
use super::EffectivePermissionSelection;
// 引入应用需求约束值的函数
use super::apply_requirement_constrained_value;
// 引入网络代理 TOML 配置函数
use super::network_proxy_toml_config;
// 引入按配置文件选择构建网络代理配置的函数
use super::permissions::network_proxy_config_for_profile_selection;
// 引入配置文件是否允许已配置网络代理的判断函数
use super::profile_allows_configured_network_proxy;
// 引入带来源的约束值类型
use codex_config::ConstrainedWithSource;
// 引入网络约束类型
use codex_config::NetworkConstraints;
// 引入带来源的配置值类型
use codex_config::Sourced;
// 引入配置 TOML 类型
use codex_config::config_toml::ConfigToml;
// 引入 Windows 沙箱模式 TOML 类型
use codex_config::types::WindowsSandboxModeToml;
// 引入特性 TOML 类型
use codex_features::FeaturesToml;
// 引入 Windows 沙箱级别类型
use codex_protocol::config_types::WindowsSandboxLevel;
// 引入权限配置文件类型
use codex_protocol::models::PermissionProfile;
// 引入沙箱类型
use codex_sandboxing::SandboxType;

// Config 的 Windows 沙箱配置实现块
impl Config {
    /// 拒绝非 MXC 选择而不修改最终配置。
    /// 在云端配置加载后、配置恢复回退之外调用。
    pub fn validate_windows_mxc_requirement(&self) -> std::io::Result<()> {
        self.validate_windows_mxc_requirement_from(self)
    }

    /// 使用单独加载的托管需求校验此执行配置。
    pub fn validate_windows_mxc_requirement_from(
        &self,
        policy_config: &Self,
    ) -> std::io::Result<()> {
        // 在 Windows 上要求 MXC 但本地未选择 MXC 时报错
        if cfg!(windows)
            && policy_config
                .config_layer_stack
                .requirements_toml()
                .windows
                .as_ref()
                .and_then(|windows| windows.require_mxc)
                == Some(true)
            && self.effective_local_windows_sandbox_type() != SandboxType::WindowsMxc
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "windows.require_mxc = true requires MXC to be selected on this Windows host",
            ));
        }
        Ok(())
    }

    /// 配置的后端，不含本地推出偏好；远程执行器继承此值。
    pub fn windows_sandbox_type_from_config(&self) -> SandboxType {
        self.permissions.windows_sandbox_type
    }

    /// 生效的本地后端，使用配置加载时解析的资格与可用性。
    pub fn effective_local_windows_sandbox_type(&self) -> SandboxType {
        resolve_windows_sandbox_type(self.windows_sandbox_type_from_config(), self.prefer_mxc)
    }
}

// 根据配置后端与 MXC 偏好解析生效的沙箱类型
pub(super) fn resolve_windows_sandbox_type(
    configured: SandboxType,
    prefer_mxc: bool,
) -> SandboxType {
    // 偏好 MXC 时返回 MXC，否则沿用配置值
    if prefer_mxc {
        SandboxType::WindowsMxc
    } else {
        configured
    }
}

// 已准备好的 Windows 沙箱配置
#[derive(Debug, PartialEq)]
pub struct PreparedWindowsSandboxConfig {
    /// 显式或受需求约束的模式；不含仅由特性派生的回退。
    pub mode: Option<WindowsSandboxModeToml>,
    /// 选定的实现，与旧版设置级别分开保存。
    pub sandbox_type: SandboxType,
    /// 应用 Windows 需求后的生效沙箱级别。
    pub level: WindowsSandboxLevel,
}

/// 将 Windows 需求应用到配置模式或特性派生的级别。
/// 特性派生的级别必须已反映托管特性需求。
pub fn prepare_windows_sandbox_config(
    configured_mode: Option<WindowsSandboxModeToml>,
    feature_level: WindowsSandboxLevel,
    constraint: &mut ConstrainedWithSource<Option<WindowsSandboxModeToml>>,
    warnings: &mut Vec<String>,
) -> std::io::Result<PreparedWindowsSandboxConfig> {
    // 显式配置 MXC 时先校验约束是否允许
    if configured_mode == Some(WindowsSandboxModeToml::Mxc) {
        constraint.can_set(&configured_mode)?;
    }
    // 未配置模式时由特性级别派生候选模式
    let selected_mode = configured_mode.or(match feature_level {
        WindowsSandboxLevel::Elevated => Some(WindowsSandboxModeToml::Elevated),
        WindowsSandboxLevel::RestrictedToken => Some(WindowsSandboxModeToml::Unelevated),
        WindowsSandboxLevel::Disabled => None,
    });
    // 应用需求约束值并收集警告
    apply_requirement_constrained_value("windows.sandbox", selected_mode, constraint, warnings)?;
    // 取约束后的生效模式
    let effective_mode = *constraint.get();
    // 存在需求来源时以生效模式为准，否则保留配置模式
    let mode = if constraint.source.is_some() {
        effective_mode
    } else {
        configured_mode
    };
    // 按生效模式映射沙箱类型与级别
    let (sandbox_type, level) = match effective_mode {
        Some(WindowsSandboxModeToml::Elevated) => (
            SandboxType::WindowsRestrictedToken,
            WindowsSandboxLevel::Elevated,
        ),
        Some(WindowsSandboxModeToml::Unelevated) => (
            SandboxType::WindowsRestrictedToken,
            WindowsSandboxLevel::RestrictedToken,
        ),
        Some(WindowsSandboxModeToml::Mxc) => {
            (SandboxType::WindowsMxc, WindowsSandboxLevel::Disabled)
        }
        None => (SandboxType::None, WindowsSandboxLevel::Disabled),
    };
    // 返回准备好的 Windows 沙箱配置
    Ok(PreparedWindowsSandboxConfig {
        mode,
        sandbox_type,
        level,
    })
}

/// 保留普通与托管的 MXC 退出选项以及网络绑定拒绝。
pub(super) fn config_allows_mxc(
    windows_sandbox_mode: &ConstrainedWithSource<Option<WindowsSandboxModeToml>>,
    permission_selection: &EffectivePermissionSelection<'_>,
    profiles_are_active: bool,
    permission_profile: Option<&PermissionProfile>,
    network_requirements: Option<&Sourced<NetworkConstraints>>,
    cfg: &ConfigToml,
    enable_network_proxy: bool,
) -> std::io::Result<bool> {
    // 显式禁用 MXC 或约束不允许 MXC 时返回 false
    if cfg.windows.as_ref().and_then(|windows| windows.allow_mxc) == Some(false)
        || windows_sandbox_mode
            .can_set(&Some(WindowsSandboxModeToml::Mxc))
            .is_err()
    {
        return Ok(false);
    }
    // 配置文件激活且允许时解析所选配置文件的本地绑定设置
    let profile_local_binding = if profiles_are_active
        && permission_profile.is_none_or(profile_allows_configured_network_proxy)
        && let Some(profile) = permission_selection.selected_profile_id
    {
        network_proxy_config_for_profile_selection(permission_selection.profiles.as_ref(), profile)?
            .allow_local_binding
    } else {
        None
    };
    // 综合判断配置是否允许 MXC
    Ok(windows_mxc_allowed_by_config(
        windows_sandbox_mode,
        network_requirements,
        cfg.features.as_ref(),
        enable_network_proxy,
        profile_local_binding,
    ))
}

/// 供远程选择共用的资格判断，在调用方解析其活动配置文件之后使用。
/// 托管网络需求优先于特性与配置文件的绑定限制。
pub fn windows_mxc_allowed_by_config(
    windows_sandbox_mode: &ConstrainedWithSource<Option<WindowsSandboxModeToml>>,
    network_requirements: Option<&Sourced<NetworkConstraints>>,
    features: Option<&FeaturesToml>,
    enable_network_proxy: bool,
    profile_local_binding: Option<bool>,
) -> bool {
    // 约束不允许 MXC 时返回 false
    if windows_sandbox_mode
        .can_set(&Some(WindowsSandboxModeToml::Mxc))
        .is_err()
    {
        return false;
    }
    // 按优先级确定本地绑定允许状态：托管需求 > 特性配置 > 配置文件
    let allow_local_binding = network_requirements
        .and_then(|requirements| requirements.value.allow_local_binding)
        .or_else(|| {
            network_proxy_toml_config(features)
                .filter(|config| enable_network_proxy && config.allow_local_binding == Some(false))
                .and_then(|config| config.allow_local_binding)
        })
        .or(profile_local_binding);
    // 显式拒绝本地绑定时不允许 MXC
    allow_local_binding != Some(false)
}

// 测试模块：Windows 沙箱配置测试
#[cfg(test)]
#[path = "windows_sandbox_config_tests.rs"]
mod tests;