use std::future::Future;
use std::pin::Pin;

use codex_protocol::ThreadId;

use crate::AgentGraphStoreResult;
use crate::ThreadSpawnEdgeStatus;

/// [`AgentGraphStore`] 各操作返回的 Future 类型。
///
/// 这是一个装箱的、可 `Send` 的动态 Future，输出为 [`AgentGraphStoreResult<T>`]，
/// 生命周期 `'a` 通常与 `&self` 借用绑定。
pub type AgentGraphStoreFuture<'a, T> =
    Pin<Box<dyn Future<Output = AgentGraphStoreResult<T>> + Send + 'a>>;

/// 持久化的线程派生父子拓扑的存储无关边界（抽象接口）。
///
/// 各实现应保证 list 类方法返回稳定顺序，使调用方可以把持久化的图状态
/// 与内存中的实时状态合并，而不会产生不确定的输出。
pub trait AgentGraphStore: Send + Sync {
    /// 插入或替换某个被派生线程的有向父/子边。
    ///
    /// 每个 `child_thread_id` 最多只有一个持久化的父线程。重复插入同一个子线程时，
    /// 应把父线程和状态都更新为本次传入的值。
    /// 该边可能在该子线程的元数据或历史记录存在之前就被写入。
    /// 写入成功后，子线程必须能通过 list 类方法被发现。
    fn upsert_thread_spawn_edge(
        &self,
        parent_thread_id: ThreadId,
        child_thread_id: ThreadId,
        status: ThreadSpawnEdgeStatus,
    ) -> AgentGraphStoreFuture<'_, ()>;

    /// 更新某个被派生线程的入边（incoming edge）的持久化生命周期状态。
    ///
    /// 若子线程不存在，实现应将其视为成功的无操作（no-op）。
    fn set_thread_spawn_edge_status(
        &self,
        child_thread_id: ThreadId,
        status: ThreadSpawnEdgeStatus,
    ) -> AgentGraphStoreFuture<'_, ()>;

    /// 列出某个父线程的直接派生子线程。
    ///
    /// 当 `status_filter` 为 `Some` 时，只返回状态完全匹配的子边。
    /// 当它为 `None` 时，返回所有直接子边而不论状态，
    /// 包括未来某个存储实现可能新增的状态。
    fn list_thread_spawn_children(
        &self,
        parent_thread_id: ThreadId,
        status_filter: Option<ThreadSpawnEdgeStatus>,
    ) -> AgentGraphStoreFuture<'_, Vec<ThreadId>>;

    /// 按广度优先列出被派生的后代线程：先按深度，再按线程 ID 排序。
    ///
    /// `status_filter` 会作用于每一条被遍历的边，而不只是返回的后代本身。
    /// 例如 `Some(Open)` 只沿 Open 边遍历，因此位于 Closed 边之下的后代不会被包含，
    /// 即使它们自身的入边是 Open。`None` 则不区分状态，遍历并返回所有持久化的边。
    fn list_thread_spawn_descendants(
        &self,
        root_thread_id: ThreadId,
        status_filter: Option<ThreadSpawnEdgeStatus>,
    ) -> AgentGraphStoreFuture<'_, Vec<ThreadId>>;
}