// agent 模块的根：声明各子模块并按需重导出（re-export）常用类型与函数。

pub(crate) mod agent_resolver;                         // 解析 agent（目标 → 线程 ID 等）
pub(crate) mod api;                                    // agent 对外 API 类型与 trait
pub(crate) mod child_config;                           // 子代理配置构建（spawn / resume）
pub(crate) mod control;                                // 本地 agent 控制器（LocalAgentControl 等）
pub(crate) mod helper_daybreak;                        // 原生子代理的 Daybreak 意图处理
mod history;                                           // 历史处理（fork 前缀清洗、引用 fork 清洗）
pub(crate) mod host;                                   // 宿主协调相关（准入、Guardian、用量等）
mod registry;                                          // agent 注册表（路径/昵称/深度等）
pub(crate) mod role;                                   // agent 角色解析与应用
pub(crate) mod status;                                 // agent 状态（从事件推导）
pub(crate) mod turn_metrics;                           // 回合指标统计
pub(crate) mod types;                                  // 共享类型（AgentMessage、LiveAgent 等）

// ---- 重导出（crate 内可见）----

pub(crate) use codex_protocol::protocol::AgentStatus;  // agent 状态枚举（重导出协议类型）
pub(crate) use control::LocalAgentControl;             // 本地 agent 控制器
pub(crate) use history::sanitize_agent_fork_prefix;    // 清洗 agent fork 前缀（投影祖先上下文）
pub(crate) use history::sanitize_referenced_agent_fork; // 清洗被引用 agent fork 的祖先范围
pub(crate) use registry::exceeds_thread_spawn_depth_limit; // 是否超过线程派生深度上限
pub(crate) use registry::next_thread_spawn_depth;      // 计算下一个线程派生深度
pub(crate) use status::agent_status_from_event;        // 从事件推导 agent 状态