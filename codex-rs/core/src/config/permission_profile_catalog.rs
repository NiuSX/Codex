// 引入配置层栈类型
use codex_config::ConfigLayerStack;
// 引入配置路径上下文类型
use codex_config::ConfigPathContext;
// 引入需求来源类型
use codex_config::RequirementSource;
// 引入沙箱模式需求类型
use codex_config::SandboxModeRequirement;
// 引入带来源的配置值类型
use codex_config::Sourced;
// 引入权限 TOML 配置类型
use codex_config::permissions_toml::PermissionsToml;
// 引入从权限配置文件推导沙箱模式需求的函数
use codex_config::sandbox_mode_requirement_for_permission_profile;
// 引入权限配置文件类型
use codex_protocol::models::PermissionProfile;

// 引入约束错误类型
use super::ConstraintError;
// 引入约束结果类型
use super::ConstraintResult;
// 引入权限是否被允许的判断函数
use super::is_permission_allowed;
// 引入合并托管权限配置文件的函数
use super::merge_managed_permission_profiles;
// 引入内置完全访问权限配置文件常量
use super::permissions::BUILT_IN_DANGER_FULL_ACCESS_PROFILE;
// 引入内置只读权限配置文件常量
use super::permissions::BUILT_IN_READ_ONLY_PROFILE;
// 引入内置工作区权限配置文件常量
use super::permissions::BUILT_IN_WORKSPACE_PROFILE;
// 引入编译权限配置文件的函数
use super::permissions::compile_permission_profile;
// 引入校验用户权限配置文件名的函数
use super::permissions::validate_user_permission_profile_names;
// 引入校验必需权限配置文件目录的函数
use super::validate_required_permission_profile_catalog;

/// 暴露给客户端的权限配置文件条目及其生效可用性。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionProfileCatalogEntry {
    // 配置文件标识
    pub id: String,
    // 可选描述
    pub description: Option<String>,
    // 是否被允许使用
    pub allowed: bool,
}

/// 使用提供的执行主机路径事实构建生效的权限配置文件目录。
pub fn permission_profile_catalog(
    config_layer_stack: &ConfigLayerStack,
    context: &ConfigPathContext,
) -> std::io::Result<Vec<PermissionProfileCatalogEntry>> {
    // 从生效配置读取 permissions 字段并反序列化
    let permissions = config_layer_stack
        .effective_config()
        .get("permissions")
        .cloned()
        .map(toml::Value::try_into::<PermissionsToml>)
        .transpose()
        .map_err(std::io::Error::other)?;
    // 获取托管需求 TOML
    let requirements_toml = config_layer_stack.requirements_toml();
    // 合并托管权限配置文件
    let permissions = merge_managed_permission_profiles(permissions.as_ref(), requirements_toml)?;

    // 基于合并后的权限构建目录
    permission_profile_catalog_from_permissions(config_layer_stack, permissions.as_ref(), context)
}

// 根据已合并的权限构建权限配置文件目录
pub(super) fn permission_profile_catalog_from_permissions(
    config_layer_stack: &ConfigLayerStack,
    permissions: Option<&PermissionsToml>,
    context: &ConfigPathContext,
) -> std::io::Result<Vec<PermissionProfileCatalogEntry>> {
    // 获取托管需求 TOML
    let requirements_toml = config_layer_stack.requirements_toml();
    // 校验用户权限配置文件名合法性
    validate_user_permission_profile_names(permissions)?;
    // 校验必需的权限配置文件目录完整
    validate_required_permission_profile_catalog(requirements_toml, permissions)?;

    // 组装内置配置文件与用户配置文件的条目序列
    let entries = [
        BUILT_IN_READ_ONLY_PROFILE,
        BUILT_IN_WORKSPACE_PROFILE,
        BUILT_IN_DANGER_FULL_ACCESS_PROFILE,
    ]
    .into_iter()
    .map(|id| (id, None))
    .chain(
        permissions
            .into_iter()
            .flat_map(|permissions| &permissions.entries)
            .map(|(id, profile)| (id.as_str(), profile.description.clone())),
    );
    // 逐条目编译并判断是否可用
    let catalog = entries
        .map(|(id, description)| {
            // 编译成功且满足约束时视为允许
            let allowed = compile_permission_profile(
                permissions,
                id,
                context,
                /*workspace_write*/ None,
                &mut Vec::new(),
            )
            .is_ok_and(|compiled| {
                permission_profile_is_allowed(config_layer_stack, id, &compiled.permission_profile)
            });
            PermissionProfileCatalogEntry {
                id: id.to_string(),
                description,
                allowed,
            }
        })
        .collect();

    // 返回目录条目
    Ok(catalog)
}

// 判断指定权限配置文件是否被允许使用
pub(super) fn permission_profile_is_allowed(
    config_layer_stack: &ConfigLayerStack,
    profile_id: &str,
    permission_profile: &PermissionProfile,
) -> bool {
    // 检查需求中的允许配置文件列表是否包含该 id
    let allowed_by_id = config_layer_stack
        .requirements_toml()
        .allowed_permission_profiles
        .as_ref()
        .is_none_or(|allowed| is_permission_allowed(allowed, profile_id));
    // 同时需满足沙箱模式与文件系统需求
    allowed_by_id
        && permission_profile_satisfies_requirements(config_layer_stack, permission_profile)
}

// 判断权限配置文件是否满足托管需求
pub(super) fn permission_profile_satisfies_requirements(
    config_layer_stack: &ConfigLayerStack,
    permission_profile: &PermissionProfile,
) -> bool {
    // 检查是否满足沙箱模式需求
    let allowed_by_sandbox_mode = config_layer_stack
        .requirements()
        .permission_profile
        .can_set(permission_profile)
        .is_ok();
    // 检查是否满足文件系统拒绝读取需求
    let allowed_by_filesystem = config_layer_stack
        .requirements()
        .filesystem
        .as_ref()
        .is_none_or(|Sourced { value, source }| {
            value.deny_read.is_empty()
                || validate_permission_profile_for_deny_read(permission_profile, source).is_ok()
        });
    // 两项均满足才允许
    allowed_by_sandbox_mode && allowed_by_filesystem
}

/// 校验权限候选是否能执行托管文件系统拒绝。
/// 在应用配置文件需求前调用此校验器，以便原生受限回退可以替换
/// 完全访问或外部沙箱候选。
pub fn validate_permission_profile_for_deny_read(
    permission_profile: &PermissionProfile,
    requirement_source: &RequirementSource,
) -> ConstraintResult<()> {
    // 从权限配置文件推导沙箱模式需求
    let mode = sandbox_mode_requirement_for_permission_profile(permission_profile);
    match mode {
        // 只读与工作区写模式允许
        SandboxModeRequirement::ReadOnly | SandboxModeRequirement::WorkspaceWrite => Ok(()),
        // 完全访问与外部沙箱模式拒绝
        SandboxModeRequirement::DangerFullAccess | SandboxModeRequirement::ExternalSandbox => {
            Err(ConstraintError::InvalidValue {
                field_name: "sandbox_mode",
                candidate: format!("{mode:?}"),
                allowed: "[read-only, workspace-write]".to_string(),
                requirement_source: requirement_source.clone(),
            })
        }
    }
}