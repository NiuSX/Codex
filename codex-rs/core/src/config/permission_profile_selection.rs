// 引入配置需求 TOML 类型
use codex_config::ConfigRequirementsToml;
// 引入权限 TOML 配置类型
use codex_config::permissions_toml::PermissionsToml;

/// 已选定的权限配置文件及其未编译的配置与托管目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPermissionProfileSelection<'a> {
    /// 由配置与托管需求共同选出的生效配置文件标识。
    pub profile_id: Option<&'a str>,
    /// 已配置与托管的命名配置文件，尚未做平台相关编译。
    pub profiles: Option<PermissionsToml>,
}

/// 解析生效的权限配置文件，但不解释配置文件中的路径。
///
/// 托管配置文件与允许列表按 Core 的常规选择规则应用，
/// 合并后的配置文件目录保持未编译状态，交由执行器解释。
pub fn resolve_permission_profile_selection<'a>(
    configured_profiles: Option<&PermissionsToml>,
    configured_default_profile_id: Option<&'a str>,
    requirements: &'a ConfigRequirementsToml,
) -> std::io::Result<ResolvedPermissionProfileSelection<'a>> {
    // 调用核心解析逻辑得到生效选择结果
    let selection = super::resolve_effective_permission_selection(
        configured_profiles,
        /*default_permissions_override*/ None,
        /*persisted_profile_id*/ None,
        configured_default_profile_id,
        requirements,
        &mut Vec::new(),
    )?;

    // 仅保留选中的配置文件标识与未编译目录
    Ok(ResolvedPermissionProfileSelection {
        profile_id: selection.selected_profile_id,
        profiles: selection.profiles,
    })
}

// 测试模块：权限配置文件选择测试
#[cfg(test)]
#[path = "permission_profile_selection_tests.rs"]
mod tests;