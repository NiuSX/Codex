// 引入受约束值类型
use codex_config::Constrained;
// 引入约束结果类型
use codex_config::ConstraintResult;
// 引入活动权限配置文件类型
use codex_protocol::models::ActivePermissionProfile;
// 引入权限配置文件类型
use codex_protocol::models::PermissionProfile;
// 引入权限配置文件快照类型
use codex_protocol::models::PermissionProfileSnapshot;
// 引入配置文件工作区根类型
use codex_protocol::models::ProfileWorkspaceRoot;
// 引入路径 URI 类型
use codex_utils_path_uri::PathUri;

// 权限配置文件状态，持有受约束的权限配置文件快照
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PermissionProfileState {
    // 受约束的权限配置文件快照
    permission_profile: Constrained<PermissionProfileSnapshot>,
}

// 权限配置文件状态实现块
impl PermissionProfileState {
    // 从旧版受约束权限配置文件构造状态
    pub(crate) fn from_constrained_legacy(
        constrained_permission_profile: Constrained<PermissionProfile>,
    ) -> ConstraintResult<Self> {
        // 用旧版权限配置文件构造快照
        let snapshot =
            PermissionProfileSnapshot::legacy(constrained_permission_profile.get().clone());
        Self::from_constrained_snapshot(constrained_permission_profile, snapshot)
    }

    // 从受约束权限配置文件、活动配置文件与工作区根构造状态
    pub(crate) fn from_constrained_active_profile(
        constrained_permission_profile: Constrained<PermissionProfile>,
        active_permission_profile: Option<ActivePermissionProfile>,
        profile_workspace_roots: Vec<PathUri>,
    ) -> ConstraintResult<Self> {
        // 克隆当前权限配置文件
        let permission_profile = constrained_permission_profile.get().clone();
        // 有活动配置文件时构建带工作区根的快照，否则用旧版快照
        let snapshot = match active_permission_profile {
            Some(active_permission_profile) => {
                PermissionProfileSnapshot::active_with_profile_workspace_roots(
                    permission_profile,
                    active_permission_profile,
                    profile_workspace_roots
                        .into_iter()
                        .map(ProfileWorkspaceRoot::from)
                        .collect(),
                )
            }
            None => PermissionProfileSnapshot::legacy(permission_profile),
        };
        Self::from_constrained_snapshot(constrained_permission_profile, snapshot)
    }

    // 从受约束权限配置文件与给定快照构造状态
    pub(crate) fn from_constrained_snapshot(
        constrained_permission_profile: Constrained<PermissionProfile>,
        permission_profile: PermissionProfileSnapshot,
    ) -> ConstraintResult<Self> {
        // 以原约束校验候选快照的权限配置文件部分
        let permission_profile = Constrained::new(permission_profile, move |candidate| {
            constrained_permission_profile.can_set(candidate.permission_profile())
        })?;
        Ok(Self { permission_profile })
    }

    // 返回当前权限配置文件引用
    pub(crate) fn permission_profile(&self) -> &PermissionProfile {
        self.permission_profile.get().permission_profile()
    }

    // 返回当前快照的克隆
    pub(crate) fn snapshot(&self) -> PermissionProfileSnapshot {
        self.permission_profile.get().clone()
    }

    // 返回可选的活动权限配置文件
    pub(crate) fn active_permission_profile(&self) -> Option<ActivePermissionProfile> {
        self.permission_profile.get().active_permission_profile()
    }

    // 返回配置文件工作区根切片
    pub(crate) fn profile_workspace_roots(&self) -> &[ProfileWorkspaceRoot] {
        self.permission_profile.get().profile_workspace_roots()
    }

    // 检查能否设置指定的旧版权限配置文件
    pub(crate) fn can_set_legacy_permission_profile(
        &self,
        permission_profile: &PermissionProfile,
    ) -> ConstraintResult<()> {
        // 构造候选快照并校验
        let candidate = PermissionProfileSnapshot::legacy(permission_profile.clone());
        self.permission_profile.can_set(&candidate)
    }

    // 设置旧版权限配置文件
    pub(crate) fn set_legacy_permission_profile(
        &mut self,
        permission_profile: PermissionProfile,
    ) -> ConstraintResult<()> {
        self.permission_profile
            .set(PermissionProfileSnapshot::legacy(permission_profile))
    }

    // 设置权限配置文件快照
    pub(crate) fn set_permission_profile_snapshot(
        &mut self,
        snapshot: PermissionProfileSnapshot,
    ) -> ConstraintResult<()> {
        self.permission_profile.set(snapshot)
    }
}