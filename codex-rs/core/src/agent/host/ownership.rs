//! 在线程的启动贡献者（startup contributors）完成之后，一次性捕获协调提供者（coordination providers）。

use super::AgentGuardianContext;                       // Guardian 根授权证据提供者 trait
use super::AgentServiceTier;                           // agent 服务层级 trait
use super::AgentSessionReader;                         // agent 会话读取器 trait
use super::AgentTurnAdmission;                         // 回合准入 trait（宿主容量申请）
use super::AgentUsageAccounting;                       // agent 用量记账 trait
use codex_extension_api::ExtensionData;                // 扩展数据（按类型存取扩展项）
use codex_protocol::error::CodexErr;                   // Core 统一错误
use codex_protocol::error::Result;                     // 结果类型（Core 统一错误）
use std::sync::Arc;                                    // 原子引用计数

/// 在启动时选择本运行时的协调所有者（coordination owner）。
/// 仅安装提供者（providers）并**不会**选择宿主所有权（host ownership）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentRuntimeOwnership {
    /// 默认值：由 Controller 协调（Core 内部调度）。
    #[default]
    Controller,
    /// 宿主协调：要求提供 [`AgentTurnAdmission`]（回合准入）提供者。
    ///
    /// 说明：
    /// - Core 会跳过 controller 的 rollout 预算记账（rollout-budget accounting）与预算提醒；
    /// - 安装 [`AgentUsageAccounting`] 可接收用量报告；
    /// - 安装 [`AgentSessionReader`] 可渲染 V2 子代理名册（subagent roster）；
    /// - 可选的 [`AgentServiceTier`] 会把根（root）已提交的服务层级共享给其子代理；
    /// - [`AgentGuardianContext`] 为分离的 Guardian 审查提供可信的根证据。
    Host,
}

/// 运行时协调服务：要么是 Controller（Core 内部），要么是 Host（宿主提供）。
pub(crate) enum AgentRuntimeServices {
    /// Controller 协调（不使用宿主提供者）。
    Controller,
    /// 宿主协调，携带一组宿主提供的服务。
    Host(HostAgentServices),
}

/// 宿主提供的协调服务集合。
pub(crate) struct HostAgentServices {
    /// 可选的 Guardian 根授权证据提供者。
    pub(crate) guardian_context: Option<Arc<dyn AgentGuardianContext>>,
    /// 可选的 agent 会话读取器（用于渲染 V2 子代理名册）。
    pub(crate) session_reader: Option<Arc<dyn AgentSessionReader>>,
    /// 必需的回合准入提供者（宿主容量申请）。
    pub(crate) turn_admission: Arc<dyn AgentTurnAdmission>,
    /// 可选的用量记账提供者（接收用量报告）。
    pub(crate) usage_accounting: Option<Arc<dyn AgentUsageAccounting>>,
    /// 可选的服务层级提供者（共享根已提交的服务层级）。
    pub(crate) service_tier: Option<Arc<dyn AgentServiceTier>>,
}

impl AgentRuntimeServices {
    /// 从扩展数据中捕获运行时协调服务。
    ///
    /// 逻辑：
    /// 1. 若扩展数据中的 `AgentRuntimeOwnership` 不是 `Host`（或未设置），
    ///    则返回 `Controller`，即不使用任何宿主提供者；
    /// 2. 否则必须存在 `Arc<dyn AgentTurnAdmission>` 提供者，
    ///    缺失时返回 `InvalidRequest`（提示需要在启动前安装）；
    /// 3. 其余提供者（guardian_context、session_reader、usage_accounting、service_tier）
    ///    均为可选，存在则克隆取出，不存在则为 `None`。
    pub(crate) fn from_extensions(data: &ExtensionData) -> Result<Self> {
        // 未选择 Host 所有权时，直接走 Controller 路径。
        if data.get::<AgentRuntimeOwnership>().as_deref() != Some(&AgentRuntimeOwnership::Host) {
            return Ok(Self::Controller);
        }
        // Host 所有权要求必须提供回合准入；缺失则报错。
        let turn_admission = data.get::<Arc<dyn AgentTurnAdmission>>().ok_or_else(|| {
            CodexErr::InvalidRequest(
                "host coordination requires AgentTurnAdmission before startup".into(),
            )
        })?;
        // 组装宿主服务集合：准入必需，其余可选。
        Ok(Self::Host(HostAgentServices {
            guardian_context: data
                .get::<Arc<dyn AgentGuardianContext>>()
                .as_deref()
                .cloned(),
            session_reader: data
                .get::<Arc<dyn AgentSessionReader>>()
                .as_deref()
                .cloned(),
            turn_admission: Arc::clone(turn_admission.as_ref()),
            usage_accounting: data
                .get::<Arc<dyn AgentUsageAccounting>>()
                .as_deref()
                .cloned(),
            service_tier: data.get::<Arc<dyn AgentServiceTier>>().as_deref().cloned(),
        }))
    }
}