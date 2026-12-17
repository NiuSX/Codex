//! 用于原生上下文构造的、只读的宿主 agent 会话成员关系（membership）。

use codex_protocol::AgentPath;                         // agent 路径（用于标识 agent 在会话中的位置）
use codex_protocol::ThreadId;                          // 线程标识
use codex_protocol::error::Result;                     // 结果类型（Core 统一错误）
use futures::future::BoxFuture;                        // 装箱的异步 future，便于 trait 对象化

/// 在所选所有者（owner）的 agent 会话中，一个 agent 的身份标识。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRef {
    /// 该 agent 的线程 ID。
    pub thread_id: ThreadId,
    /// 该 agent 在会话中的路径。
    pub path: AgentPath,
}

/// 作用域限定在单个运行时的 agent 会话视图，应在宿主拥有的启动或恢复之前安装。
///
/// 使用要点：
/// - 读取操作**不得**注册、加载或恢复 agent（只读语义）；
/// - 当成员关系不可用时，应返回错误；
/// - 实现可以读取本地缓存，也可以查询其协调器（coordinator）；
/// - Core 在渲染环境片段（environment fragment）时，会为有界的 V2 名册（bounded V2 roster）
///   读取子代理路径；
/// - 若读取失败，Core 会渲染**不含名册**的片段（即降级处理，不报错中断）。
pub trait AgentSessionReader: Send + Sync {
    /// 返回根（root）agent；当本运行时就是根时，返回自身。
    fn root(&self) -> BoxFuture<'_, Result<AgentRef>>;

    /// 返回结构上的父（structural parent）；只有根没有父。
    fn parent(&self) -> BoxFuture<'_, Result<Option<AgentRef>>>;

    /// 返回已注册的直接子代理（direct children），包含未加载的成员，
    /// 但排除临时预留（provisional reservations）以及历史/已移除的关系。
    ///
    /// 排序要求：先返回已加载（loaded）的子代理，再在每个分组内按路径字母序排列，
    /// 与原生名册（native rosters）的排序保持一致。
    fn children(&self) -> BoxFuture<'_, Result<Vec<AgentRef>>>;
}