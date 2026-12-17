// agent 注册表：限制并追踪同一用户会话内的 agent（线程）、路径、昵称与淘汰环境。

use crate::agent::types::AgentMetadata;                // agent 元数据
use crate::config::Config;                             // 配置
use crate::environment_selection::TurnEnvironmentSnapshot; // 回合环境快照
use codex_protocol::AgentPath;                         // agent 路径
use codex_protocol::ThreadId;                          // 线程 ID
use codex_protocol::error::AgentErrorContext;          // agent 错误上下文（用于附加错误标注）
use codex_protocol::error::CodexErr;                   // Core 统一错误
use codex_protocol::error::CodexErrorDetails;          // 错误详情
use codex_protocol::error::Result;                     // 结果类型
use codex_protocol::protocol::SessionSource;           // 会话来源
use codex_protocol::protocol::SubAgentSource;          // 子代理来源
use codex_protocol::protocol::TurnEnvironmentSelection; // 回合环境选择
use rand::prelude::IndexedRandom;                      // 随机选择（从切片中随机取一项）
use std::collections::HashMap;                         // 哈希表
use std::collections::HashSet;                         // 哈希集合
use std::collections::hash_map::Entry;                 // 哈希表条目
use std::sync::Arc;                                    // 原子引用计数
use std::sync::Mutex;                                  // 互斥锁
use std::sync::atomic::AtomicUsize;                    // 原子 usize
use std::sync::atomic::Ordering;                       // 原子内存序

/// 该结构用于为 Codex 的多 agent 能力增加一些限制。在当前实现中，它限制：
/// * 每个用户会话的子代理（即线程）总数
///
/// 该结构被同一用户会话中的所有 agent 共享（因为 `LocalAgentControl` 是共享的）。
#[derive(Default)]
pub(crate) struct AgentRegistry {
    /// 活跃 agent 的详细信息（树、线程路径、已用昵称、昵称重置计数）。
    active_agents: Mutex<ActiveAgents>,
    /// 已派生的 agent 总数（用于容量限制）。
    total_count: AtomicUsize,
}

/// 受互斥锁保护的活动 agent 状态。
#[derive(Default)]
struct ActiveAgents {
    /// 以路径字符串为键的 agent 元数据表（即 agent 树）。
    agent_tree: HashMap<String, AgentMetadata>,
    /// 以线程 ID 为键的已注册 agent（记录其路径与淘汰环境）。
    thread_paths: HashMap<ThreadId, RegisteredAgent>,
    /// 已被占用的 agent 昵称集合。
    used_agent_nicknames: HashSet<String>,
    /// 昵称池重置（重置轮次）计数。
    nickname_reset_count: usize,
}

/// 在子代理运行时被卸载（unloaded）期间保留的生效配置与执行器绑定。
#[derive(Clone)]
pub(crate) struct EvictedEnvironments {
    /// 历史模式。
    pub(crate) history_mode: codex_protocol::protocol::ThreadHistoryMode,
    /// 配置（Arc 共享）。
    pub(crate) config: Arc<Config>,
    /// 是否拥有独立的 service tier。
    pub(crate) has_independent_service_tier: bool,
    /// 环境选择列表。
    pub(crate) selections: Vec<TurnEnvironmentSelection>,
    /// 环境绑定快照。
    pub(crate) bindings: TurnEnvironmentSnapshot,
}

/// 已注册的 agent 信息：路径 + 可选的淘汰环境。
struct RegisteredAgent {
    /// agent 路径字符串。
    path: String,
    /// 若该 agent 运行时被淘汰，则保存其环境与配置。
    evicted_environments: Option<EvictedEnvironments>,
}

impl RegisteredAgent {
    /// 以给定路径构造已注册 agent（无淘汰环境）。
    fn new(path: String) -> Self {
        Self {
            path,
            evicted_environments: None,
        }
    }
}

/// 根据昵称重置计数格式化昵称。
///
/// - 计数为 0：直接返回原名；
/// - 否则：追加序数后缀（如 "Alice the 2nd"），并按英文序数规则选择 st/nd/rd/th
///   （11~13 一律用 th）。
fn format_agent_nickname(name: &str, nickname_reset_count: usize) -> String {
    match nickname_reset_count {
        0 => name.to_string(),
        reset_count => {
            let value = reset_count + 1;
            let suffix = match value % 100 {
                11..=13 => "th",
                _ => match value % 10 {
                    1 => "st", // codespell:ignore
                    2 => "nd", // codespell:ignore
                    3 => "rd", // codespell:ignore
                    _ => "th", // codespell:ignore
                },
            };
            format!("{name} the {value}{suffix}")
        }
    }
}

/// 从会话来源中取派生深度。
///
/// 仅 `ThreadSpawn` 来源携带深度；其他子代理来源与普通来源均视为 0。
fn session_depth(session_source: &SessionSource) -> i32 {
    match session_source {
        SessionSource::SubAgent(SubAgentSource::ThreadSpawn { depth, .. }) => *depth,
        SessionSource::SubAgent(_) => 0,
        _ => 0,
    }
}

/// 计算下一个线程派生深度（饱和加 1，避免溢出）。
pub(crate) fn next_thread_spawn_depth(session_source: &SessionSource) -> i32 {
    session_depth(session_source).saturating_add(1)
}

/// 判断派生深度是否超过上限。
pub(crate) fn exceeds_thread_spawn_depth_limit(depth: i32, max_depth: i32) -> bool {
    depth > max_depth
}

impl AgentRegistry {
    /// 预留一个派生存量槽位。
    ///
    /// 若提供了 `max_threads`：尝试原子递增（失败则返回 `AgentLimitReached`，
    /// 附 `RegistryCapacity` 上下文）；否则直接递增总数。
    /// 返回的 `SpawnReservation` 在未 `commit` 时于 Drop 中回收槽位。
    pub(crate) fn reserve_spawn_slot(
        self: &Arc<Self>,
        max_threads: Option<usize>,
    ) -> Result<SpawnReservation> {
        if let Some(max_threads) = max_threads {
            if !self.try_increment_spawned(max_threads) {
                return Err(
                    CodexErr::new(CodexErrorDetails::AgentLimitReached { max_threads })
                        .with_agent_context(AgentErrorContext::RegistryCapacity),
                );
            }
        } else {
            self.total_count.fetch_add(1, Ordering::AcqRel);
        }
        Ok(SpawnReservation {
            state: Arc::clone(self),
            active: true,
            reserved_agent_nickname: None,
            reserved_agent_path: None,
        })
    }

    /// 释放某个已派生线程的登记（若该 agent 非根，则同时递减总数）。
    pub(crate) fn release_spawned_thread(&self, thread_id: ThreadId) {
        let removed_counted_agent = {
            let mut active_agents = self
                .active_agents
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // 先按线程 ID 取路径，再从 agent 树移除对应元数据；
            // 若被移除的不是根（路径不为根），则视为“计入总数”的 agent。
            active_agents
                .thread_paths
                .remove(&thread_id)
                .and_then(|agent| active_agents.agent_tree.remove(agent.path.as_str()))
                .is_some_and(|metadata| {
                    !metadata.agent_path.as_ref().is_some_and(AgentPath::is_root)
                })
        };
        if removed_counted_agent {
            self.total_count.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// 登记根线程。
    ///
    /// 若根路径尚无条目，则以给定线程 ID 创建根元数据；随后在线程路径表中记录根线程。
    pub(crate) fn register_root_thread(&self, thread_id: ThreadId) {
        let mut active_agents = self
            .active_agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let root_path = AgentPath::ROOT.to_string();
        let root_thread_id = active_agents
            .agent_tree
            .entry(root_path.clone())
            .or_insert_with(|| AgentMetadata {
                agent_id: Some(thread_id),
                agent_path: Some(AgentPath::root()),
                ..Default::default()
            })
            .agent_id;
        if let Some(root_thread_id) = root_thread_id {
            active_agents
                .thread_paths
                .insert(root_thread_id, RegisteredAgent::new(root_path));
        }
    }

    /// 按路径查找 agent 的线程 ID。
    pub(crate) fn agent_id_for_path(&self, agent_path: &AgentPath) -> Option<ThreadId> {
        self.active_agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .agent_tree
            .get(agent_path.as_str())
            .and_then(|metadata| metadata.agent_id)
    }

    /// 按线程 ID 查找 agent 元数据（先在线程路径表中取路径，再在 agent 树中取元数据）。
    pub(crate) fn agent_metadata_for_thread(&self, thread_id: ThreadId) -> Option<AgentMetadata> {
        let active_agents = self
            .active_agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        active_agents
            .thread_paths
            .get(&thread_id)
            .and_then(|agent| active_agents.agent_tree.get(&agent.path))
            .cloned()
    }

    /// 保存某线程被淘汰（卸载）时的环境信息。
    pub(crate) fn save_evicted_environments(
        &self,
        thread_id: ThreadId,
        environments: EvictedEnvironments,
    ) {
        let mut active_agents = self
            .active_agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(agent) = active_agents.thread_paths.get_mut(&thread_id) {
            agent.evicted_environments = Some(environments);
        }
    }

    /// 读取某线程被淘汰时的环境信息（若有）。
    pub(crate) fn evicted_environments(&self, thread_id: ThreadId) -> Option<EvictedEnvironments> {
        let active_agents = self
            .active_agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        active_agents
            .thread_paths
            .get(&thread_id)
            .and_then(|agent| agent.evicted_environments.clone())
    }

    /// 清除某线程的淘汰环境信息。
    pub(crate) fn clear_evicted_environments(&self, thread_id: ThreadId) {
        let mut active_agents = self
            .active_agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(agent) = active_agents.thread_paths.get_mut(&thread_id) {
            agent.evicted_environments = None;
        }
    }

    /// 返回所有存活的 agent 元数据（排除根与未分配线程 ID 的项）。
    pub(crate) fn live_agents(&self) -> Vec<AgentMetadata> {
        self.active_agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .agent_tree
            .values()
            .filter(|metadata| {
                metadata.agent_id.is_some()
                    && !metadata.agent_path.as_ref().is_some_and(AgentPath::is_root)
            })
            .cloned()
            .collect()
    }

    /// 登记一个新派生的线程。
    ///
    /// 处理：
    /// - 记录已用昵称；
    /// - 在线程路径表中插入（若该线程此前有不同路径，移除旧路径的树条目）；
    /// - 在 agent 树中插入（若同一路径此前对应不同线程，移除旧线程的路径登记）。
    fn register_spawned_thread(&self, agent_metadata: AgentMetadata) {
        let Some(thread_id) = agent_metadata.agent_id else {
            return;
        };
        let mut active_agents = self
            .active_agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // 键：优先使用 agent 路径字符串，否则使用 `thread:<id>`。
        let key = agent_metadata
            .agent_path
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("thread:{thread_id}"));
        // 记录昵称占用。
        if let Some(agent_nickname) = agent_metadata.agent_nickname.clone() {
            active_agents.used_agent_nicknames.insert(agent_nickname);
        }
        // 更新线程路径表；若该线程此前路径不同，移除旧路径树条目。
        if let Some(previous_agent) = active_agents
            .thread_paths
            .insert(thread_id, RegisteredAgent::new(key.clone()))
            && previous_agent.path != key
        {
            active_agents
                .agent_tree
                .remove(previous_agent.path.as_str());
        }
        // 更新 agent 树；若该路径此前对应不同线程，移除旧线程的路径登记。
        if let Some(previous_metadata) = active_agents.agent_tree.insert(key, agent_metadata)
            && let Some(previous_thread_id) = previous_metadata.agent_id
            && previous_thread_id != thread_id
        {
            active_agents.thread_paths.remove(&previous_thread_id);
        }
    }

    /// 预留一个 agent 昵称。
    ///
    /// 规则：
    /// - 若提供了偏好昵称，直接使用；
    /// - 否则在候选名中按“重置计数”格式化后过滤掉已占用者，随机选一个；
    /// - 若全部被占用，则清空已占用集合、重置计数 +1，记录一个指标事件，
    ///   然后从候选名中随机选一个并附加序数后缀。
    /// 最后将该昵称标记为已占用并返回。
    fn reserve_agent_nickname(&self, names: &[&str], preferred: Option<&str>) -> Option<String> {
        let mut active_agents = self
            .active_agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let agent_nickname = if let Some(preferred) = preferred {
            preferred.to_string()
        } else {
            if names.is_empty() {
                return None;
            }
            // 生成候选昵称并过滤已占用的。
            let available_names: Vec<String> = names
                .iter()
                .map(|name| format_agent_nickname(name, active_agents.nickname_reset_count))
                .filter(|name| !active_agents.used_agent_nicknames.contains(name))
                .collect();
            if let Some(name) = available_names.choose(&mut rand::rng()) {
                name.clone()
            } else {
                // 候选名已耗尽：重置昵称池与计数，记录指标，再随机选一个加序数后缀。
                active_agents.used_agent_nicknames.clear();
                active_agents.nickname_reset_count += 1;
                if let Some(metrics) = codex_otel::global() {
                    let _ = metrics.counter(
                        "codex.multi_agent.nickname_pool_reset",
                        /*inc*/ 1,
                        &[],
                    );
                }
                format_agent_nickname(
                    names.choose(&mut rand::rng())?,
                    active_agents.nickname_reset_count,
                )
            }
        };
        // 标记昵称已占用。
        active_agents
            .used_agent_nicknames
            .insert(agent_nickname.clone());
        Some(agent_nickname)
    }

    /// 预留一个 agent 路径。
    ///
    /// 若路径已存在（被占用），返回 `UnsupportedOperation`（附 `DuplicatePath` 上下文）；
    /// 否则在 agent 树中插入一个占位元数据（仅含路径，尚无线程 ID）。
    fn reserve_agent_path(&self, agent_path: &AgentPath) -> Result<()> {
        let mut active_agents = self
            .active_agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match active_agents.agent_tree.entry(agent_path.to_string()) {
            // 已占用：路径重复，报错。
            Entry::Occupied(_) => Err(CodexErr::UnsupportedOperation(format!(
                "agent path `{agent_path}` already exists"
            ))
            .with_agent_context(AgentErrorContext::DuplicatePath)),
            // 空闲：插入占位元数据。
            Entry::Vacant(entry) => {
                entry.insert(AgentMetadata {
                    agent_path: Some(agent_path.clone()),
                    ..Default::default()
                });
                Ok(())
            }
        }
    }

    /// 释放一个仅被预留、尚未绑定线程 ID 的路径（用于回滚）。
    fn release_reserved_agent_path(&self, agent_path: &AgentPath) {
        let mut active_agents = self
            .active_agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if active_agents
            .agent_tree
            .get(agent_path.as_str())
            .is_some_and(|metadata| metadata.agent_id.is_none())
        {
            active_agents.agent_tree.remove(agent_path.as_str());
        }
    }

    /// 尝试原子递增已派生的线程数；若已达上限则返回 false。
    ///
    /// 使用 CAS 循环保证并发安全。
    fn try_increment_spawned(&self, max_threads: usize) -> bool {
        let mut current = self.total_count.load(Ordering::Acquire);
        loop {
            if current >= max_threads {
                return false;
            }
            match self.total_count.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(updated) => current = updated,
            }
        }
    }
}

/// 一次派生的预留（持有注册表引用与预留的昵称/路径）。
///
/// 若未 `commit` 而被 Drop，将回滚：释放预留路径并递减总数。
pub(crate) struct SpawnReservation {
    state: Arc<AgentRegistry>,
    /// 是否为活动预留（commit 后置 false）。
    active: bool,
    /// 已预留的昵称。
    reserved_agent_nickname: Option<String>,
    /// 已预留的路径。
    reserved_agent_path: Option<AgentPath>,
}

impl SpawnReservation {
    /// 预留带偏好的 agent 昵称；无可用昵称时返回 `NicknameUnavailable` 错误。
    pub(crate) fn reserve_agent_nickname_with_preference(
        &mut self,
        names: &[&str],
        preferred: Option<&str>,
    ) -> Result<String> {
        let agent_nickname = self
            .state
            .reserve_agent_nickname(names, preferred)
            .ok_or_else(|| {
                CodexErr::UnsupportedOperation("no available agent nicknames".to_string())
                    .with_agent_context(AgentErrorContext::NicknameUnavailable)
            })?;
        self.reserved_agent_nickname = Some(agent_nickname.clone());
        Ok(agent_nickname)
    }

    /// 预留 agent 路径，并记录到预留中以便失败回滚。
    pub(crate) fn reserve_agent_path(&mut self, agent_path: &AgentPath) -> Result<()> {
        self.state.reserve_agent_path(agent_path)?;
        self.reserved_agent_path = Some(agent_path.clone());
        Ok(())
    }

    /// 提交预留：清空预留记录、登记已派生线程、标记为不活动（Drop 不再回滚）。
    pub(crate) fn commit(mut self, agent_metadata: AgentMetadata) {
        self.reserved_agent_nickname = None;
        self.reserved_agent_path = None;
        self.state.register_spawned_thread(agent_metadata);
        self.active = false;
    }
}

impl Drop for SpawnReservation {
    fn drop(&mut self) {
        // 若仍未提交，则回滚：释放预留路径并递减总数。
        if self.active {
            if let Some(agent_path) = self.reserved_agent_path.take() {
                self.state.release_reserved_agent_path(&agent_path);
            }
            self.state.total_count.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

#[cfg(test)]
#[path = "registry_tests.rs"]                         // 测试模块位于同目录的 registry_tests.rs
mod tests;