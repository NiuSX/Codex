/// agent graph store 操作返回的结果类型。
pub type AgentGraphStoreResult<T> = Result<T, AgentGraphStoreError>;

/// agent graph store 各实现共享的错误类型。
#[derive(Debug, thiserror::Error)]
pub enum AgentGraphStoreError {
    /// 调用方提供了无效的请求数据。
    #[error("invalid agent graph store request: {message}")]
    InvalidRequest {
        /// 面向用户的无效请求说明。
        message: String,
    },

    /// 用于无法归入更具体类别的实现失败的兜底错误。
    #[error("agent graph store internal error: {message}")]
    Internal {
        /// 面向用户的实现失败说明。
        message: String,
    },
}