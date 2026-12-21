// 引入网络约束配置类型
use codex_config::NetworkConstraints;
// 引入执行策略类型
use codex_execpolicy::Policy;
// 引入 MCP 网络策略元数据
use codex_mcp::NetworkPolicyMetadata;
// 引入被拦截请求观察者
use codex_network_proxy::BlockedRequestObserver;
// 引入配置重载器接口
use codex_network_proxy::ConfigReloader;
// 引入配置重载器 future 类型
use codex_network_proxy::ConfigReloaderFuture;
// 引入配置状态类型
use codex_network_proxy::ConfigState;
// 引入环境网络策略类型
use codex_network_proxy::EnvironmentNetworkPolicy;
// 引入本地绑定策略
use codex_network_proxy::LocalBindingPolicy;
// 引入托管代理路由类型
use codex_network_proxy::ManagedProxyRouting;
// 引入网络决策类型
use codex_network_proxy::NetworkDecision;
// 引入网络域名权限类型
use codex_network_proxy::NetworkDomainPermission;
// 引入网络策略决策器 trait
use codex_network_proxy::NetworkPolicyDecider;
// 引入网络代理类型
use codex_network_proxy::NetworkProxy;
// 引入网络代理审计元数据
use codex_network_proxy::NetworkProxyAuditMetadata;
// 引入网络代理配置类型
use codex_network_proxy::NetworkProxyConfig;
// 引入网络代理约束类型
use codex_network_proxy::NetworkProxyConstraints;
// 引入网络代理句柄类型
use codex_network_proxy::NetworkProxyHandle;
// 引入网络代理状态类型
use codex_network_proxy::NetworkProxyState;
// 引入应用环境策略函数
use codex_network_proxy::apply_environment_policy;
// 引入构建配置状态函数
use codex_network_proxy::build_config_state;
// 引入从配置生成环境策略函数
use codex_network_proxy::environment_policy_from_config;
// 引入解析主机与端口函数
use codex_network_proxy::host_and_port_from_network_addr;
// 仅在 Windows 或测试下引入托管代理端口函数
#[cfg(any(target_os = "windows", test))]
use codex_network_proxy::managed_proxy_ports;
// 引入主机名规范化函数
use codex_network_proxy::normalize_host;
// 引入策略与约束校验函数
use codex_network_proxy::validate_policy_against_constraints;
// 引入权限配置文件类型
use codex_protocol::models::PermissionProfile;
// 引入审批策略类型
use codex_protocol::protocol::AskForApproval;
// 引入平台类型
use codex_utils_path_uri::Platform;
// 引入 HashSet 集合类型
use std::collections::HashSet;
// 引入 IP 地址类型
use std::net::IpAddr;
// 引入原子引用计数类型
use std::sync::Arc;

// 网络代理规格，保存配置、约束与硬拒绝标记
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkProxySpec {
    // 原始基础配置
    base_config: NetworkProxyConfig,
    // 可选的托管约束需求
    requirements: Option<NetworkConstraints>,
    // 生效的代理配置
    config: NetworkProxyConfig,
    // 生效的约束
    constraints: NetworkProxyConstraints,
    // 是否对未命中允许列表的请求硬拒绝
    hard_deny_allowlist_misses: bool,
}

// MCP 网络路由信息：主代理许可、本地绑定策略与所有者策略
pub(crate) struct McpNetworkRoute<'a> {
    // 主代理是否允许使用
    pub(crate) primary_allows_proxy: bool,
    // 本地绑定策略
    pub(crate) local_binding: LocalBindingPolicy,
    // 可选的环境策略所有者
    pub(crate) owner: Option<&'a EnvironmentNetworkPolicy>,
}

// 已启动的网络代理，含代理实例、决策器与句柄
pub struct StartedNetworkProxy {
    // 代理实例
    proxy: NetworkProxy,
    // 可选的网络策略决策器
    network_policy_decider: Option<Arc<dyn NetworkPolicyDecider>>,
    // 保持生命周期的代理句柄
    _handle: NetworkProxyHandle,
}

// 已启动代理的实现块
impl StartedNetworkProxy {
    // 构造新的已启动代理
    fn new(
        proxy: NetworkProxy,
        handle: NetworkProxyHandle,
        network_policy_decider: Option<Arc<dyn NetworkPolicyDecider>>,
    ) -> Self {
        Self {
            proxy,
            network_policy_decider,
            _handle: handle,
        }
    }

    // 克隆并返回代理实例
    pub fn proxy(&self) -> NetworkProxy {
        self.proxy.clone()
    }

    // 返回可选的网络策略决策器
    pub(crate) fn network_policy_decider(&self) -> Option<Arc<dyn NetworkPolicyDecider>> {
        self.network_policy_decider.as_ref().map(Arc::clone)
    }
}

// 静态配置重载器，持有固定配置状态
#[derive(Clone)]
struct StaticNetworkProxyReloader {
    // 固定配置状态
    state: ConfigState,
}

// 静态重载器实现块
impl StaticNetworkProxyReloader {
    // 用给定状态构造重载器
    fn new(state: ConfigState) -> Self {
        Self { state }
    }
}

// 实现配置重载器 trait
impl ConfigReloader for StaticNetworkProxyReloader {
    // 静态重载器永不需要重载，返回 None
    fn maybe_reload(&self) -> ConfigReloaderFuture<'_, Option<ConfigState>> {
        Box::pin(async { Ok(None) })
    }

    // 立即重载时直接返回当前状态副本
    fn reload_now(&self) -> ConfigReloaderFuture<'_, ConfigState> {
        Box::pin(async { Ok(self.state.clone()) })
    }

    // 返回重载器来源标签
    fn source_label(&self) -> String {
        "StaticNetworkProxyReloader".to_string()
    }
}

// 网络代理规格实现块
impl NetworkProxySpec {
    // 返回代理是否启用
    pub(crate) fn enabled(&self) -> bool {
        self.config.enabled
    }

    // 返回凭据代理是否启用
    pub(crate) fn credential_broker_enabled(&self) -> bool {
        self.enabled() && self.config.credential_broker && self.constraints.enabled != Some(false)
    }

    // 返回代理的主机与端口字符串
    pub fn proxy_host_and_port(&self) -> String {
        host_and_port_from_network_addr(&self.config.proxy_url, /*default_port*/ 3128)
    }

    // 返回是否启用透明 TCP
    pub fn transparent_tcp(&self) -> bool {
        self.config.transparent_tcp
    }

    // 返回是否启用 SOCKS5
    pub fn socks_enabled(&self) -> bool {
        self.config.enable_socks5
    }

    // 返回已配置的代理端口列表
    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn configured_proxy_ports(&self) -> std::io::Result<Vec<u16>> {
        managed_proxy_ports(&self.config).map_err(std::io::Error::other)
    }

    // 返回是否允许本地绑定
    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn allow_local_binding(&self) -> bool {
        self.config.allow_local_binding()
    }

    // 返回 Windows 沙箱代理监听器与预配设置
    #[cfg(target_os = "windows")]
    pub fn windows_sandbox_proxy_listeners(
        &self,
    ) -> std::io::Result<(
        codex_windows_sandbox::WindowsSandboxProvisioningSettings,
        codex_windows_sandbox::WindowsSandboxProxyListeners,
    )> {
        // 未启用时返回默认空设置
        if !self.config.enabled {
            return Ok((
                codex_windows_sandbox::WindowsSandboxProvisioningSettings::default(),
                codex_windows_sandbox::WindowsSandboxProxyListeners::default(),
            ));
        }

        // 获取代理端口列表
        let proxy_ports = self.configured_proxy_ports()?;
        // 从代理地址解析 HTTP 端口
        let http_port = self
            .proxy_host_and_port()
            .rsplit_once(':')
            .and_then(|(_, port)| port.parse::<u16>().ok())
            .ok_or_else(|| std::io::Error::other("invalid HTTP proxy listener port"))?;
        // 若启用 SOCKS5 则找出其端口
        let socks_port = self.config.enable_socks5.then(|| {
            proxy_ports
                .iter()
                .copied()
                .find(|port| *port != http_port)
                .unwrap_or(http_port)
        });
        // 组装预配设置与监听器信息
        Ok((
            codex_windows_sandbox::WindowsSandboxProvisioningSettings {
                proxy_ports,
                allow_local_binding: self.config.allow_local_binding(),
            },
            codex_windows_sandbox::WindowsSandboxProxyListeners {
                http_ports: vec![http_port],
                socks_ports: socks_port.into_iter().collect(),
            },
        ))
    }

    // 从配置、约束与权限配置文件构造规格
    pub fn from_config_and_constraints(
        config: NetworkProxyConfig,
        requirements: Option<NetworkConstraints>,
        permission_profile: &PermissionProfile,
    ) -> std::io::Result<Self> {
        // 保存原始配置副本
        let base_config = config.clone();
        // 判断是否仅允许托管域名（未命中即硬拒绝）
        let hard_deny_allowlist_misses = requirements
            .as_ref()
            .is_some_and(Self::managed_allowed_domains_only);
        // 应用需求约束生成最终配置与约束
        let (config, constraints) = if let Some(requirements) = requirements.as_ref() {
            Self::apply_requirements(
                config,
                requirements,
                permission_profile,
                hard_deny_allowlist_misses,
            )
        } else {
            (config, NetworkProxyConstraints::default())
        };
        // 校验本地 AWS SigV4 钩子需要凭据遮蔽特性
        if config.enabled
            && config.mitm
            && !config.credential_broker
            && config
                .mitm_hooks
                .iter()
                .any(|hook| hook.actions.aws_sigv4.is_some())
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "local AWS SigV4 hooks require features.credential_masking for protected shell snapshots",
            ));
        }
        // 校验最终策略是否满足约束
        validate_policy_against_constraints(&config, &constraints).map_err(|err| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("network proxy constraints are invalid: {err}"),
            )
        })?;
        // 构造并返回网络代理规格
        Ok(Self {
            base_config,
            requirements,
            config,
            constraints,
            hard_deny_allowlist_misses,
        })
    }

    // 启动托管网络代理并返回已启动实例
    #[allow(clippy::too_many_arguments)]
    pub async fn start_proxy(
        &self,
        permission_profile: &PermissionProfile,
        managed_proxy_routing: ManagedProxyRouting,
        local_binding_policy: LocalBindingPolicy,
        policy_decider: Option<Arc<dyn NetworkPolicyDecider>>,
        blocked_request_observer: Option<Arc<dyn BlockedRequestObserver>>,
        enable_network_approval_flow: bool,
        audit_metadata: NetworkProxyAuditMetadata,
    ) -> std::io::Result<StartedNetworkProxy> {
        // 构建带审计元数据的代理状态
        let state = self.build_state_with_audit_metadata(
            audit_metadata,
            Platform::native(),
            local_binding_policy,
        )?;
        // 决定实际生效的决策器
        let active_decider: Option<Arc<dyn NetworkPolicyDecider>> =
            if !enable_network_approval_flow || self.hard_deny_allowlist_misses {
                None
            } else if policy_decider.is_none() && Self::managed_sandbox_active(permission_profile) {
                Some(Arc::new(|_request| async {
                    NetworkDecision::ask("not_allowed")
                }))
            } else {
                policy_decider.clone()
            };
        // 启动托管代理
        let (proxy, handle) = NetworkProxy::start_managed(
            state,
            managed_proxy_routing,
            active_decider,
            blocked_request_observer,
        )
        .await
        .map_err(std::io::Error::other)?;
        // 包装并返回已启动代理
        Ok(StartedNetworkProxy::new(proxy, handle, policy_decider))
    }

    // 针对给定权限配置文件重新计算规格
    pub(crate) fn recompute_for_permission_profile(
        &self,
        permission_profile: &PermissionProfile,
    ) -> std::io::Result<Self> {
        Self::from_config_and_constraints(
            self.base_config.clone(),
            self.requirements.clone(),
            permission_profile,
        )
    }

    // 返回不含控制器运行时设置的代理激活与流量策略
    pub fn environment_policy(&self) -> EnvironmentNetworkPolicy {
        environment_policy_from_config(&self.config, self.hard_deny_allowlist_misses)
    }

    // 为特定环境组合控制器、策略与本地绑定生成规格
    pub(crate) fn for_environment(
        controller: Option<&Self>,
        policy: &EnvironmentNetworkPolicy,
        permission_profile: &PermissionProfile,
        exec_policy: &Policy,
        local_binding_policy: LocalBindingPolicy,
    ) -> std::io::Result<Self> {
        Self::compose_environment_policy(
            controller,
            policy,
            permission_profile,
            exec_policy,
            Some(local_binding_policy),
        )
    }

    // 组合环境策略，处理控制器、所有者、允许列表与拒绝列表扩展
    fn compose_environment_policy(
        controller: Option<&Self>,
        policy: &EnvironmentNetworkPolicy,
        permission_profile: &PermissionProfile,
        exec_policy: &Policy,
        routed_binding: Option<LocalBindingPolicy>,
    ) -> std::io::Result<Self> {
        // 权限禁用时不允许环境网络策略
        if routed_binding.is_some() && matches!(permission_profile, PermissionProfile::Disabled) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "environment network policy requires managed network enforcement",
            ));
        }
        // 控制器代理被禁用时不允许覆盖
        if routed_binding.is_some() && controller.is_some_and(|controller| !controller.enabled()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "environment network policy cannot override a disabled controller proxy",
            ));
        }
        // 根据是否存在控制器构造初始规格
        let mut spec = match controller {
            Some(controller) => controller.recompute_for_permission_profile(permission_profile)?,
            None => Self::from_config_and_constraints(
                NetworkProxyConfig {
                    enabled: true,
                    // 无控制器时由所有者提供全部权限上限
                    dangerously_allow_all_unix_sockets: Some(true),
                    allow_local_binding: Some(policy.allow_local_binding.unwrap_or(false)),
                    ..NetworkProxyConfig::default()
                },
                /*requirements*/ None,
                permission_profile,
            )?,
        };
        // 应用环境策略到规格配置
        apply_environment_policy(policy, &mut spec.config);
        // 解析并设置本地绑定策略
        spec.config.allow_local_binding =
            Some(routed_binding.unwrap_or_default().resolve(&spec.config));
        // 保存受保护拒绝列表
        let protected_denials = spec.config.denied_domains().unwrap_or_default();

        // 固定控制器允许列表保持为上限；可扩展列表仅作基线
        // 无托管审批的配置文件不得复用其他配置文件缓存的审批
        let fixed_allowlist = spec.hard_deny_allowlist_misses
            || spec.constraints.allowlist_expansion_enabled == Some(false);
        spec.hard_deny_allowlist_misses |= policy.managed_allowed_domains_only
            || !Self::managed_sandbox_active(permission_profile);
        let allow_owner_grants = !spec.hard_deny_allowlist_misses && !fixed_allowlist;
        if fixed_allowlist {
            spec.constraints.allowlist_expansion_enabled = None;
        } else {
            spec.constraints.allowed_domains =
                Some(spec.config.allowed_domains().unwrap_or_default());
            spec.constraints.allowlist_expansion_enabled = Some(allow_owner_grants);
        }
        spec.constraints.denylist_expansion_enabled = Some(true);

        // 已保存授权可扩展可审查所有者策略；所有者拒绝最后恢复
        let (allowed_domains, denied_domains) = exec_policy.compiled_network_domains();
        spec.config.apply_saved_domain_rules(
            if allow_owner_grants {
                allowed_domains
            } else {
                Vec::new()
            },
            &denied_domains,
        );
        // 恢复受保护的拒绝域名
        for host in protected_denials {
            spec.config.upsert_domain_permission(
                host,
                NetworkDomainPermission::Deny,
                normalize_host,
            );
        }
        // 记录拒绝列表约束
        spec.constraints.denied_domains = spec.config.denied_domains();
        // 有路由绑定时校验策略是否满足约束
        if routed_binding.is_some() {
            validate_policy_against_constraints(&spec.config, &spec.constraints).map_err(
                |error| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!(
                            "environment network policy violates managed requirements: {error}"
                        ),
                    )
                },
            )?;
        }
        // 输出解析后的环境网络策略调试日志
        tracing::debug!(
            controller_policy = ?controller.map(Self::environment_policy),
            controller_allow_all_unix_sockets = ?controller.and_then(|spec| spec.config.dangerously_allow_all_unix_sockets),
            attachment_policy = ?policy,
            effective_policy = ?spec.environment_policy(),
            "resolved environment network policy"
        );
        // 返回组合后的规格
        Ok(spec)
    }

    // 推导受信任 MCP 服务器可对一次调用施加的网络限制
    #[cfg_attr(not(test), expect(dead_code, reason = "used by the next PR"))]
    pub(crate) fn mcp_network_policy(
        controller: Option<&Self>,
        controller_profile: &PermissionProfile,
        route: McpNetworkRoute<'_>,
        permission_profile: &PermissionProfile,
        approval_policy: AskForApproval,
        exec_policy: &Policy,
    ) -> std::io::Result<NetworkPolicyMetadata> {
        // 判断直接网络是否启用
        let direct_network = permission_profile.network_sandbox_policy().is_enabled();
        // 判断代理是否激活：有所有者时看控制器或直接网络，否则看主代理与控制器
        let proxy_active = match route.owner {
            Some(owner) => controller.map_or(owner.requires_proxy || direct_network, Self::enabled),
            None => route.primary_allows_proxy && controller.is_some_and(Self::enabled),
        };
        // 判断网络是否整体启用
        let network_enabled = proxy_active || (route.owner.is_none() && direct_network);
        // 根据路由所有者构造规格
        let spec = if let Some(owner) = route.owner {
            // 离线文件工具保留所有者流量规则但无需可启动代理
            Self::compose_environment_policy(
                controller,
                owner,
                permission_profile,
                exec_policy,
                proxy_active.then_some(route.local_binding),
            )?
        } else if let Some(controller) = controller
            && proxy_active
        {
            // 路由控制器使用线程配置文件，即使调用来自其他执行器
            let spec = controller.recompute_for_permission_profile(controller_profile)?;
            spec.with_exec_policy_network_rules(exec_policy)
                .unwrap_or(spec)
        } else {
            // 直接调用保留管理策略但不导入未使用代理设置
            Self::from_config_and_constraints(
                Default::default(),
                controller.and_then(|controller| controller.requirements.clone()),
                controller_profile,
            )?
        };

        // 取出生效配置
        let config = spec.config;
        // 仅托管调用且启用审批时由原生决策器审查新未命中
        let can_review = (route.owner.is_some() || spec.requirements.is_some())
            && Self::managed_sandbox_active(permission_profile)
            && approval_policy != AskForApproval::Never;
        // 仅域名 MCP 契约无法在连接时检查 DNS 答案
        // 本地访问受限时只有显式 IP 授权才可转发
        let require_ip_literal = proxy_active && !route.local_binding.resolve(&config);
        // MXC 执行器不能以显式本地绑定拒绝启动活动代理
        let can_route =
            !(require_ip_literal && route.local_binding == LocalBindingPolicy::RequireTrue);
        // 获取允许域名列表
        let mut allowed_domains = config.allowed_domains().unwrap_or_default();
        // 需要 IP 字面量时过滤掉通配符与非 IP 规则
        if require_ip_literal {
            allowed_domains.retain(|rule| {
                !rule.contains(['*', '?']) && normalize_host(rule).parse::<IpAddr>().is_ok()
            });
        }
        // 获取拒绝域名列表
        let denied_domains = config.denied_domains().unwrap_or_default();
        // 接收方无法提示审查或执行代理钩子的逐请求限制
        let mut additional_denials = config.review_domains;
        if proxy_active {
            additional_denials.extend(
                config
                    .mitm_hooks
                    .iter()
                    .map(|hook| normalize_host(&hook.host)),
            );
        }
        // 组装并返回 MCP 网络策略元数据
        Ok(NetworkPolicyMetadata {
            enabled: network_enabled && can_route && spec.constraints.enabled != Some(false),
            mode: config.mode,
            allowed_domains,
            denied_domains: Self::merge_domain_lists(denied_domains, &additional_denials),
            hard_deny_allowlist_misses: require_ip_literal
                || spec.hard_deny_allowlist_misses
                || (proxy_active && !can_review),
        })
    }

    // 合并执行策略中的网络规则生成新规格
    pub(crate) fn with_exec_policy_network_rules(
        &self,
        exec_policy: &Policy,
    ) -> std::io::Result<Self> {
        // 克隆当前规格并应用已保存规则
        let mut spec = self.clone();
        let (allowed, denied) = exec_policy.compiled_network_domains();
        spec.config.apply_saved_domain_rules(allowed, &denied);
        // 校验通过则直接返回
        if validate_policy_against_constraints(&spec.config, &spec.constraints).is_ok() {
            return Ok(spec);
        }
        // 过期授权不能使已保存拒绝失效，固定拒绝列表保留原配置集
        spec.config.domains.clone_from(&self.config.domains);
        spec.config.apply_saved_domain_rules(Vec::new(), &denied);
        // 再次校验并返回
        validate_policy_against_constraints(&spec.config, &spec.constraints).map_err(|err| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("network proxy constraints are invalid: {err}"),
            )
        })?;
        Ok(spec)
    }

    // 将本规格的配置状态应用到已启动的代理
    pub(crate) async fn apply_to_started_proxy(
        &self,
        started_proxy: &StartedNetworkProxy,
    ) -> std::io::Result<()> {
        // 构建配置状态
        let state = self
            .build_config_state_for_spec(Platform::from_platform_os(Some(std::env::consts::OS)))?;
        // 替换已启动代理的配置状态
        started_proxy
            .proxy()
            .replace_config_state(state)
            .await
            .map_err(|err| {
                std::io::Error::other(format!("failed to update network proxy state: {err}"))
            })
    }

    // 构建带审计元数据与本地绑定策略的代理状态
    pub(crate) fn build_state_with_audit_metadata(
        &self,
        audit_metadata: NetworkProxyAuditMetadata,
        executor_os: Platform,
        local_binding_policy: LocalBindingPolicy,
    ) -> std::io::Result<NetworkProxyState> {
        // 构建配置状态
        let state = self.build_config_state_for_spec(executor_os)?;
        // 用静态重载器包装
        let reloader = Arc::new(StaticNetworkProxyReloader::new(state.clone()));
        // 返回带重载器、审计元数据与本地绑定策略的状态
        Ok(NetworkProxyState::with_reloader_and_audit_metadata(
            state,
            reloader,
            audit_metadata,
            local_binding_policy,
        ))
    }

    // 为规格构建配置状态，必要时关闭凭据代理
    pub(super) fn build_config_state_for_spec(
        &self,
        executor_os: Platform,
    ) -> std::io::Result<ConfigState> {
        // 克隆配置
        let mut config = self.config.clone();
        if !self.enabled() {
            // 保留的托管约束不得让凭据代理在禁用代理时激活
            config.set_credential_broker_enabled(/*enabled*/ false);
        }
        // 构建配置状态并映射错误
        build_config_state(config, self.constraints.clone(), executor_os).map_err(|err| {
            std::io::Error::other(format!("failed to build network proxy state: {err}"))
        })
    }

    // 将托管需求应用到配置并生成约束
    fn apply_requirements(
        mut config: NetworkProxyConfig,
        requirements: &NetworkConstraints,
        permission_profile: &PermissionProfile,
        hard_deny_allowlist_misses: bool,
    ) -> (NetworkProxyConfig, NetworkProxyConstraints) {
        // 初始化约束
        let mut constraints = NetworkProxyConstraints::default();
        // 计算允许列表是否可扩展
        let allowlist_expansion_enabled =
            Self::allowlist_expansion_enabled(permission_profile, hard_deny_allowlist_misses);
        // 计算拒绝列表是否可扩展
        let denylist_expansion_enabled = Self::denylist_expansion_enabled(permission_profile);

        // 应用启用开关
        if let Some(enabled) = requirements.enabled {
            config.enabled = enabled;
            constraints.enabled = Some(enabled);
        }
        // 应用 HTTP 端口
        if let Some(http_port) = requirements.http_port {
            config.proxy_url = format!("http://127.0.0.1:{http_port}");
        }
        // 应用 SOCKS 端口
        if let Some(socks_port) = requirements.socks_port {
            config.socks_url = format!("http://127.0.0.1:{socks_port}");
        }
        // 应用透明 TCP 设置
        if let Some(transparent_tcp) = requirements.transparent_tcp {
            config.transparent_tcp = transparent_tcp;
        }
        // 应用是否允许上游代理
        if let Some(allow_upstream_proxy) = requirements.allow_upstream_proxy {
            config.allow_upstream_proxy = allow_upstream_proxy;
            constraints.allow_upstream_proxy = Some(allow_upstream_proxy);
        }
        // 应用是否允许非回环代理
        if let Some(dangerously_allow_non_loopback_proxy) =
            requirements.dangerously_allow_non_loopback_proxy
        {
            config.dangerously_allow_non_loopback_proxy = dangerously_allow_non_loopback_proxy;
            constraints.dangerously_allow_non_loopback_proxy =
                Some(dangerously_allow_non_loopback_proxy);
        }
        // 应用是否允许所有 Unix socket
        if let Some(dangerously_allow_all_unix_sockets) =
            requirements.dangerously_allow_all_unix_sockets
        {
            config.dangerously_allow_all_unix_sockets = Some(dangerously_allow_all_unix_sockets);
            constraints.dangerously_allow_all_unix_sockets =
                Some(dangerously_allow_all_unix_sockets);
        }
        // 计算托管允许域名集合
        let managed_allowed_domains = if hard_deny_allowlist_misses {
            Some(
                requirements
                    .domains
                    .as_ref()
                    .and_then(codex_config::NetworkDomainPermissionsToml::allowed_domains)
                    .unwrap_or_default(),
            )
        } else {
            requirements
                .domains
                .as_ref()
                .and_then(codex_config::NetworkDomainPermissionsToml::allowed_domains)
        };
        // 应用托管允许域名并处理扩展
        if let Some(managed_allowed_domains) = managed_allowed_domains {
            // 托管需求作为基线允许列表，用户项可扩展除非处于仅托管模式
            let effective_allowed_domains = if allowlist_expansion_enabled {
                Self::merge_domain_lists(
                    managed_allowed_domains.clone(),
                    config.allowed_domains().as_deref().unwrap_or(&[]),
                )
            } else {
                managed_allowed_domains.clone()
            };
            config.set_allowed_domains(effective_allowed_domains);
            constraints.allowed_domains = Some(managed_allowed_domains);
            constraints.allowlist_expansion_enabled = Some(allowlist_expansion_enabled);
        }
        // 获取托管拒绝域名集合
        let managed_denied_domains = requirements
            .domains
            .as_ref()
            .and_then(codex_config::NetworkDomainPermissionsToml::denied_domains);
        // 应用托管拒绝域名并处理扩展
        if let Some(mut managed_denied_domains) = managed_denied_domains {
            // 托管允许列表可能包含被拒绝选择器的遮蔽拼写，需显式拒绝供文本执行器使用
            let denied: HashSet<_> = managed_denied_domains
                .iter()
                .filter_map(|pattern| codex_network_proxy::canonical_deny_pattern(pattern).ok())
                .collect();
            for pattern in constraints.allowed_domains.iter().flatten() {
                if codex_network_proxy::canonical_review_pattern(pattern)
                    .is_ok_and(|selector| denied.contains(&selector))
                {
                    managed_denied_domains.push(pattern.clone());
                }
            }
            // 拒绝列表可扩展时合并用户拒绝项，否则固定为托管集合
            let effective_denied_domains = if denylist_expansion_enabled {
                Self::merge_domain_lists(
                    managed_denied_domains.clone(),
                    config.denied_domains().as_deref().unwrap_or(&[]),
                )
            } else {
                managed_denied_domains.clone()
            };
            config.set_denied_domains(effective_denied_domains);
            constraints.denied_domains = Some(managed_denied_domains);
            constraints.denylist_expansion_enabled = Some(denylist_expansion_enabled);
        }
        // 合并审查域名
        if let Some(review_domains) = &requirements.review_domains {
            config.review_domains =
                Self::merge_domain_lists(review_domains.clone(), &config.review_domains);
        }
        // 应用 Unix socket 允许列表
        if requirements.unix_sockets.is_some() {
            let allow_unix_sockets = requirements
                .unix_sockets
                .as_ref()
                .map(codex_config::NetworkUnixSocketPermissionsToml::allow_unix_sockets)
                .unwrap_or_default();
            config.set_allow_unix_sockets(allow_unix_sockets.clone());
            constraints.allow_unix_sockets = Some(allow_unix_sockets);
        }
        // 应用本地绑定设置
        if let Some(allow_local_binding) = requirements.allow_local_binding {
            config.allow_local_binding = Some(allow_local_binding);
            constraints.allow_local_binding = Some(allow_local_binding);
        }

        // 返回应用后的配置与约束
        (config, constraints)
    }

    // 判断允许列表是否可扩展
    fn allowlist_expansion_enabled(
        permission_profile: &PermissionProfile,
        hard_deny_allowlist_misses: bool,
    ) -> bool {
        Self::managed_sandbox_active(permission_profile) && !hard_deny_allowlist_misses
    }

    // 判断是否仅允许托管域名
    fn managed_allowed_domains_only(requirements: &NetworkConstraints) -> bool {
        requirements.managed_allowed_domains_only.unwrap_or(false)
    }

    // 判断拒绝列表是否可扩展
    fn denylist_expansion_enabled(permission_profile: &PermissionProfile) -> bool {
        Self::managed_sandbox_active(permission_profile)
    }

    // 判断托管沙箱是否处于活动状态
    fn managed_sandbox_active(permission_profile: &PermissionProfile) -> bool {
        matches!(permission_profile, PermissionProfile::Managed { .. })
    }

    // 合并域名列表并去重（忽略大小写）
    fn merge_domain_lists(mut managed: Vec<String>, user_entries: &[String]) -> Vec<String> {
        for entry in user_entries {
            if !managed
                .iter()
                .any(|managed_entry| managed_entry.eq_ignore_ascii_case(entry))
            {
                managed.push(entry.clone());
            }
        }
        managed
    }
}

// 测试模块：MCP 网络策略测试
#[cfg(test)]
#[path = "mcp_network_policy_tests.rs"]
mod mcp_network_policy_tests;

// 测试模块：网络代理规格测试
#[cfg(test)]
#[path = "network_proxy_spec_tests.rs"]
mod tests;