//! Shared Guardian evidence and worker projection. Only trusted hosts may transport these
//! root messages and select a worker path. Never insert them into the worker's conversation.
//!
//! 共享的 Guardian 证据与 worker 投影。只有受信任的宿主才能传输这些根消息并选择 worker 路径。
//! 绝不要将它们插入到 worker 的对话中。

use std::collections::hash_map::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::Arc;

use super::root_handoff::RootHandoff;
use super::root_handoff::handoff_boundaries;
use super::root_handoff::handoffs;
use crate::codex_thread::CodexThread;
use crate::codex_thread::GuardianAuthorizationVersion;
use crate::codex_thread::GuardianRootSnapshot;
use crate::context::GuardianReviewEvidence;
use crate::context_manager::ContextManager;
use codex_guardian_context::ContextBudgeting;
use codex_guardian_context::PreparedRootCandidates;
use codex_guardian_context::RootConversationInput;
use codex_protocol::AgentPath;
use codex_protocol::SessionId;
use codex_protocol::ThreadId;
use codex_protocol::error::CodexErr;
use codex_protocol::error::Result as CodexResult;
use serde::Deserialize;
use serde::Serialize;

/// Root evidence reconciled for both budgeting policies, before worker-specific selection.
/// 为两种预算策略协调好的根证据，在针对具体 worker 进行选择之前。
#[derive(Clone, Serialize, Deserialize)]
pub struct GuardianRootEvidence {
    /// Runtime-local change sequence at capture start. Refresh on a higher sequence.
    /// 捕获开始时的运行时本地变更序列号。出现更高序列号时应刷新。
    pub sequence: u64,
    pub root_thread_id: ThreadId,
    #[serde(flatten)]
    /// 根捕获内容（序列化时展开）。
    capture: Arc<RootCapture>,
    /// 弹性预算策略下准备好的根候选。
    elastic: Arc<PreparedRootCandidates>,
}

/// 根捕获：记录捕获时刻的根线程状态快照。
#[derive(Clone, Serialize, Deserialize)]
struct RootCapture {
    /// 历史重置版本号。
    history_reset_version: u64,
    #[serde(flatten)]
    /// 授权版本信息（序列化时展开）。
    authorization_version: GuardianAuthorizationVersion,
    /// 根审查修订号。
    root_review_revision: u64,
    /// 受信任的 skill 路径列表。
    trusted_skill_paths: Vec<String>,
    /// 固定预算策略下准备好的根候选。
    fixed: PreparedRootCandidates,
    /// 捕获时收集到的根交接（handoff）列表。
    handoffs: Arc<[RootHandoff]>,
}

impl std::fmt::Debug for GuardianRootEvidence {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 仅输出关键字段，其余字段不展开（finish_non_exhaustive）。
        formatter
            .debug_struct("GuardianRootEvidence")
            .field("root_thread_id", &self.root_thread_id)
            .field("sequence", &self.sequence)
            .finish_non_exhaustive()
    }
}

impl GuardianRootEvidence {
    /// The host must verify the source and resolve the worker's path from session membership.
    /// 宿主必须校验来源，并从会话成员关系中解析出 worker 的路径。
    pub fn project(&self, worker_path: &AgentPath) -> CodexResult<GuardianRootSnapshot> {
        // 根路径不能作为 worker 路径，否则报无效请求错误。
        if worker_path.is_root() {
            return Err(CodexErr::InvalidRequest(
                "Guardian root evidence requires a non-root worker path".into(),
            ));
        }
        // 克隆弹性候选的 Arc，延迟到投影闭包中按需克隆使用。
        let elastic = Arc::clone(&self.elastic);
        Ok(self.capture.as_ref().clone().project(
            self.root_thread_id,
            Some(worker_path),
            move || elastic.as_ref().clone(),
        ))
    }
}

impl CodexThread {
    /// Captures shared root evidence once. As in native review, turn-matched skills
    /// are read after freezing history. Subscribe before capture to observe concurrent changes.
    /// 一次性捕获共享的根证据。与原生审查一致，与轮次匹配的 skill 在冻结历史之后读取。
    /// 应在捕获之前订阅，以便观察到并发变更。
    pub async fn capture_guardian_root_evidence(&self) -> CodexResult<GuardianRootEvidence> {
        let root_thread_id = self.session.thread_id();
        // 只能在根线程上捕获证据；若 session_id 与 thread_id 不一致则报错。
        if self.session.session_id() != SessionId::from(root_thread_id) {
            return Err(CodexErr::InvalidRequest(
                "Guardian root evidence must be captured on the root thread".into(),
            ));
        }
        // 获取或初始化 Guardian 审查证据扩展数据。
        let evidence = self
            .thread_extension_data()
            .get_or_init(GuardianReviewEvidence::default);
        // 记录当前变更序列号，用于后续判断证据是否过期。
        let sequence = evidence.changes.sequence();
        // 捕获根状态（是否包含 handoff 取决于 GuardianRootHandoffContext 特性开关）。
        let (mut capture, history) = self
            .capture_root(
                &evidence,
                self.enabled(codex_features::Feature::GuardianRootHandoffContext),
            )
            .await;
        // 写入根运行时 ID（agent 树 ID 的字节表示）。
        capture.authorization_version.root_runtime_id = Some(self.agent_tree_id().into_bytes());
        Ok(GuardianRootEvidence {
            sequence,
            root_thread_id,
            capture: capture.into(),
            // 以弹性预算策略准备根候选。
            elastic: history
                .guardian_root_candidates(ContextBudgeting::Elastic)
                .into(),
        })
    }

    /// 生成供本地使用的 Guardian 根快照。
    pub(super) async fn local_guardian_snapshot(
        &self,
        worker_path: Option<&AgentPath>,
    ) -> GuardianRootSnapshot {
        let evidence = self
            .thread_extension_data()
            .get_or_init(GuardianReviewEvidence::default);
        // 当指定了 worker 路径时才包含 handoff。
        let (capture, history) = self.capture_root(&evidence, worker_path.is_some()).await;
        capture.project(self.session.thread_id(), worker_path, move || {
            history.guardian_root_candidates(ContextBudgeting::Elastic)
        })
    }

    /// 捕获根状态，返回 RootCapture 与克隆的上下文历史管理器。
    async fn capture_root(
        &self,
        evidence: &GuardianReviewEvidence,
        include_handoffs: bool,
    ) -> (RootCapture, ContextManager) {
        // 克隆历史，避免后续并发修改影响快照一致性。
        let history = self.session.clone_history().await;
        // 需要时从已注释的历史条目中提取 handoff（依赖多代理工具命名空间配置）。
        let handoffs = if include_handoffs {
            handoffs(
                history.annotated_items(),
                self.config().await.multi_agent_v2.tool_namespace.as_deref(),
            )
        } else {
            Vec::new()
        };
        // 以固定预算策略准备根候选。
        let fixed = history.guardian_root_candidates(ContextBudgeting::Fixed);
        // 取最新用户轮次对应的受信任 skill 路径（若存在）。
        let trusted_skill_paths = fixed
            .latest_user_turn_id
            .as_deref()
            .map(|turn_id| evidence.trusted_skill_paths(turn_id))
            .unwrap_or_default();
        // 生成对话历史快照，并据此计算授权版本与审查修订号。
        let snapshot = history.conversation_history_snapshot();
        let capture = RootCapture {
            history_reset_version: history.reset_version,
            authorization_version: evidence.authorization_version(snapshot.as_ref()),
            root_review_revision: snapshot.guardian_review_context_revision(),
            trusted_skill_paths,
            fixed,
            handoffs: handoffs.into(),
        };
        (capture, history)
    }
}

impl RootCapture {
    /// 将根捕获投影为面向指定 worker 的 Guardian 根快照。
    fn project(
        self,
        root_thread_id: ThreadId,
        worker_path: Option<&AgentPath>,
        elastic: impl Fn() -> PreparedRootCandidates + Send + Sync + 'static,
    ) -> GuardianRootSnapshot {
        // 根据 worker 路径计算 handoff 边界；无 worker 路径时为空。
        let boundaries = worker_path
            .map(|path| handoff_boundaries(&self.handoffs, path))
            .unwrap_or_default();
        // 构造根对话输入候选，并按固定预算策略进行准备。
        let request_candidates = RootConversationInput::new(self.fixed, boundaries, elastic);
        let prepared = request_candidates.prepare(ContextBudgeting::Fixed);
        let mut authorization_version = self.authorization_version;
        let mut review_context_revision = self.root_review_revision;
        // 若缺少根指令，则标记保留上下文不完整，使授权失效。
        if prepared.missing_root_instructions {
            authorization_version.retained_context_complete = false;
        }
        // 若选中了某个 handoff，则将其纳入审查上下文的修订号计算。
        if let Some(selected) = &prepared.handoff_selection {
            let mut revision = DefaultHasher::new();
            review_context_revision.hash(&mut revision);
            selected.hash(&mut revision);
            review_context_revision = revision.finish();
        }
        GuardianRootSnapshot {
            root_thread_id,
            history_reset_version: self.history_reset_version,
            authorization_version,
            review_context_revision,
            messages: prepared.messages,
            trusted_skill_paths: self.trusted_skill_paths,
            request_candidates: Some(request_candidates),
        }
    }
}