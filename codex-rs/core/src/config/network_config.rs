//! 网络配置物化：基于显式且已选定的输入构建网络配置。
//!
//! 在权限要求回退之前准备代理配置，确保不同调用方遵循一致的处理顺序。
//! 环境策略转换会移除监听地址，最终校验使用与命令执行相同的策略解析器。

use codex_config::NetworkConstraints;
use codex_config::Sourced;
use codex_config::permissions_toml::NetworkToml;
use codex_execpolicy::Policy;
use codex_features::FeatureToml;
use codex_features::FeaturesToml;
use codex_network_proxy::EnvironmentNetworkPolicy;
use codex_network_proxy::NetworkProxyConfig;
use codex_protocol::models::PermissionProfile;
use codex_utils_path_uri::Platform;

use super::NetworkProxySpec;
use super::permissions::apply_network_proxy_feature_config;

/// 环境网络策略配置错误。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("invalid portable environment network policy")]
pub struct EnvironmentNetworkConfigError;

/// 将环境网络配置转换为可移植策略，移除监听地址并拒绝不支持的控制器字段。
/// 域名和套接字配置可能被功能设置或网络要求覆盖，最终策略需单独校验。
pub fn project_environment_profile_network(
    network: Option<NetworkToml>,
) -> Result<Option<NetworkToml>, EnvironmentNetworkConfigError> {
    let Some(mut network) = network else {
        return Ok(None);
    };
    network.proxy_url = None;
    network.socks_url = None;
    let supported = NetworkToml {
        enabled: network.enabled,
        allow_upstream_proxy: network.allow_upstream_proxy,
        dangerously_allow_all_unix_sockets: network.dangerously_allow_all_unix_sockets,
        domains: network.domains.clone(),
        unix_sockets: network.unix_sockets.clone(),
        allow_local_binding: network.allow_local_binding,
        ..Default::default()
    };
    if network != supported {
        return Err(EnvironmentNetworkConfigError);
    }
    Ok(Some(network))
}

/// 使用原生环境解析器校验最终权限配置对应的网络策略。
/// 此处检查执行器路径语法，套接字支持情况由执行阶段检查。
pub fn validate_environment_network_policy(
    policy: &EnvironmentNetworkPolicy,
    permission_profile: &PermissionProfile,
    executor_os: Platform,
) -> Result<(), EnvironmentNetworkConfigError> {
    NetworkProxySpec::for_environment(
        /*controller*/ None,
        policy,
        permission_profile,
        &Policy::empty(),
        codex_network_proxy::LocalBindingPolicy::DefaultFalse,
    )
    .and_then(|spec| spec.build_config_state_for_spec(executor_os).map(|_| ()))
    .map_err(|_| EnvironmentNetworkConfigError)
}

/// 网络配置构建所需的输入参数。
pub struct NetworkConfigInputs<'a> {
    pub configured_proxy: NetworkProxyConfig,
    pub feature_enabled: bool,
    pub features: Option<&'a FeaturesToml>,
    pub candidate_permission_profile: &'a PermissionProfile,
    pub credential_broker_base_url: Option<&'a str>,
}

/// 已准备的代理配置，尚未应用托管网络要求。
pub struct PreparedNetworkConfig {
    pub(super) configured_proxy: NetworkProxyConfig,
}

impl PreparedNetworkConfig {
    /// 根据功能开关、权限配置和凭据代理地址准备基础网络配置。
    pub fn from_inputs(inputs: NetworkConfigInputs<'_>) -> Self {
        let NetworkConfigInputs {
            mut configured_proxy,
            feature_enabled,
            features,
            candidate_permission_profile,
            credential_broker_base_url,
        } = inputs;
        if feature_enabled
            && candidate_permission_profile
                .network_sandbox_policy()
                .is_enabled()
        {
            if let Some(FeatureToml::Config(config)) =
                features.and_then(|features| features.network_proxy.as_ref())
            {
                apply_network_proxy_feature_config(&mut configured_proxy, config);
            }
            configured_proxy.enabled = true;
        }
        configured_proxy.set_credential_broker_openai_base_url(credential_broker_base_url);
        Self { configured_proxy }
    }

    /// 在权限回退完成后应用托管网络要求并生成代理规格。
    pub fn build(
        self,
        requirements: Option<Sourced<NetworkConstraints>>,
        effective_permission_profile: &PermissionProfile,
    ) -> std::io::Result<Option<NetworkProxySpec>> {
        let has_requirements = requirements.is_some();
        let network = self.build_spec(requirements, effective_permission_profile)?;
        Ok(if has_requirements {
            Some(network)
        } else {
            network.enabled().then_some(network)
        })
    }

    /// 构建环境可移植网络策略，不受本地代理控制器功能开关限制。
    pub fn build_environment_policy(
        self,
        requirements: Option<Sourced<NetworkConstraints>>,
        effective_permission_profile: &PermissionProfile,
        has_selected_policy: bool,
    ) -> std::io::Result<Option<EnvironmentNetworkPolicy>> {
        let has_requirements = requirements.is_some();
        let network = self.build_spec(requirements, effective_permission_profile)?;
        Ok(
            (has_selected_policy || has_requirements || network.enabled())
                .then(|| network.environment_policy()),
        )
    }

    /// 合并基础代理配置、托管网络要求和最终生效的权限配置。
    fn build_spec(
        self,
        requirements: Option<Sourced<NetworkConstraints>>,
        effective_permission_profile: &PermissionProfile,
    ) -> std::io::Result<NetworkProxySpec> {
        let (requirements, source) = match requirements {
            Some(Sourced { value, source }) => (Some(value), Some(source)),
            None => (None, None),
        };
        let network = NetworkProxySpec::from_config_and_constraints(
            self.configured_proxy,
            requirements,
            effective_permission_profile,
        )
        .map_err(|error| {
            if let Some(source) = source.as_ref() {
                std::io::Error::new(
                    error.kind(),
                    format!("failed to build managed network proxy from {source}: {error}"),
                )
            } else {
                error
            }
        })?;

        Ok(network)
    }
}
#[cfg(test)]
#[path = "network_config_tests.rs"]
mod tests;
