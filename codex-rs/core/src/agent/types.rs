//! 控制器及其调用方共享的 agent 数据与执行预留（execution reservations）。
//! 后端操作与本地准入策略由各自的实现负责。

use crate::context::MultiAgentRoleInstructions;        // 多 agent 角色指令
use crate::environment_selection::TurnEnvironmentSnapshot; // 回合环境快照
use codex_protocol::AgentPath;                         // agent 路径
use codex_protocol::ThreadId;                          // 线程 ID
use codex_protocol::protocol::AgentStatus;             // agent 状态
use codex_protocol::turn_input::CyberAccessProgram;    // 网络访问程序（Daybreak 等）
use std::collections::HashMap;                         // 哈希表（用于继承的客户端元数据）

/// 已加载与未加载 agent 共享的注册表身份（registry identity）。
///
/// 说明：
/// - 已注册的 agent 拥有 `agent_id`；
/// - 处于预留（reserved）状态的派生可能仍在等待其 ID。
#[derive(Clone, Debug, Default)]
pub struct AgentMetadata {
    /// 线程 ID（可能尚未分配）。
    pub agent_id: Option<ThreadId>,
    /// agent 路径。
    pub agent_path: Option<AgentPath>,
    /// agent 昵称。
    pub agent_nickname: Option<String>,
    /// agent 角色名。
    pub agent_role: Option<String>,
}

/// 派生子代理时的 fork 模式。
///
/// 当前仅有 `FullHistory`：继承完整历史。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpawnAgentForkMode {
    /// 完整历史 fork。
    FullHistory,
}

/// 派生时的程序（program）来源：是子代理自行选择的，还是从父回合复制的。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpawnProgramSource {
    /// 默认：子代理显式选择。
    #[default]
    Explicit,
    /// 来自父回合（随父回合复制，可能需要适配子代理的模型）。
    ParentTurn,
}

/// 派生子代理时的选项集合。
#[derive(Clone, Debug, Default)]
pub struct SpawnAgentOptions {
    /// 请求的 service tier。
    pub service_tier: Option<String>,
    /// 请求国家（用于路由/合规）。
    pub request_country: codex_protocol::RequestCountry,
    /// 父代派生调用 ID（用于 fork 时定位父调用）。
    pub fork_parent_spawn_call_id: Option<String>,
    /// fork 模式（可选）。
    pub fork_mode: Option<SpawnAgentForkMode>,
    /// 父线程 ID（可选）。
    pub parent_thread_id: Option<ThreadId>,
    /// 父回合 ID（可选）。
    pub parent_turn_id: Option<String>,
    /// 把委托的用量归属到发起该委托的回合（turn_trigger）。
    pub turn_trigger: Option<String>,
    /// 根回合 ID（可选）。
    pub root_turn_id: Option<String>,
    /// 从请求子代理的回合捕获的客户端归属元数据。
    pub inherited_client_metadata: HashMap<String, String>,
    /// 请求子代理的步骤所捕获的可继承绑定（环境快照）。
    pub environments: Option<TurnEnvironmentSnapshot>,
    /// 请求子代理的回合中的插件选择。
    /// 省略（`None`）则继承父代理当前的选择；显式列表（包括空列表）会覆盖它们与历史。
    pub disabled_plugin_ids: Option<Vec<String>>,
    /// 多 agent V2 的用量提示（已解析）。
    pub multi_agent_v2_usage_hints: Option<ResolvedMultiAgentV2UsageHints>,
    /// 网络访问程序（可选）。
    pub cyber_access_program: Option<CyberAccessProgram>,
    /// 父代理的选择应用于子代理首回合，且可能需要适配子代理的模型。
    pub cyber_access_program_source: SpawnProgramSource,
}

/// 从已加载 agent 观察到的身份与状态（不持有其运行时句柄）。
#[derive(Clone, Debug)]
pub struct LiveAgent {
    /// 线程 ID。
    pub thread_id: ThreadId,
    /// agent 元数据。
    pub metadata: AgentMetadata,
    /// agent 状态。
    pub status: AgentStatus,
}

/// 已解析的多 agent V2 用量提示（区分根与子代理）。
#[derive(Clone, Debug, Default)]
pub struct ResolvedMultiAgentV2UsageHints {
    /// 根（root）agent 的用量提示。
    pub root: Option<MultiAgentRoleInstructions>,
    /// 子代理的用量提示。
    pub subagent: Option<MultiAgentRoleInstructions>,
}

/// 消息投递模式。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MessageDeliveryMode {
    /// 只投递到邮箱，不启动空闲的 agent。
    QueueOnly,
    /// 投递给活动回合；若 agent 空闲则启动工作。
    TriggerTurn,
}

/// agent 消息：区分“需要上下文包装的文本”与“模型提供的加密内容”。
pub enum AgentMessage {
    /// 纯文本。
    Plaintext(String),
    /// 加密内容（模型提供的加密形式）。
    Encrypted(String),
}

/// 持有一个后端拥有的预留，直到回合结束或被取消。
///
/// 说明：
/// - permit 的析构函数负责释放容量或安排后端清理；
/// - 远程后端还必须在 worker 丢失后恢复预留——此时不会有 Rust 析构函数运行；
/// - `#[must_use]` 提示必须持有该守卫直到被准入回合结束。
#[must_use = "hold the execution guard for the lifetime of the admitted turn"]
pub struct AgentExecutionGuard {
    /// 内部 permit（trait 对象，负责实际的释放/清理逻辑）。
    _permit: Box<dyn Send + Sync>,
}

impl AgentExecutionGuard {
    /// 用给定的 permit 构造执行守卫。
    pub fn new(permit: impl Send + Sync + 'static) -> Self {
        Self {
            _permit: Box::new(permit),
        }
    }
}

#[cfg(test)]
#[path = "types_tests.rs"]                            // 测试模块位于同目录的 types_tests.rs
mod tests;