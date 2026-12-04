use serde::Deserialize;
use serde::Serialize;

/// 附加在有向线程派生边（thread-spawn edge）上的生命周期状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadSpawnEdgeStatus {
    /// 子线程仍存活，或可作为 Open 的派生 agent 恢复（resumable）。
    Open,
    /// 从父/子图的角度看，该子线程已被关闭。
    Closed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    /// 验证 `ThreadSpawnEdgeStatus` 以 snake_case 形式序列化/反序列化。
    #[test]
    fn thread_spawn_edge_status_serializes_as_snake_case() {
        // Open 应序列化为字符串 "open"。
        assert_eq!(
            serde_json::to_string(&ThreadSpawnEdgeStatus::Open)
                .expect("open status should serialize"),
            "\"open\""
        );
        // Closed 应序列化为字符串 "closed"。
        assert_eq!(
            serde_json::to_string(&ThreadSpawnEdgeStatus::Closed)
                .expect("closed status should serialize"),
            "\"closed\""
        );
        // 字符串 "open" 应能反序列化为 Open。
        assert_eq!(
            serde_json::from_str::<ThreadSpawnEdgeStatus>("\"open\"")
                .expect("open status should deserialize"),
            ThreadSpawnEdgeStatus::Open
        );
        // 字符串 "closed" 应能反序列化为 Closed。
        assert_eq!(
            serde_json::from_str::<ThreadSpawnEdgeStatus>("\"closed\"")
                .expect("closed status should deserialize"),
            ThreadSpawnEdgeStatus::Closed
        );
    }
}