//! Storage-neutral parent/child topology for thread-spawned agents.
//!
//! 与存储无关的代理派生拓扑（父子 spawn 边）。

mod error;
mod local;
mod store;
mod types;

pub use error::AgentGraphStoreError;
pub use error::AgentGraphStoreResult;
pub use local::LocalAgentGraphStore;
pub use store::AgentGraphStore;
pub use store::AgentGraphStoreFuture;
pub use types::ThreadSpawnEdgeStatus;
