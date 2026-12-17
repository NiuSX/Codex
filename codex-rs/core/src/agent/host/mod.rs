// 声明子模块（mod 声明按字母顺序排列）
mod admission;        // 回合准入（host 容量申请）
mod completion;       // 回合结果上报（宿主托管的结果投递）
mod guardian;         // Guardian 根授权证据读取
mod invocation;       // 工具调用生命周期与子代理准备/启动绑定
mod mcp_metadata;     // MCP 插件归属元数据接收方
mod ownership;        // agent 运行时所有权与运行时服务
mod service_tier;     // 服务层级（service tier）传播与接受
mod session_reader;   // 会话读取器与 agent 引用
mod spawn;            // 子代理 spawn 实现
mod types;            // 各类共享类型
mod usage;            // agent 用量统计与上报

// ---- 公开导出（pub use）----

pub use admission::AgentTurnAdmission;                // 宿主回合准入 trait
pub use admission::AgentTurnAdmissionRequest;         // 准入请求（thread_id + turn_id）
pub use completion::AgentTurnOutcomeReporter;         // 回合结果上报 trait
pub use guardian::AgentGuardianContext;               // 根授权证据提供者 trait
pub use invocation::HostToolInvocationLookup;         // 实时 V2 工具查找的 opt-in 标记
pub(crate) use invocation::InvocationReservation;     // 工具调用 ID 预留（crate 内可见）
pub use invocation::ToolInvocationContext;            // 单次工具调用句柄
pub(crate) use invocation::create;                    // 创建并启动宿主子代理（crate 内）
pub(crate) use invocation::prepare;                   // 准备子代理继承上下文（crate 内）
pub(crate) use invocation::tool_invocation;           // 按 turn_id/call_id 查找活动调用（crate 内）
pub use mcp_metadata::AgentMcpMetadataRecipient;      // MCP 插件归属元数据接收方
pub use ownership::AgentRuntimeOwnership;             // agent 运行时所有权
pub(crate) use ownership::AgentRuntimeServices;       // agent 运行时服务集合（crate 内）
pub use service_tier::AgentServiceTier;               // agent 服务层级
pub(crate) use service_tier::ServiceTierAcceptance;   // 服务层级接受结果（crate 内）
pub(crate) use service_tier::host_child_uses_shared_service_tier; // 宿主子代理是否共用服务层级（crate 内）
pub(crate) use service_tier::propagate_config_update; // 传播配置更新（crate 内）
pub(crate) use service_tier::service_tier;            // 获取服务层级（crate 内）
pub use session_reader::AgentRef;                     // agent 引用
pub use session_reader::AgentSessionReader;           // agent 会话读取器
pub use types::HostThreadSpawnReservation;            // 宿主线程 spawn 预留（容量槽位）
pub use types::InheritedSessionId;                    // 继承的会话 ID
pub use types::PreparedChildContext;                  // 已准备好的子代理上下文
pub(crate) use types::PreparedChildInheritance;       // 子代理继承相关（crate 内）
pub use types::RestrictRootCapabilities;              // 限制根能力
pub use usage::AgentUsageAccounting;                  // agent 用量记账
pub use usage::AgentUsageReport;                      // agent 用量报告
pub use usage::UsageAccountingDecision;               // 用量记账决策