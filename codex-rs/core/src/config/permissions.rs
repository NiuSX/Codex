// 引入有序映射类型
use std::collections::BTreeMap;
// 引入哈希集合类型
use std::collections::HashSet;
// 引入操作系统字符串类型
use std::ffi::OsStr;
// 引入标准 IO 模块
use std::io;
// 引入路径类型
use std::path::Path;

// 引入配置路径上下文类型
use codex_config::ConfigPathContext;
// 引入文件系统权限 TOML 类型
use codex_config::permissions_toml::FilesystemPermissionToml;
// 引入文件系统权限集合 TOML 类型
use codex_config::permissions_toml::FilesystemPermissionsToml;
// 引入网络域名权限 TOML 类型
use codex_config::permissions_toml::NetworkDomainPermissionToml;
// 引入网络域名权限集合 TOML 类型
use codex_config::permissions_toml::NetworkDomainPermissionsToml;
// 引入网络 TOML 配置类型
use codex_config::permissions_toml::NetworkToml;
// 引入网络 Unix socket 权限 TOML 类型
use codex_config::permissions_toml::NetworkUnixSocketPermissionToml;
// 引入网络 Unix socket 权限集合 TOML 类型
use codex_config::permissions_toml::NetworkUnixSocketPermissionsToml;
// 引入权限配置文件 TOML 类型
use codex_config::permissions_toml::PermissionProfileToml;
// 引入权限集合 TOML 类型
use codex_config::permissions_toml::PermissionsToml;
// 引入工作区根目录 TOML 类型
use codex_config::permissions_toml::WorkspaceRootsToml;
// 引入网络代理配置 TOML 类型
use codex_features::NetworkProxyConfigToml;
// 引入网络代理域名权限 TOML 类型
use codex_features::NetworkProxyDomainPermissionToml;
// 引入网络代理模式 TOML 类型
use codex_features::NetworkProxyModeToml;
// 引入网络代理 Unix socket 权限 TOML 类型
use codex_features::NetworkProxyUnixSocketPermissionToml;
// 引入网络模式类型
use codex_network_proxy::NetworkMode;
// 引入网络代理配置类型
use codex_network_proxy::NetworkProxyConfig;
// 仅在测试下引入网络 Unix socket 权限类型别名
#[cfg(test)]
use codex_network_proxy::NetworkUnixSocketPermission as ProxyNetworkUnixSocketPermission;
// 引入 Windows 沙箱级别类型
use codex_protocol::config_types::WindowsSandboxLevel;
// 引入内置完全访问权限配置文件常量
use codex_protocol::models::BUILT_IN_PERMISSION_PROFILE_DANGER_FULL_ACCESS;
// 引入内置只读权限配置文件常量
use codex_protocol::models::BUILT_IN_PERMISSION_PROFILE_READ_ONLY;
// 引入内置工作区权限配置文件常量
use codex_protocol::models::BUILT_IN_PERMISSION_PROFILE_WORKSPACE;
// 引入权限配置文件类型
use codex_protocol::models::PermissionProfile;
// 引入文件系统访问模式类型
use codex_protocol::permissions::FileSystemAccessMode;
// 引入文件系统路径类型
use codex_protocol::permissions::FileSystemPath;
// 引入文件系统沙箱条目类型
use codex_protocol::permissions::FileSystemSandboxEntry;
// 引入文件系统沙箱策略类型
use codex_protocol::permissions::FileSystemSandboxPolicy;
// 引入文件系统特殊路径类型
use codex_protocol::permissions::FileSystemSpecialPath;
// 引入网络沙箱策略类型
use codex_protocol::permissions::NetworkSandboxPolicy;
// 引入项目根目录 glob 模式构造函数
use codex_protocol::permissions::project_roots_glob_pattern;
// 引入绝对路径缓冲类型
use codex_utils_absolute_path::AbsolutePathBuf;
// 引入路径 URI 类型
use codex_utils_path_uri::PathUri;

// 引入项目配置类型
use super::ProjectConfig;
// 引入权限路径模块
use super::permission_path;
// 仅在测试下引入平台 glob 字符检测函数
#[cfg(test)]
use super::permission_path::contains_glob_chars_for_platform;

// 内置只读权限配置文件名常量
pub(crate) const BUILT_IN_READ_ONLY_PROFILE: &str = BUILT_IN_PERMISSION_PROFILE_READ_ONLY;
// 内置工作区权限配置文件名常量
pub(crate) const BUILT_IN_WORKSPACE_PROFILE: &str = BUILT_IN_PERMISSION_PROFILE_WORKSPACE;
// 内置完全访问权限配置文件名常量
pub(crate) const BUILT_IN_DANGER_FULL_ACCESS_PROFILE: &str =
    BUILT_IN_PERMISSION_PROFILE_DANGER_FULL_ACCESS;

/// 保持活动中的 apply_patch 别名目录可读，但不授予其他会话或 CODEX_HOME 其余部分的访问权限。
/// 保留别名目录本身而非其目标。
pub(super) fn active_arg0_helper_dir(
    codex_home: &Path,
    path_env: &OsStr,
) -> Option<AbsolutePathBuf> {
    // 当前 OS 的 arg0 根目录
    let arg0_root = codex_home
        .join("tmp")
        .join(format!("arg0-{}", std::env::consts::OS));
    // 旧版 arg0 根目录
    let legacy_root = codex_home.join("tmp").join("arg0");
    // 在 PATH 中查找位于上述根目录且文件名以 codex-arg0 开头的路径
    std::env::split_paths(path_env)
        .find(|path| {
            (path.parent() == Some(arg0_root.as_path())
                || path.parent() == Some(legacy_root.as_path()))
                && path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("codex-arg0"))
        })
        .and_then(|path| AbsolutePathBuf::from_absolute_path(path).ok())
}

// 返回默认的内置权限配置文件名
pub(crate) fn default_builtin_permission_profile_name(
    active_project: &ProjectConfig,
    windows_sandbox_level: WindowsSandboxLevel,
) -> &'static str {
    // 受信任或不受信任项目且非 Windows 沙箱禁用时使用工作区配置文件，否则只读
    if (active_project.is_trusted() || active_project.is_untrusted())
        && !(cfg!(target_os = "windows") && windows_sandbox_level == WindowsSandboxLevel::Disabled)
    {
        BUILT_IN_WORKSPACE_PROFILE
    } else {
        BUILT_IN_READ_ONLY_PROFILE
    }
}

// 判断名称是否为内置权限配置文件
pub(crate) fn is_builtin_permission_profile_name(profile_name: &str) -> bool {
    matches!(
        profile_name,
        BUILT_IN_READ_ONLY_PROFILE
            | BUILT_IN_WORKSPACE_PROFILE
            | BUILT_IN_DANGER_FULL_ACCESS_PROFILE
    )
}

// 根据名称构造内置权限配置文件
fn builtin_permission_profile(
    profile_name: &str,
    workspace_write: Option<&WorkspaceWriteSettings>,
) -> Option<PermissionProfile> {
    match profile_name {
        // 只读配置文件
        BUILT_IN_READ_ONLY_PROFILE => Some(PermissionProfile::read_only()),
        // 工作区配置文件，按设置决定网络与临时目录排除
        BUILT_IN_WORKSPACE_PROFILE => Some(match workspace_write {
            Some(WorkspaceWriteSettings {
                writable_roots: _,
                network_access,
                exclude_tmpdir_env_var,
                exclude_slash_tmp,
            }) => PermissionProfile::workspace_write_with(
                &[],
                if *network_access {
                    NetworkSandboxPolicy::Enabled
                } else {
                    NetworkSandboxPolicy::Restricted
                },
                *exclude_tmpdir_env_var,
                *exclude_slash_tmp,
            ),
            None => PermissionProfile::workspace_write(),
        }),
        // 完全访问配置文件对应禁用沙箱
        BUILT_IN_DANGER_FULL_ACCESS_PROFILE => Some(PermissionProfile::Disabled),
        // 其他名称不匹配内置
        _ => None,
    }
}

// 校验用户权限配置文件名不得使用保留的冒号前缀
pub(crate) fn validate_user_permission_profile_names(
    permissions: Option<&PermissionsToml>,
) -> io::Result<()> {
    // 未配置时直接通过
    let Some(permissions) = permissions else {
        return Ok(());
    };

    // 检查每个配置文件名
    for profile_name in permissions.entries.keys() {
        if profile_name.starts_with(':') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "permissions profile `{profile_name}` uses a reserved built-in profile prefix"
                ),
            ));
        }
    }

    Ok(())
}

// 从配置文件的网络段构造网络代理配置
pub fn network_proxy_config_from_profile_network(
    network: Option<&NetworkToml>,
) -> NetworkProxyConfig {
    // 有网络段则转换，否则用默认配置
    let mut config = network.map_or_else(
        NetworkProxyConfig::default,
        NetworkToml::to_network_proxy_config,
    );
    // 配置文件的 `network.enabled` 控制沙箱网络访问；配置文件可提供代理设置
    // 供特性开关在网络访问启用时使用，但不会自行启动托管代理
    config.enabled = false;
    config
}

// 将网络代理特性配置应用到网络代理配置
pub(crate) fn apply_network_proxy_feature_config(
    config: &mut NetworkProxyConfig,
    feature_config: &NetworkProxyConfigToml,
) {
    // 将特性配置转换为 NetworkToml 后应用到配置
    NetworkToml {
        enabled: feature_config.enabled,
        proxy_url: feature_config.proxy_url.clone(),
        enable_socks5: feature_config.enable_socks5,
        transparent_tcp: feature_config.transparent_tcp,
        socks_url: feature_config.socks_url.clone(),
        enable_socks5_udp: feature_config.enable_socks5_udp,
        allow_upstream_proxy: feature_config.allow_upstream_proxy,
        dangerously_allow_non_loopback_proxy: feature_config.dangerously_allow_non_loopback_proxy,
        dangerously_allow_all_unix_sockets: feature_config.dangerously_allow_all_unix_sockets,
        mode: feature_config.mode.map(|mode| match mode {
            NetworkProxyModeToml::Limited => NetworkMode::Limited,
            NetworkProxyModeToml::Full => NetworkMode::Full,
        }),
        domains: feature_config
            .domains
            .as_ref()
            .map(|domains| NetworkDomainPermissionsToml {
                entries: domains
                    .iter()
                    .map(|(pattern, permission)| {
                        let permission = match permission {
                            NetworkProxyDomainPermissionToml::Allow => {
                                NetworkDomainPermissionToml::Allow
                            }
                            NetworkProxyDomainPermissionToml::Deny => {
                                NetworkDomainPermissionToml::Deny
                            }
                        };
                        (pattern.clone(), permission)
                    })
                    .collect(),
            }),
        unix_sockets: feature_config.unix_sockets.as_ref().map(|unix_sockets| {
            NetworkUnixSocketPermissionsToml {
                entries: unix_sockets
                    .iter()
                    .map(|(path, permission)| {
                        let permission = match permission {
                            NetworkProxyUnixSocketPermissionToml::Allow => {
                                NetworkUnixSocketPermissionToml::Allow
                            }
                            NetworkProxyUnixSocketPermissionToml::Deny => {
                                NetworkUnixSocketPermissionToml::Deny
                            }
                        };
                        (path.clone(), permission)
                    })
                    .collect(),
            }
        }),
        allow_local_binding: feature_config.allow_local_binding,
        mitm: None,
    }
    .apply_to_network_proxy_config(config);
    // 应用凭据代理开关
    if let Some(credential_broker) = feature_config.credential_broker {
        config.set_credential_broker_enabled(credential_broker);
    }
    // 应用凭据提供者列表
    if let Some(credentials) = feature_config.credentials.as_ref() {
        config.credential_providers.clone_from(credentials);
    }
}

/// 解析命名权限配置文件及其继承的配置。
pub fn resolve_permission_profile(
    permissions: &PermissionsToml,
    profile_name: &str,
) -> io::Result<PermissionProfileToml> {
    // 解析配置文件并允许继承内置父配置文件
    permissions
        .resolve_profile(profile_name, extensible_builtin_parent_profile)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err.to_string()))
}

// 为可扩展的内置配置文件提供父配置文件 TOML
fn extensible_builtin_parent_profile(profile_name: &str) -> Option<PermissionProfileToml> {
    // 仅只读与工作区内置配置文件可作为父配置
    let file_system = match profile_name {
        BUILT_IN_READ_ONLY_PROFILE => FileSystemSandboxPolicy::read_only(),
        BUILT_IN_WORKSPACE_PROFILE => FileSystemSandboxPolicy::workspace_write(
            &[],
            /*exclude_tmpdir_env_var*/ false,
            /*exclude_slash_tmp*/ false,
        ),
        _ => return None,
    };
    Some(permission_profile_toml_from_file_system_policy(file_system))
}

// 将文件系统沙箱策略转换为权限配置文件 TOML
fn permission_profile_toml_from_file_system_policy(
    file_system: FileSystemSandboxPolicy,
) -> PermissionProfileToml {
    // 初始化文件系统权限集合
    let mut filesystem = FilesystemPermissionsToml {
        glob_scan_max_depth: file_system.glob_scan_max_depth,
        entries: BTreeMap::new(),
    };
    // 逐条目转换为 TOML 权限项
    for entry in file_system.entries {
        insert_filesystem_permission_toml(&mut filesystem.entries, entry);
    }
    // 组装并返回权限配置文件 TOML
    PermissionProfileToml {
        credentials: None,
        description: None,
        extends: None,
        workspace_roots: None,
        filesystem: Some(filesystem),
        network: None,
    }
}

// 将单个文件系统沙箱条目插入 TOML 权限映射
fn insert_filesystem_permission_toml(
    entries: &mut BTreeMap<String, FilesystemPermissionToml>,
    entry: FileSystemSandboxEntry,
) {
    // 跳过缺失路径
    if entry.skips_missing_path() {
        return;
    }

    match entry.path {
        // 普通路径按推断的原生路径字符串作为键
        FileSystemPath::Path { path } => {
            entries.insert(
                path.inferred_native_path_string(),
                FilesystemPermissionToml::Access(entry.access),
            );
        }
        // glob 模式直接以模式串作为键
        FileSystemPath::GlobPattern { pattern } => {
            entries.insert(pattern, FilesystemPermissionToml::Access(entry.access));
        }
        // 特殊路径走专门的插入逻辑
        FileSystemPath::Special { value } => {
            insert_special_filesystem_permission_toml(entries, value, entry.access);
        }
    }
}

// 将文件系统特殊路径插入 TOML 权限映射
fn insert_special_filesystem_permission_toml(
    entries: &mut BTreeMap<String, FilesystemPermissionToml>,
    value: FileSystemSpecialPath,
    access: FileSystemAccessMode,
) {
    match value {
        // 根目录使用 `:root`
        FileSystemSpecialPath::Root => {
            entries.insert(
                ":root".to_string(),
                FilesystemPermissionToml::Access(access),
            );
        }
        // 最小路径使用 `:minimal`
        FileSystemSpecialPath::Minimal => {
            entries.insert(
                ":minimal".to_string(),
                FilesystemPermissionToml::Access(access),
            );
        }
        // 项目根使用 `:workspace_roots` 与子路径
        FileSystemSpecialPath::ProjectRoots { subpath } => {
            insert_scoped_filesystem_permission_toml(
                entries,
                ":workspace_roots".to_string(),
                subpath.unwrap_or_else(|| ".".to_string()),
                access,
            );
        }
        // 临时目录使用 `:tmpdir`
        FileSystemSpecialPath::Tmpdir => {
            entries.insert(
                ":tmpdir".to_string(),
                FilesystemPermissionToml::Access(access),
            );
        }
        // 斜杠临时目录使用 `:slash_tmp`
        FileSystemSpecialPath::SlashTmp => {
            entries.insert(
                ":slash_tmp".to_string(),
                FilesystemPermissionToml::Access(access),
            );
        }
        // 未知路径按有无子路径分别插入
        FileSystemSpecialPath::Unknown { path, subpath } => {
            if let Some(subpath) = subpath {
                insert_scoped_filesystem_permission_toml(entries, path, subpath, access);
            } else {
                entries.insert(path, FilesystemPermissionToml::Access(access));
            }
        }
    };
}

// 插入带子路径作用域的文件系统权限项
fn insert_scoped_filesystem_permission_toml(
    entries: &mut BTreeMap<String, FilesystemPermissionToml>,
    path: String,
    subpath: String,
    access: FileSystemAccessMode,
) {
    // 获取或创建该路径的作用域条目
    let permission = entries
        .entry(path)
        .or_insert_with(|| FilesystemPermissionToml::Scoped(BTreeMap::new()));
    match permission {
        // 已存在作用域则追加子路径
        FilesystemPermissionToml::Scoped(scoped_entries) => {
            scoped_entries.insert(subpath, access);
        }
        // 原为整体访问权限时替换为作用域形式
        FilesystemPermissionToml::Access(_) => {
            *permission = FilesystemPermissionToml::Scoped(BTreeMap::from([(subpath, access)]));
        }
    }
}

// 为指定配置文件选择构建网络代理配置
pub(crate) fn network_proxy_config_for_profile_selection(
    permissions: Option<&PermissionsToml>,
    profile_name: &str,
) -> io::Result<NetworkProxyConfig> {
    // 内置配置文件返回默认网络代理配置
    if is_builtin_permission_profile_name(profile_name) {
        return Ok(NetworkProxyConfig::default());
    }
    // 拒绝未知的内置配置文件引用
    reject_unknown_builtin_permission_profile(profile_name)?;

    // 无权限配置表时报错
    let permissions = permissions.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "default_permissions requires a `[permissions]` table",
        )
    })?;
    // 解析配置文件并转换其网络段
    let profile = resolve_permission_profile(permissions, profile_name)?;
    Ok(network_proxy_config_from_profile_network(
        profile.network.as_ref(),
    ))
}

/// 提供的旧版工作区写设置，使用执行主机拥有的路径。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceWriteSettings {
    // 可写根目录列表
    pub writable_roots: Vec<PathUri>,
    // 是否允许网络访问
    pub network_access: bool,
    // 是否排除 tmpdir 环境变量目录
    pub exclude_tmpdir_env_var: bool,
    // 是否排除 /tmp 目录
    pub exclude_slash_tmp: bool,
}

/// 已编译的配置文件，配置根已实例化且运行时根符号保留。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledPermissionProfile {
    // 编译后的权限配置文件
    pub permission_profile: PermissionProfile,
    // 工作区根目录列表
    pub workspace_roots: Vec<PathUri>,
}

/// 仅使用提供的执行主机事实解析选定配置文件及其根目录。
/// 配置根在返回前已实例化；符号根保留供运行时工作区选择使用。
/// 调用方保留 URI 根直到原生执行器边界。
pub fn compile_permission_profile(
    permissions: Option<&PermissionsToml>,
    profile_name: &str,
    context: &ConfigPathContext,
    workspace_write: Option<&WorkspaceWriteSettings>,
    startup_warnings: &mut Vec<String>,
) -> io::Result<CompiledPermissionProfile> {
    // 先尝试作为内置配置文件解析
    let builtin = builtin_permission_profile(profile_name, workspace_write);
    // 根据是否为内置分别获取文件系统策略、网络策略与工作区根
    let (file_system, network, mut workspace_roots) = if let Some(builtin) = &builtin {
        let (file_system, network) = builtin.to_runtime_permissions();
        // 仅工作区内置配置文件解析可写根
        let workspace_roots = if profile_name == BUILT_IN_WORKSPACE_PROFILE {
            workspace_write
                .into_iter()
                .flat_map(|settings| &settings.writable_roots)
                .map(|root| {
                    context
                        .resolve_against(".", root)
                        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))
                })
                .collect::<io::Result<Vec<_>>>()?
        } else {
            Vec::new()
        };
        (file_system, network, workspace_roots)
    } else {
        // 非内置时拒绝未知内置名并解析用户配置文件
        reject_unknown_builtin_permission_profile(profile_name)?;
        let permissions = permissions.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "default_permissions requires a `[permissions]` table",
            )
        })?;
        let profile = resolve_permission_profile(permissions, profile_name)?;
        let (file_system, network) =
            compile_resolved_permission_profile(&profile, profile_name, context, startup_warnings)?;
        // 解析配置文件声明的工作区根
        let workspace_roots = profile
            .workspace_roots
            .iter()
            .flat_map(WorkspaceRootsToml::enabled_roots)
            .map(|path| {
                context
                    .resolve_path(path)
                    .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))
            })
            .collect::<io::Result<Vec<_>>>()?;
        (file_system, network, workspace_roots)
    };
    // 去重工作区根
    let mut seen = HashSet::new();
    workspace_roots.retain(|root| seen.insert(root.clone()));
    // 用实例化的工作区根替换文件系统策略中的项目根符号
    let file_system = file_system.with_materialized_project_roots_for_path_uris(&workspace_roots);
    // 完全访问内置配置文件保持禁用状态，其余由运行时权限构造
    let permission_profile = match builtin {
        Some(PermissionProfile::Disabled) => PermissionProfile::Disabled,
        _ => PermissionProfile::from_runtime_permissions(&file_system, network),
    };
    // 返回编译结果
    Ok(CompiledPermissionProfile {
        permission_profile,
        workspace_roots,
    })
}

// 编译已解析的权限配置文件为文件系统与网络沙箱策略
fn compile_resolved_permission_profile(
    profile: &PermissionProfileToml,
    profile_name: &str,
    context: &ConfigPathContext,
    startup_warnings: &mut Vec<String>,
) -> io::Result<(FileSystemSandboxPolicy, NetworkSandboxPolicy)> {
    // 初始为受限的空文件系统策略
    let mut file_system_sandbox_policy = FileSystemSandboxPolicy::restricted(Vec::new());
    // 基础网络策略为受限
    let base_network_sandbox_policy = NetworkSandboxPolicy::Restricted;
    if let Some(filesystem) = profile.filesystem.as_ref() {
        // 文件系统条目为空时给出警告
        if filesystem.is_empty() && file_system_sandbox_policy.entries.is_empty() {
            push_warning(
                startup_warnings,
                missing_filesystem_entries_warning(profile_name),
            );
        } else {
            // 非 macOS 平台对不支持的读写 glob 与无界 ** 拒绝模式给出警告
            if cfg!(not(target_os = "macos")) {
                for pattern in unsupported_read_write_glob_paths(filesystem, context)? {
                    push_warning(
                        startup_warnings,
                        format!(
                            "Filesystem glob `{pattern}` uses `read` or `write` access, which is not fully supported by this platform's sandboxing. Use an exact path or trailing `/**` subtree rule instead. `deny` globs are supported."
                        ),
                    );
                }
                for pattern in unbounded_unreadable_globstar_paths(filesystem) {
                    push_warning(
                        startup_warnings,
                        format!(
                            "Filesystem deny-read glob `{pattern}` uses `**`. Non-macOS sandboxing does not support unbounded `**` natively; set `glob_scan_max_depth` in this filesystem profile to cap Linux glob expansion and silence this warning, or enumerate explicit depths such as `*.env`, `*/*.env`, and `*/*/*.env`."
                        ),
                    );
                }
            }
            // 逐条编译文件系统权限并追加到策略
            for (path, permission) in &filesystem.entries {
                file_system_sandbox_policy
                    .entries
                    .extend(compile_filesystem_permission(
                        path,
                        permission,
                        context,
                        startup_warnings,
                    )?);
            }
        }
    } else if file_system_sandbox_policy.entries.is_empty() {
        // 未配置文件系统段时给出警告
        push_warning(
            startup_warnings,
            missing_filesystem_entries_warning(profile_name),
        );
    }
    // 校验并应用 glob 扫描最大深度
    let glob_scan_max_depth = validate_glob_scan_max_depth(
        profile
            .filesystem
            .as_ref()
            .and_then(|filesystem| filesystem.glob_scan_max_depth),
    )?;
    if let Some(glob_scan_max_depth) = glob_scan_max_depth {
        file_system_sandbox_policy.glob_scan_max_depth = Some(glob_scan_max_depth);
    }
    // 编译网络沙箱策略
    let network_sandbox_policy =
        compile_network_sandbox_policy(profile.network.as_ref(), base_network_sandbox_policy);
    // 返回文件系统与网络沙箱策略
    Ok((file_system_sandbox_policy, network_sandbox_policy))
}

// 拒绝引用未知的内置权限配置文件
pub(crate) fn reject_unknown_builtin_permission_profile(profile_name: &str) -> io::Result<()> {
    if profile_name.starts_with(':') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("default_permissions refers to unknown built-in profile `{profile_name}`"),
        ));
    }

    Ok(())
}

// 根据网络段配置编译网络沙箱策略
fn compile_network_sandbox_policy(
    network: Option<&NetworkToml>,
    base_network_sandbox_policy: NetworkSandboxPolicy,
) -> NetworkSandboxPolicy {
    // 未配置网络段时沿用基础策略
    let Some(network) = network else {
        return base_network_sandbox_policy;
    };

    match network.enabled {
        Some(true) => NetworkSandboxPolicy::Enabled,
        Some(false) => NetworkSandboxPolicy::Restricted,
        None => base_network_sandbox_policy,
    }
}

// 编译单个文件系统权限项为沙箱条目列表
fn compile_filesystem_permission(
    path: &str,
    permission: &FilesystemPermissionToml,
    context: &ConfigPathContext,
    startup_warnings: &mut Vec<String>,
) -> io::Result<Vec<FileSystemSandboxEntry>> {
    // 收集编译出的条目
    let mut entries = Vec::new();
    match permission {
        // 整体访问权限直接编译为单条目
        FilesystemPermissionToml::Access(access) => {
            entries.push(FileSystemSandboxEntry {
                path: compile_filesystem_access_path(path, *access, context, startup_warnings)?,
                access: *access,
                missing_path_behavior: None,
            });
        }
        // 作用域权限逐子路径编译
        FilesystemPermissionToml::Scoped(scoped_entries) => {
            for (subpath, access) in scoped_entries {
                // 项目根下家目录相对子路径按绝对路径处理
                if matches!(
                    parse_special_path(path),
                    Some(FileSystemSpecialPath::ProjectRoots { .. })
                ) && context.convention().home_relative_suffix(subpath).is_some()
                {
                    permission_path::relative_subpath(subpath, context)?;
                    entries.push(FileSystemSandboxEntry {
                        path: compile_filesystem_access_path(
                            subpath,
                            *access,
                            context,
                            startup_warnings,
                        )?,
                        access: *access,
                        missing_path_behavior: None,
                    });
                    continue;
                }
                // 判断子路径是否含 glob 且可编译为模式
                let has_glob = permission_path::contains_glob(subpath, context)?;
                let can_compile_as_pattern = match parse_special_path(path) {
                    Some(FileSystemSpecialPath::ProjectRoots { .. }) | None => true,
                    Some(_) => false,
                };
                if has_glob && *access == FileSystemAccessMode::Deny && can_compile_as_pattern {
                    // 作用域 glob 语法是一等文件系统策略模式条目，
                    // 字面作用域路径仍走精确路径解析器以保持既有路径语义
                    let entry = FileSystemSandboxEntry {
                        path: FileSystemPath::GlobPattern {
                            pattern: compile_scoped_filesystem_pattern(
                                path, subpath, *access, context,
                            )?,
                        },
                        access: *access,
                        missing_path_behavior: None,
                    };
                    entries.push(entry);
                } else {
                    // 其他情况按子路径编译为作用域路径
                    let subpath = compile_read_write_glob_path(subpath, *access, context)?;
                    entries.push(FileSystemSandboxEntry {
                        path: compile_scoped_filesystem_path(
                            path,
                            subpath,
                            context,
                            startup_warnings,
                        )?,
                        access: *access,
                        missing_path_behavior: None,
                    });
                }
            }
        }
    }
    Ok(entries)
}

// 编译文件系统访问路径，按是否含 glob 分派
fn compile_filesystem_access_path(
    path: &str,
    access: FileSystemAccessMode,
    context: &ConfigPathContext,
    startup_warnings: &mut Vec<String>,
) -> io::Result<FileSystemPath> {
    // 不含 glob 时按普通路径编译
    if !permission_path::contains_glob(path, context)? {
        return compile_filesystem_path(path, context, startup_warnings);
    }

    if access == FileSystemAccessMode::Deny {
        // 此时 `path` 是未作用域的文件系统表键，顶层 glob 拒绝条目仍需
        // 经绝对路径解析器后再成为策略模式；相对项目根 glob 由
        // `compile_scoped_filesystem_pattern` 处理
        return Ok(FileSystemPath::GlobPattern {
            pattern: permission_path::absolute_path(path, context)?
                .to_config_path_string(context.convention())
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?,
        });
    }

    // 读写 glob 仅支持尾部 /** 子树形式
    let path = compile_read_write_glob_path(path, access, context)?;
    compile_filesystem_path(path, context, startup_warnings)
}

// 编译普通文件系统路径为沙箱路径
fn compile_filesystem_path(
    path: &str,
    context: &ConfigPathContext,
    startup_warnings: &mut Vec<String>,
) -> io::Result<FileSystemPath> {
    // 特殊路径直接保留，并对未知特殊路径给出警告
    if let Some(special) = parse_special_path(path) {
        maybe_push_unknown_special_path_warning(&special, startup_warnings);
        return Ok(FileSystemPath::Special { value: special });
    }

    // 其他情况解析为绝对路径
    Ok(permission_path::absolute_path(path, context)?.into())
}

// 编译带作用域的普通文件系统路径
fn compile_scoped_filesystem_path(
    path: &str,
    subpath: &str,
    context: &ConfigPathContext,
    startup_warnings: &mut Vec<String>,
) -> io::Result<FileSystemPath> {
    // 子路径为 `.` 时等同于基路径本身
    if subpath == "." {
        return compile_filesystem_path(path, context, startup_warnings);
    }

    // 特殊基路径时仅项目根与未知路径支持嵌套
    if let Some(special) = parse_special_path(path) {
        let subpath = permission_path::relative_subpath(subpath, context)?;
        let special = match special {
            FileSystemSpecialPath::ProjectRoots { .. } => Ok(FileSystemPath::Special {
                value: FileSystemSpecialPath::project_roots(Some(subpath)),
            }),
            FileSystemSpecialPath::Unknown { path, .. } => Ok(FileSystemPath::Special {
                value: FileSystemSpecialPath::unknown(path, Some(subpath)),
            }),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("filesystem path `{path}` does not support nested entries"),
            )),
        }?;
        // 未知特殊路径给出警告
        if let FileSystemPath::Special { value } = &special {
            maybe_push_unknown_special_path_warning(value, startup_warnings);
        }
        return Ok(special);
    }

    // 普通基路径与相对子路径拼接
    let subpath = permission_path::relative_subpath(subpath, context)?;
    let base = permission_path::absolute_path(path, context)?;
    let path = context
        .resolve_against(&subpath, &base)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    Ok(path.into())
}

// 编译带作用域的 glob 模式
fn compile_scoped_filesystem_pattern(
    path: &str,
    subpath: &str,
    access: FileSystemAccessMode,
    context: &ConfigPathContext,
) -> io::Result<String> {
    // 模式条目目前仅表示拒绝读取，更广访问模式尚无对应语义
    if access != FileSystemAccessMode::Deny {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("filesystem glob subpath `{subpath}` only supports `deny` access"),
        ));
    }
    // 校验子路径为合法后代路径
    let subpath = permission_path::relative_subpath(subpath, context)?;

    match parse_special_path(path) {
        // `:workspace_roots` 的 glob 模式保持符号化，待工作区根确定后一并实例化
        Some(FileSystemSpecialPath::ProjectRoots { .. }) => {
            Ok(project_roots_glob_pattern(Path::new(&subpath)))
        }
        // 其他特殊路径不支持嵌套
        Some(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("filesystem path `{path}` does not support nested entries"),
        )),
        // 普通基路径与子路径拼接后转为配置路径字符串
        None => {
            let base = permission_path::absolute_path(path, context)?;
            context
                .resolve_against(&subpath, &base)
                .and_then(|path| path.to_config_path_string(context.convention()))
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))
        }
    }
}

// 校验读写 glob 路径仅允许尾部 /** 子树形式
fn compile_read_write_glob_path<'a>(
    path: &'a str,
    access: FileSystemAccessMode,
    context: &ConfigPathContext,
) -> io::Result<&'a str> {
    // 不含 glob 时原样返回
    if !permission_path::contains_glob(path, context)? {
        return Ok(path);
    }

    // 去掉尾部 /** 后若不再含 glob 则允许
    let path_without_trailing_glob = remove_trailing_glob_suffix(path);
    if !permission_path::contains_glob(path_without_trailing_glob, context)? {
        return Ok(path_without_trailing_glob);
    }

    // 其余 glob 形式仅支持 deny
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "filesystem glob path `{path}` only supports `deny` access; use an exact path or trailing `/**` for `{access}` subtree access"
        ),
    ))
}

// 收集非 deny 且含不受支持 glob 的路径模式
fn unsupported_read_write_glob_paths(
    filesystem: &FilesystemPermissionsToml,
    context: &ConfigPathContext,
) -> io::Result<Vec<String>> {
    let mut patterns = Vec::new();
    for (path, permission) in &filesystem.entries {
        match permission {
            // 整体访问权限检查去除尾部 /** 后是否仍含 glob
            FilesystemPermissionToml::Access(access) => {
                if *access != FileSystemAccessMode::Deny
                    && permission_path::contains_glob(remove_trailing_glob_suffix(path), context)?
                {
                    patterns.push(path.clone());
                }
            }
            // 作用域权限逐个检查子路径
            FilesystemPermissionToml::Scoped(scoped_entries) => {
                for (subpath, access) in scoped_entries {
                    if *access != FileSystemAccessMode::Deny
                        && permission_path::contains_glob(
                            remove_trailing_glob_suffix(subpath),
                            context,
                        )?
                    {
                        patterns.push(format!("{path}/{subpath}"));
                    }
                }
            }
        }
    }
    Ok(patterns)
}

// 收集未设置扫描深度且含 ** 的拒绝读取模式
fn unbounded_unreadable_globstar_paths(filesystem: &FilesystemPermissionsToml) -> Vec<String> {
    // 已设置最大深度时不告警
    if filesystem.glob_scan_max_depth.is_some() {
        return Vec::new();
    }

    let mut patterns = Vec::new();
    for (path, permission) in &filesystem.entries {
        match permission {
            // 整体拒绝读取路径含 ** 时记录
            FilesystemPermissionToml::Access(FileSystemAccessMode::Deny) => {
                if path.contains("**") {
                    patterns.push(path.clone());
                }
            }
            FilesystemPermissionToml::Access(_) => {}
            // 作用域拒绝读取子路径含 ** 时记录
            FilesystemPermissionToml::Scoped(scoped_entries) => {
                for (subpath, access) in scoped_entries {
                    if *access == FileSystemAccessMode::Deny && subpath.contains("**") {
                        patterns.push(format!("{path}/{subpath}"));
                    }
                }
            }
        }
    }
    patterns
}

// 校验 glob 扫描最大深度不得为 0
fn validate_glob_scan_max_depth(max_depth: Option<usize>) -> io::Result<Option<usize>> {
    match max_depth {
        Some(0) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "glob_scan_max_depth must be at least 1",
        )),
        _ => Ok(max_depth),
    }
}

// 去除路径末尾的 /** 后缀
fn remove_trailing_glob_suffix(path: &str) -> &str {
    path.strip_suffix("/**").unwrap_or(path)
}

// 警告：保持此解析器向前兼容。
// 新增 `:special_path` 不应使旧版 Codex 拒绝配置；未知值故意经
// `FileSystemSpecialPath::Unknown` 往返，以便作为警告呈现并被忽略，
// 而不是中止配置加载。
fn parse_special_path(path: &str) -> Option<FileSystemSpecialPath> {
    match path {
        ":root" => Some(FileSystemSpecialPath::Root),
        ":minimal" => Some(FileSystemSpecialPath::Minimal),
        // `:project_roots` 在规范重命名前已发布，保留为别名
        ":project_roots" | ":workspace_roots" => {
            Some(FileSystemSpecialPath::project_roots(/*subpath*/ None))
        }
        ":tmpdir" => Some(FileSystemSpecialPath::Tmpdir),
        ":slash_tmp" => Some(FileSystemSpecialPath::SlashTmp),
        // 其他冒号前缀视为未知特殊路径
        _ if path.starts_with(':') => {
            Some(FileSystemSpecialPath::unknown(path, /*subpath*/ None))
        }
        // 非冒号前缀不是特殊路径
        _ => None,
    }
}

// 记录警告：写入日志并压入启动警告列表
fn push_warning(startup_warnings: &mut Vec<String>, message: String) {
    tracing::warn!("{message}");
    startup_warnings.push(message);
}

// 生成文件系统条目缺失的警告信息
fn missing_filesystem_entries_warning(profile_name: &str) -> String {
    format!(
        "Permissions profile `{profile_name}` does not define any recognized filesystem entries for this version of Codex. Filesystem access will remain restricted. Upgrade Codex if this profile expects filesystem permissions."
    )
}

// 若为未知特殊路径则记录警告
fn maybe_push_unknown_special_path_warning(
    special: &FileSystemSpecialPath,
    startup_warnings: &mut Vec<String>,
) {
    // 非未知路径直接返回
    let FileSystemSpecialPath::Unknown { path, subpath } = special else {
        return;
    };
    // 按有无子路径生成对应警告
    push_warning(
        startup_warnings,
        match subpath.as_deref() {
            Some(subpath) => format!(
                "Configured filesystem path `{path}` with nested entry `{subpath}` is not recognized by this version of Codex and will be ignored. Upgrade Codex if this path is required."
            ),
            None => format!(
                "Configured filesystem path `{path}` is not recognized by this version of Codex and will be ignored. Upgrade Codex if this path is required."
            ),
        },
    );
}

// 测试模块：权限测试
#[cfg(test)]
#[path = "permissions_tests.rs"]
mod tests;