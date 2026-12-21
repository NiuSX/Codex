//! 解析可刷新的 MCP 输入与运营控制项，无需重建会话配置。
//! 已有会话刷新普通 MCP 状态时不获得企业级权限。
//! 在应用可刷新需求后校验保留的后端。

// 引入配置类型
use crate::config::Config;
// 引入托管特性类型
use crate::config::ManagedFeatures;
// 引入约束 MCP 服务器的函数
use crate::config::constrain_mcp_servers;
// 引入从层栈解析工具建议配置的函数
use crate::config::resolve_tool_suggest_config_from_layer_stack;
// 引入 MCP 服务器认证类型
use codex_config::McpServerAuth;
// 引入 MCP 服务器配置类型
use codex_config::McpServerConfig;
// 引入特性枚举
use codex_features::Feature;
// 引入特性配置来源类型
use codex_features::FeatureConfigSource;
// 引入特性覆盖类型
use codex_features::FeatureOverrides;
// 引入特性集合类型
use codex_features::Features;
// 引入特性 TOML 类型
use codex_features::FeaturesToml;
// 引入反序列化 trait
use serde::Deserialize;
// 引入哈希映射类型
use std::collections::HashMap;

// 测试模块：运行时刷新测试
#[cfg(test)]
#[path = "runtime_refresh_tests.rs"]
mod tests;

// 运行时配置刷新范围枚举
#[derive(Clone, Copy)]
pub(crate) enum RuntimeConfigRefresh {
    // 用户级刷新
    User,
    // MCP 级刷新
    Mcp,
    // 用户文件级刷新
    UserFiles,
}

// MCP 刷新用 TOML 结构，仅反序列化相关字段
#[derive(Default, Deserialize)]
#[serde(default)]
struct McpRefreshToml {
    // 特性段
    features: Option<FeaturesToml>,
    // 插件配置
    plugins: codex_config::types::PluginsConfigToml,
    // 应用配置（重命名为 apps，当前忽略）
    #[serde(rename = "apps")]
    _apps: Option<codex_config::types::AppsConfigToml>,
}

// Config 的运行时刷新实现块
impl Config {
    // 按给定范围解析运行时刷新，返回刷新后的配置
    pub(crate) fn resolve_runtime_refresh(
        &self,
        incoming: &Self,
        scope: RuntimeConfigRefresh,
    ) -> std::io::Result<Self> {
        // 按范围合并用户层或会话保留层栈
        let mut layers = match scope {
            RuntimeConfigRefresh::User | RuntimeConfigRefresh::UserFiles => self
                .config_layer_stack
                .with_user_layer_from(&incoming.config_layer_stack),
            RuntimeConfigRefresh::Mcp => Self::layer_stack_preserving_session(
                &self.config_layer_stack,
                &incoming.config_layer_stack,
            )?
            .with_user_layer_from(&self.config_layer_stack),
        };
        // MCP 刷新时另将入站会话的插件与应用覆盖应用上去
        if matches!(scope, RuntimeConfigRefresh::Mcp) {
            // 从入站层栈的 SessionFlags 层提取指定键的合并覆盖值
            let session_override = |key: &str| {
                incoming
                    .config_layer_stack
                    .layers_low_to_high()
                    .filter(|layer| layer.name == codex_config::ConfigLayerSource::SessionFlags)
                    .filter_map(|layer| layer.config.get(key).cloned())
                    .reduce(|mut value, overlay| {
                        codex_config::merge_toml_values(&mut value, &overlay);
                        value
                    })
            };
            // 应用会话插件覆盖
            if let Some(plugins) = session_override("plugins") {
                layers = layers.with_session_plugins(plugins)?;
            }
            // 应用会话应用覆盖
            if let Some(apps) = session_override("apps") {
                layers = layers.with_session_apps(apps)?;
            }
        }
        // 用户刷新保留会话的托管配置，确保配置服务器已应用
        layers.ensure_config_server_applied()?;
        // 将生效配置反序列化为 MCP 刷新结构
        let cfg: McpRefreshToml = layers
            .effective_config()
            .try_into()
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        // 从配置来源构造已配置特性集合
        let mut configured_features = Features::from_sources(
            FeatureConfigSource {
                features: cfg.features.as_ref(),
                ..Default::default()
            },
            FeatureConfigSource::default(),
            FeatureOverrides::default(),
        );
        // 这些运营控制项接受主机默认值置于显式层值之下
        // 企业级选择加入始终来自受信任层
        for feature in [
            Feature::McpConnectionSharing,
            Feature::McpSharedReplCwd,
            Feature::McpLazyStdioStartup,
            Feature::SecretAuthStorage,
            Feature::McpOAuthRefreshCoordination,
            Feature::DaybreakProgramPropagation,
        ] {
            if matches!(scope, RuntimeConfigRefresh::UserFiles) {
                // 判断该特性是否被显式配置
                let explicitly_configured = cfg.features.as_ref().is_some_and(|features| {
                    features
                        .entries()
                        .keys()
                        .any(|key| codex_features::feature_for_key(key) == Some(feature))
                });
                // 未显式配置时沿用主机运行时默认值
                if !explicitly_configured
                    && let Some(enabled) = self.runtime_feature_defaults.get(&feature)
                {
                    configured_features.set_enabled(feature, *enabled);
                }
            } else {
                // 发布等待期间可能已有更新的主机/用户覆盖，故取入站值
                configured_features.set_enabled(feature, incoming.features.enabled(feature));
            }
        }
        // 结合层栈托管需求生成受管特性
        let features = ManagedFeatures::from_configured(
            configured_features,
            layers.requirements().feature_requirements.clone(),
        )?;
        // 判断服务器是否属于企业级认证
        let is_enterprise = |server: &McpServerConfig| {
            matches!(server.auth, McpServerAuth::EmaAuth) || server.ema_registration().is_some()
        };
        // 从完整的主机拥有集合刷新普通服务器，保持 EMA 准入固定
        // 同时应用当前的工具限制与审批设置
        let mut servers: HashMap<_, _> = incoming
            .mcp_servers
            .get()
            .iter()
            .filter(|(name, server)| {
                !is_enterprise(server)
                    && !self.mcp_servers.get().get(*name).is_some_and(is_enterprise)
            })
            .map(|(name, server)| (name.clone(), server.clone()))
            .collect();
        // 企业级服务器保留原实例，仅刷新其工具与审批相关字段
        servers.extend(
            self.mcp_servers
                .get()
                .iter()
                .filter(|(_, server)| is_enterprise(server))
                .map(|(name, server)| {
                    let mut server = server.clone();
                    if let Some(incoming) = incoming.mcp_servers.get().get(name) {
                        server.enabled_tools.clone_from(&incoming.enabled_tools);
                        server.disabled_tools.clone_from(&incoming.disabled_tools);
                        server.omit_tools_from.clone_from(&incoming.omit_tools_from);
                        server.default_tools_approval_mode = incoming.default_tools_approval_mode;
                        server.tools.clone_from(&incoming.tools);
                    }
                    (name.clone(), server)
                }),
        );
        // 以当前配置为基克隆新配置
        let mut config = self.clone();
        // 非用户文件刷新时同步入站的运行时相关设置
        if !matches!(scope, RuntimeConfigRefresh::UserFiles) {
            config.runtime_feature_defaults = incoming.runtime_feature_defaults.clone();
            config.mcp_optional_startup_grace = incoming.mcp_optional_startup_grace;
            config.mcp_oauth_credentials_store_mode = incoming.mcp_oauth_credentials_store_mode;
        }
        // 刷新 MCP 相关特性
        config
            .features
            .refresh_mcp_features(&features)
            .map_err(std::io::Error::other)?;
        // 用户文件刷新时单独同步 Daybreak 传播特性
        if matches!(scope, RuntimeConfigRefresh::UserFiles) {
            config
                .features
                .set_enabled(
                    Feature::DaybreakProgramPropagation,
                    features.enabled(Feature::DaybreakProgramPropagation),
                )
                .map_err(std::io::Error::other)?;
        }
        // 按层栈需求约束 MCP 服务器集合
        config.mcp_servers =
            constrain_mcp_servers(servers, layers.requirements().mcp_servers.as_ref())
                .map_err(std::io::Error::other)?;
        // 判断企业级认证是否应退役（缺失配置、关闭特性或任何企业服务器状态不匹配）
        let enterprise_retired = incoming.mcp_enterprise_managed_auth.is_none()
            || !incoming.features.enabled(Feature::UseXaa)
            || (self
                .mcp_servers
                .get()
                .values()
                .any(|server| is_enterprise(server) && server.enabled)
                && incoming.mcp_enterprise_managed_auth != self.mcp_enterprise_managed_auth)
            || self.mcp_servers.get().iter().any(|(name, server)| {
                is_enterprise(server)
                    && server.enabled
                    && !incoming
                        .mcp_servers
                        .get()
                        .get(name)
                        .is_some_and(|incoming| {
                            incoming.enabled
                                && incoming.auth == server.auth
                                && incoming.transport == server.transport
                                && incoming.oauth_resource == server.oauth_resource
                                && incoming.oauth == server.oauth
                                && incoming.scopes == server.scopes
                                && incoming.environment_id == server.environment_id
                                && incoming.ema_registration() == server.ema_registration()
                        })
            })
            || self.mcp_servers.get().iter().any(|(name, server)| {
                is_enterprise(server)
                    && server.enabled
                    && !config
                        .mcp_servers
                        .get()
                        .get(name)
                        .is_some_and(|server| server.enabled)
            });
        // 用户刷新时同步活动项目
        if matches!(scope, RuntimeConfigRefresh::User) {
            config.active_project = incoming.active_project.clone();
        }
        // 非 MCP 刷新时重新解析工具建议配置
        if !matches!(scope, RuntimeConfigRefresh::Mcp) {
            config.tool_suggest = resolve_tool_suggest_config_from_layer_stack(&layers);
        }
        // 保留原层栈的 MCP EMA 取消状态
        config.config_layer_stack = layers
            .with_mcp_ema_cancellation(self.config_layer_stack.mcp_ema_cancellation().clone());
        // 启动与发布在 Guardian 拥有策略时分配修订号，MCP 刷新需保留 Guardian 策略
        if matches!(scope, RuntimeConfigRefresh::Mcp) && self.guardian_policy_revision != 0 {
            config
                .config_layer_stack
                .retain_guardian_policy_from(&self.config_layer_stack);
        }
        // 应用插件配置
        config.plugins = cfg.plugins;
        // 企业级认证已退役时禁用之
        if enterprise_retired {
            config.disable_mcp_enterprise_auth();
        }
        // 校验 Windows MXC 需求
        config.validate_windows_mxc_requirement()?;
        Ok(config)
    }

    // 从当前配置保留 Guardian 策略相关字段
    pub(crate) fn retain_guardian_policy_from(&mut self, current: &Self) {
        // 保留层栈中的 Guardian 策略
        self.config_layer_stack
            .retain_guardian_policy_from(&current.config_layer_stack);
        // 保留 Guardian 策略配置
        self.guardian_policy_config
            .clone_from(&current.guardian_policy_config);
        // 保留 Guardian 额外策略
        self.guardian_extra_policy
            .clone_from(&current.guardian_extra_policy);
        // 保留 Guardian 策略修订号
        self.guardian_policy_revision = current.guardian_policy_revision;
        // 保留请求的审批审查者
        self.requested_approvals_reviewer = current.requested_approvals_reviewer;
        // 保留生效的审批审查者
        self.approvals_reviewer = current.approvals_reviewer;
    }

    /// 禁用企业级 MCP 授权，同时保留无关的 MCP 服务器。
    pub fn disable_mcp_enterprise_auth(&mut self) {
        // 清空企业级托管认证配置
        self.mcp_enterprise_managed_auth = None;
        // 克隆服务器集合以便修改
        let mut servers = self.mcp_servers.get().clone();
        for server in servers.values_mut() {
            // 企业级认证服务器禁用并清除 EMA 注册信息
            if matches!(server.auth, McpServerAuth::EmaAuth) || server.ema_registration().is_some()
            {
                server.enabled = false;
                if let Some(oauth) = &mut server.oauth {
                    oauth.ema_registration = None;
                }
            }
        }
        // 回写修改后的服务器集合，失败时记录警告
        if self.mcp_servers.set(servers).is_err() {
            tracing::warn!("failed to clear disabled enterprise registrations");
        }
    }
}