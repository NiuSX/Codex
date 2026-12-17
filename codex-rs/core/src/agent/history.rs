//! 加载已存储的 agent 上下文，并准备子代理在 fork 时继承的历史。

use crate::agent::control::LocalAgentRuntime;          // 本地 agent 运行时
use crate::agent::types::SpawnAgentOptions;            // 派生（spawn）agent 的选项
use crate::compact_remote_v2::retained_client_items;   // 获取可保留的客户端项（retained items）
use crate::config::Config;                             // 配置
use crate::context::BaseInstructionsFragment;          // 基础指令片段
use crate::context::ContextualUserFragment;            // 上下文用户片段 trait
use crate::context::CurrentTimeReminder;               // 当前时间提醒片段
use crate::context::CurrentTimeUnavailable;            // 当前时间不可用片段
use crate::context::DeveloperInstructions;             // 开发者指令片段
use crate::context::GuardianApprovedAction;            // Guardian 已批准操作片段
use crate::context::ManagedDeveloperInstructions;      // 托管开发者指令片段
use crate::context::ModelInstructions;                 // 模型指令片段
use crate::context::MultiAgentModeInstructions;        // 多 agent 模式指令片段
use crate::context::MultiAgentRoleInstructions;        // 多 agent 角色指令片段
use crate::context::MultiAgentUsageHint;               // 多 agent 用量提示片段
use crate::context::world_state::IncrementalToolsUpdate; // 增量工具更新
use crate::context::world_state::PersistentModeState;  // 持久模式状态
use crate::session::multi_agents::resolve_usage_hints; // 解析多 agent 用量提示
use crate::tasks::InterruptedTurnHistoryMarker;        // 中断回合历史标记
use crate::thread_manager::ForkSnapshot;               // fork 快照
use crate::thread_manager::ThreadManagerState;         // 线程管理器状态
use crate::thread_manager::fork_history_from_snapshot; // 从快照生成 fork 历史
use codex_context_fragments::set_annotated_content;    // 设置带标注的内容
use codex_context_fragments::to_annotated_content;     // 转换为带标注的内容
use codex_history::CodexHarnessMetadata;               // Codex harness 元数据
use codex_history::InitialHistory;                     // 初始历史
use codex_history::ResponseItemEnvelope;               // 响应项信封（含元数据）
use codex_history::RolloutItem;                        // rollout 项
use codex_prompts::ResolvedModelMessages;              // 已解析的模型消息
use codex_protocol::SessionId;                         // 会话 ID
use codex_protocol::ThreadId;                          // 线程 ID
use codex_protocol::error::CodexErr;                   // Core 统一错误
use codex_protocol::error::Result as CodexResult;      // 结果别名
use codex_protocol::models::ContentItem;               // 内容项
use codex_protocol::models::MessagePhase;              // 消息阶段
use codex_protocol::models::ResponseItem;              // 响应项
use codex_protocol::protocol::EventMsg;                // 事件消息
use codex_protocol::protocol::MultiAgentVersion;       // 多 agent 版本
use codex_protocol::protocol::SessionSource;           // 会话来源
use codex_protocol::protocol::SubAgentSource;          // 子代理来源
use codex_protocol::protocol::ThreadHistoryMode;       // 线程历史模式
use codex_thread_store::LoadThreadHistoryParams;       // 加载线程历史的参数
use std::sync::Arc;                                    // 原子引用计数

/// 清洗一个 fork 时复制的 rollout 项。
///
/// 参数：
/// - `item`：待处理的 rollout 项；
/// - `version`：多 agent 版本；
/// - `preserve_context_baselines`：是否保留上下文基线（TurnContext / WorldState）；
/// - `preserve_fork_prefix`：是否保留 fork 前缀（V2 且允许时）；
/// - `history_mode`：父线程历史模式（Paginated 时需过滤部分事件）；
/// - `retain_response`：对响应项信封的进一步保留判定（返回 true 表示保留）。
///
/// 返回：该项是否应保留。
fn sanitize_forked_rollout_item(
    item: &mut RolloutItem,
    version: MultiAgentVersion,
    preserve_context_baselines: bool,
    preserve_fork_prefix: bool,
    history_mode: ThreadHistoryMode,
    mut retain_response: impl FnMut(&mut ResponseItemEnvelope) -> bool,
) -> bool {
    // 首先做粗筛：
    // - 若 preserve_fork_prefix 且该项为 ResponseItem，或
    // - keep_forked_rollout_item 判定应保留，
    // 才继续；否则丢弃。
    // 并且，Paginated 历史模式下要过滤 ItemCompleted / TokenCount /
    // ThreadGoalUpdated / ThreadSettingsApplied 这些事件（非结构性、展示类记录）。
    if !((preserve_fork_prefix && matches!(item, RolloutItem::ResponseItem(_)))
        || keep_forked_rollout_item(item, preserve_context_baselines))
        || history_mode == ThreadHistoryMode::Paginated
            && matches!(
                item,
                RolloutItem::EventMsg {
                    event: EventMsg::ItemCompleted(_)
                        | EventMsg::TokenCount(_)
                        | EventMsg::ThreadGoalUpdated(_)
                        | EventMsg::ThreadSettingsApplied(_),
                    ..
                }
            )
    {
        return false;
    }
    // 对响应项信封的保留闭包：处理子代理保留标记与元数据。
    let mut retain_envelope = |envelope: &mut ResponseItemEnvelope| {
        let child_retention = envelope.child_retention();
        // 显式标记不保留：丢弃。
        if child_retention == Some(false) {
            return false;
        }
        let explicitly_retained = child_retention == Some(true);
        // 在以下任一情形下，将信封标记为“继承的用户消息”：
        // - 保留 fork 前缀；
        // - 显式保留；
        // - V2 且为 user/assistant 消息。
        if preserve_fork_prefix
            || explicitly_retained
            || (version == MultiAgentVersion::V2
                && matches!(&envelope.item, ResponseItem::Message { role, .. } if role == "user" || role == "assistant"))
        {
            envelope
                .metadata
                .get_or_insert_default()
                .inherited_user_message = true;
        }
        // 清理元数据中与发送者相关、以及非 user 消息的 user_input_order。
        if let Some(metadata) = &mut envelope.metadata
            && (metadata.sender_user_messages.take().is_some()
                || !matches!(&envelope.item, ResponseItem::Message { role, .. } if role == "user"))
        {
            metadata.user_input_order = None;
        }
        // 最终保留判定：保留前缀 / 显式保留 / 由调用方闭包决定。
        preserve_fork_prefix || explicitly_retained || retain_response(envelope)
    };
    // 按 rollout 项种类分别处理。
    match item {
        // 响应项：走信封保留闭包。
        RolloutItem::ResponseItem(envelope) => retain_envelope(envelope),
        // 压缩项：清理用量记录、修订元数据、Guardian 历史，并处理替换历史。
        RolloutItem::Compacted(compacted) => {
            compacted.latest_token_usage_record = None;
            if let Some(metadata) = &mut compacted.resume_metadata {
                metadata.multi_agent_version = Some(version);
                metadata.turn_attribution = None;
                if !preserve_context_baselines {
                    metadata.previous_turn_settings = None;
                }
            }
            compacted.guardian_history = None;
            // V2 时重置保留上下文（RetainedContext::default）。
            compacted.retained_context =
                (version == MultiAgentVersion::V2).then(codex_history::RetainedContext::default);
            if let Some(history) = &mut compacted.replacement_history {
                // 对替换历史逐项应用信封保留闭包。
                history.retain_mut(&mut retain_envelope);
            }
            true
        }
        // 世界状态：V2 或保留前缀时，移除多 agent 用量提示后保留。
        RolloutItem::WorldState(world_state)
            if version == MultiAgentVersion::V2 || preserve_fork_prefix =>
        {
            world_state.state.remove("multi_agent_usage_hint");
            true
        }
        // 其他项：保留。
        _ => true,
    }
}

/// 将祖先前缀投影（project）为 agent 上下文，而不修改被引用的源历史。
///
/// 参数：
/// - `items`：rollout 项列表；
/// - `prefix_len`：前缀长度（超出则截断到列表长度）；
/// - `version`：多 agent 版本。
///
/// 返回：保留的前缀长度（去除被清洗掉的项目后）。
pub(crate) fn sanitize_agent_fork_prefix(
    items: &mut Vec<RolloutItem>,
    prefix_len: usize,
    version: MultiAgentVersion,
) -> usize {
    // 将前缀长度限制在列表范围内。
    let prefix_len = prefix_len.min(items.len());
    // 在前缀范围内提取（移除）需丢弃的项，并统计移除数量。
    let removed = items
        .extract_if(..prefix_len, |item| {
            !sanitize_forked_rollout_item(
                item,
                version,
                /*preserve_context_baselines*/ true,
                /*preserve_fork_prefix*/ true,
                ThreadHistoryMode::Paginated,
                |_| true,
            )
        })
        .count();
    // 返回实际保留的前缀长度。
    prefix_len - removed
}

/// 在读取被引用的 agent fork 时，投影不可变的祖先范围（range）。
///
/// 校验并确定“子边界（child boundary）”，然后对其之前的前缀做清洗。
pub(crate) fn sanitize_referenced_agent_fork(
    thread_id: ThreadId,
    history: &mut Arc<Vec<RolloutItem>>,
    version: MultiAgentVersion,
) -> CodexResult<()> {
    // 首项必须是 SessionMeta 且带有 history_base；否则无需处理。
    let Some(RolloutItem::SessionMeta(meta)) = history.first() else {
        return Ok(());
    };
    let Some(history_base) = meta.meta.history_base else {
        return Ok(());
    };
    // 以下情形不做处理：
    // - meta.id 与 thread_id 不符；
    // - 不是 fork 来源；
    // - 已有 subagent_history_start_ordinal（说明已有子边界）；
    // - session_id 与 thread_id 相同（根会话）。
    if meta.meta.id != thread_id
        || meta.meta.forked_from_id.is_none()
        || meta.meta.subagent_history_start_ordinal.is_some()
        || meta.meta.session_id == SessionId::from(thread_id)
    {
        return Ok(());
    }
    // 定位“子边界”：
    // 1. 找到第一条 ThreadSettingsApplied 事件（其 thread_id 为本线程）；
    // 2. 或找到一条子代理拥有的压缩检查点（其动态工具快照的 thread_id 为本线程）；
    // 3. 若上述都找不到，但物理基线的结束序号落在逻辑父前缀内（例如回退截断了子启动事件），
    //    则取整个历史长度作为边界（全部为继承上下文）。
    let boundary = history
        .iter()
        .position(|item| match item {
            RolloutItem::EventMsg {
                event: EventMsg::ThreadSettingsApplied(event),
                ..
            } => event.thread_id == Some(thread_id),
            // 有界上下文扫描可能从子代理拥有的压缩开始，省略原始启动事件；
            // 其目录快照标识其所有者。
            RolloutItem::Compacted(checkpoint) => checkpoint
                .resume_metadata
                .as_ref()
                .and_then(|metadata| metadata.dynamic_tools.as_ref())
                .is_some_and(|snapshot| snapshot.thread_id == thread_id),
            _ => false,
        })
        .or_else(|| {
            // 回退可能在子启动事件之前截断。若物理基线结束于逻辑父前缀内，
            // 则所有存活上下文都是继承的。
            meta.meta
                .forked_from_ordinal_exclusive
                .filter(|cutoff| history_base.end_ordinal_exclusive <= *cutoff)
                .map(|_| history.len())
        })
        .ok_or_else(|| {
            CodexErr::InvalidRequest(
                "referenced agent fork history is missing its child boundary".to_string(),
            )
        })?;
    // 对边界之前的前缀做清洗（原地修改 Arc 内容）。
    sanitize_agent_fork_prefix(Arc::make_mut(history), boundary, version);
    Ok(())
}

impl LocalAgentRuntime {
    /// 为新子代理（fresh child）获取需要保留的项。
    ///
    /// 仅当初始历史为 `New` 且存在父线程时，从父会话历史中提取
    /// “子代理保留（child_retention == true）”的客户端项，并重建其元数据
    /// （保留与重放所需字段，标记为继承的用户消息，清除检查点类字段）。
    pub(crate) async fn retained_items_for_fresh_child(
        &self,
        initial_history: &InitialHistory,
        session_source: &SessionSource,
    ) -> Vec<ResponseItemEnvelope> {
        // 完整历史 fork 已经携带其保留项；这里只处理 New + 有父线程的情形。
        let (InitialHistory::New, Some(parent_thread_id)) =
            (initial_history, session_source.parent_thread_id())
        else {
            return Vec::new();
        };
        let Ok(manager) = self.upgrade() else {
            return Vec::new();
        };
        let Ok(parent) = manager.get_thread(parent_thread_id).await else {
            return Vec::new();
        };
        let history = parent.session.clone_history().await;
        // 从父历史中提取子代理保留项（child_retention == Some(true)）。
        let mut items: Vec<_> = retained_client_items(
            history.annotated_items(),
            &history.file_audio_durations,
            |item| item.child_retention() == Some(true),
            /*window_features*/ None,
        )
        .into_values()
        .collect();
        for item in &mut items {
            let parent_metadata = item.metadata.take().unwrap_or_default();
            // 保留用于保留与重放的元数据；检查点类字段属于子代理，需清空。
            item.metadata = Some(CodexHarnessMetadata {
                retain_across_windows: parent_metadata.retain_across_windows,
                retain_in_children: parent_metadata.retain_in_children,
                retained_source: parent_metadata.retained_source,
                history_truncation_token_limit: parent_metadata.history_truncation_token_limit,
                image_replay_sources: parent_metadata.image_replay_sources,
                inherited_user_message: true,
                ..Default::default()
            });
        }
        items
    }
}

/// 判断一个 rollout 项是否应被 fork 保留（粗筛规则）。
///
/// 规则：
/// - 响应项：显式子保留为 true 则保留；否则按消息角色/阶段等判断；
/// - AdditionalTools / 无 call_id 的 FunctionCallOutput / ConfigurationUpdate 保留；
/// - AgentMessage、Reasoning、Shell/Function/Custom 调用与输出、WebSearch、
///   图像生成、压缩类等一律不保留；
/// - 实时项、代理间通信、保留上下文、安全风险分不保留；
/// - TurnContext / WorldState 仅在 preserve_context_baselines 时保留；
/// - TokenUsageRecord 不保留（子线程继承模型上下文而非父的累计用量）；
/// - DynamicToolsUpdated / Compacted / EventMsg / SessionMeta 保留。
fn keep_forked_rollout_item(item: &RolloutItem, preserve_context_baselines: bool) -> bool {
    match item {
        // 显式子保留的响应项一律保留。
        RolloutItem::ResponseItem(envelope) if envelope.child_retention() == Some(true) => true,
        // 其余响应项按内容判断。
        RolloutItem::ResponseItem(envelope) => match &envelope.item {
            ResponseItem::Message { role, phase, .. } => match role.as_str() {
                "system" | "developer" | "user" => true,
                "assistant" => matches!(
                    phase,
                    Some(MessagePhase::PartialAnswer | MessagePhase::FinalAnswer)
                ),
                _ => false,
            },
            ResponseItem::AdditionalTools { .. }
            | ResponseItem::FunctionCallOutput { call_id: None, .. }
            | ResponseItem::ConfigurationUpdate { .. } => true,
            ResponseItem::AgentMessage { .. }
            | ResponseItem::Reasoning { .. }
            | ResponseItem::LocalShellCall { .. }
            | ResponseItem::FunctionCall { .. }
            | ResponseItem::ToolSearchCall { .. }
            | ResponseItem::FunctionCallOutput {
                call_id: Some(_), ..
            }
            | ResponseItem::CustomToolCall { .. }
            | ResponseItem::CustomToolCallOutput { .. }
            | ResponseItem::ToolSearchOutput { .. }
            | ResponseItem::WebSearchCall { .. }
            | ResponseItem::ImageGenerationCall { .. }
            | ResponseItem::Compaction { .. }
            | ResponseItem::CompactionTrigger { .. }
            | ResponseItem::ContextCompaction { .. }
            | ResponseItem::Other => false,
        },
        RolloutItem::RealtimeItem(_)
        | RolloutItem::InterAgentCommunication(_)
        | RolloutItem::InterAgentCommunicationMetadata { .. }
        | RolloutItem::RetainedContext(_)
        | RolloutItem::SecurityRiskScore(_) => false,
        // 完整历史 fork 保留缓存的提示前缀，并可从父的持久基线继续 diff，
        // 除非旧式压缩要求重建。
        RolloutItem::TurnContext(_) | RolloutItem::WorldState(_) => preserve_context_baselines,
        // 子线程继承模型上下文，而非父的累计用量状态。
        RolloutItem::TokenUsageRecord(_) => false,
        RolloutItem::DynamicToolsUpdated { .. }
        | RolloutItem::Compacted(_)
        | RolloutItem::EventMsg { .. }
        | RolloutItem::SessionMeta(_) => true,
    }
}

/// 处理 fork 后开发者消息的保留：过滤掉不应继承的片段。
///
/// 规则：
/// - 非 developer 消息：原样保留；
/// - 无法转换为带标注内容：丢弃；
/// - 保留 BaseInstructions 片段（留给后续上下文基线检查）；
/// - 丢弃 GuardianApprovedAction / MultiAgentRoleInstructions / MultiAgentUsageHint 片段；
/// - 丢弃匹配 MultiAgentRoleInstructions、Guardian 拒绝前缀、MultiAgentModeInstructions、
///   CurrentTimeReminder / CurrentTimeUnavailable、以及用量提示文本的 InputText；
/// - 若最终内容为空，则丢弃该消息。
fn retain_forked_developer_message(item: &mut ResponseItem, usage_hint_texts: &[String]) -> bool {
    if !matches!(item, ResponseItem::Message { role, .. } if role == "developer") {
        return true;
    }

    let Some(mut content) = to_annotated_content(item) else {
        return false;
    };
    content.retain(|content_item| {
        // 将基础指令留给后续的上下文基线保留检查。
        if content_item.kind().as_str() == BaseInstructionsFragment::KIND {
            return true;
        }
        // 持久化的角色提示可能早于当前捆绑文案且缺少标记。
        if matches!(
            content_item.kind().as_str(),
            GuardianApprovedAction::KIND
                | MultiAgentRoleInstructions::KIND
                | MultiAgentUsageHint::KIND
        ) {
            return false;
        }
        let ContentItem::InputText { text } = content_item.content() else {
            return true;
        };

        // 过滤各类不应继承的文本。
        !(MultiAgentRoleInstructions::matches_text(text)
            || text
                .starts_with(crate::guardian::AUTO_REVIEW_DENIED_ACTION_APPROVAL_DEVELOPER_PREFIX)
            || MultiAgentModeInstructions::matches_text(text)
            || CurrentTimeReminder::matches_text(text)
            || CurrentTimeUnavailable::matches_text(text)
            || usage_hint_texts
                .iter()
                .any(|usage_hint_text| usage_hint_text == text))
    });
    // 内容为空则丢弃该消息。
    !content.is_empty() && set_annotated_content(item, content).is_some()
}

/// 加载某线程的模型上下文（按历史模式分派）。
pub(super) async fn load_agent_model_context(
    state: &ThreadManagerState,
    thread_id: ThreadId,
    history_mode: ThreadHistoryMode,
) -> CodexResult<codex_thread_store::StoredModelContext> {
    let params = LoadThreadHistoryParams {
        thread_id,
        include_archived: true,
    };
    match history_mode {
        // 旧式历史：加载旧式模型上下文。
        ThreadHistoryMode::Legacy => state.load_legacy_model_context(params).await,
        // 分页历史：加载最新模型上下文。
        ThreadHistoryMode::Paginated => state.load_latest_model_context(params).await,
    }
}

/// 准备复制过来的历史，把启动设置与时序留给调用方处理。
///
/// 关键步骤：
/// 1. 校验 fork 必需的参数（父派生调用 ID、fork 模式、线程派生的会话来源）；
/// 2. 取父线程；按多 agent 版本决定是否准备“子代理开发者指令”与“父开发者指令”；
/// 3. 读取父历史模式，物化并刷新父 rollout（因为记录是异步排队的）；
/// 4. 加载父模型上下文作为待 fork 的 rollout 项；
/// 5. V2 时解析父的用量提示文本（用于后续过滤）；
/// 6. 判断是否保留上下文基线（基于最后一个压缩检查点是否有 replacement_history）；
/// 7. 若保留 fork 前缀，则先经 `fork_history_from_snapshot` 处理（中断回合标记被禁用）；
/// 8. 构造保留判定闭包，处理 AdditionalTools、AgentMessage、开发者消息替换等；
/// 9. 对全部 rollout 项做清洗（`sanitize_forked_rollout_item`）；
/// 10. 保留前缀时追加“子代理身份”提示；
/// 11. 若父的引用上下文省略了开发者片段且子代理有覆盖指令，则追加开发者指令；
/// 12. 保留基线且为 V2 时，追加子代理用量提示；
/// 13. 返回 `InitialHistory::Forked(项)` 与目标历史模式。
#[tracing::instrument(name = "agent.spawn.prepare_forked_history", skip_all)]
pub(super) async fn prepare_forked_history(
    state: &ThreadManagerState,
    session_source: &SessionSource,
    options: &SpawnAgentOptions,
    config: &Config,
    multi_agent_version: MultiAgentVersion,
) -> CodexResult<(InitialHistory, Option<ThreadHistoryMode>)> {
    // 必须提供父派生调用 ID。
    if options.fork_parent_spawn_call_id.is_none() {
        return Err(CodexErr::Fatal(
            "spawn_agent fork requires a parent spawn call id".to_string(),
        ));
    }
    // 必须提供 fork 模式。
    if options.fork_mode.is_none() {
        return Err(CodexErr::Fatal(
            "spawn_agent fork requires a fork mode".to_string(),
        ));
    }
    // 必须为线程派生来源。
    let SessionSource::SubAgent(SubAgentSource::ThreadSpawn {
        parent_thread_id, ..
    }) = session_source
    else {
        return Err(CodexErr::Fatal(
            "spawn_agent fork requires a thread-spawn session source".to_string(),
        ));
    };

    let parent_thread_id = *parent_thread_id;
    let parent_thread = state.get_thread(parent_thread_id).await?;
    // 按版本与配置决定是否准备子代理/父开发者指令。
    let (subagent_developer_instructions, parent_developer_instructions) = match (
        multi_agent_version,
        config
            .multi_agent_v2
            .subagent_developer_instructions
            .as_ref(),
    ) {
        // V2 且（有覆盖指令或指定了角色）：准备两者。
        (MultiAgentVersion::V2, override_instructions)
            if override_instructions.is_some() || session_source.get_agent_role().is_some() =>
        {
            // 取父线程的开发者指令（空字符串视为 None）。
            let parent_developer_instructions = match parent_thread
                .session
                .new_default_turn()
                .await
                .developer_instructions
                .clone()
            {
                Some(instructions) if !instructions.is_empty() => Some(instructions),
                Some(_) | None => None,
            };
            (
                Some(config.developer_instructions.clone().unwrap_or_default()),
                parent_developer_instructions,
            )
        }
        // 其他情况：都不准备。
        (MultiAgentVersion::Disabled | MultiAgentVersion::V1, _) | (MultiAgentVersion::V2, _) => {
            (None, None)
        }
    };
    // 读取父历史模式。
    let parent_history_mode = parent_thread.config_snapshot().await.history_mode;
    // `record_conversation_items` 只异步排队持久化写入；在快照存储历史前先物化并刷新。
    parent_thread.ensure_rollout_materialized().await;
    parent_thread.flush_rollout().await?;

    // 目标历史模式：父为 Paginated 时子也为 Paginated。
    let destination_history_mode = matches!(parent_history_mode, ThreadHistoryMode::Paginated)
        .then_some(ThreadHistoryMode::Paginated);
    // 加载父模型上下文作为待 fork 的 rollout 项。
    let mut forked_rollout_items =
        load_agent_model_context(state, parent_thread_id, parent_history_mode)
            .await?
            .items;

    // V2 时解析父的用量提示文本（用于过滤旧的用量提示）。
    let multi_agent_v2_usage_hint_texts_to_filter: Vec<String> =
        if multi_agent_version == MultiAgentVersion::V2 {
            let parent_config = parent_thread.session.get_config().await;
            let parent_usage_hints = resolve_usage_hints(
                &parent_config.multi_agent_v2,
                ResolvedModelMessages::bundled().multi_agent(),
                !parent_config.update_plan_enabled,
            );
            [parent_usage_hints.root, parent_usage_hints.subagent]
                .into_iter()
                .flatten()
                .map(|instructions| instructions.body().into_text().unwrap_or_default())
                .collect()
        } else {
            Vec::new()
        };
    // 判断是否保留上下文基线：查看最后一个压缩检查点是否有 replacement_history。
    let mut preserve_context_baselines = true;
    for item in forked_rollout_items.iter().rev() {
        let RolloutItem::Compacted(compacted) = item else {
            continue;
        };
        // 旧式检查点（无 replacement_history）会迫使子代理重建上下文，
        // 无论存活父的引用基线如何；较旧的、已被取代的检查点不会。
        if compacted.replacement_history.is_none() {
            preserve_context_baselines = false;
        }
        break;
    }
    let mut replaced_parent_developer_instructions = false;
    // 是否保留 fork 前缀：V2 且配置允许且保留上下文基线。
    let preserve_fork_prefix = multi_agent_version == MultiAgentVersion::V2
        && config.multi_agent_v2.preserve_fork_prefix
        && preserve_context_baselines;
    if preserve_fork_prefix {
        // 经快照处理中断回合（标记被禁用）。
        let InitialHistory::Forked(items) = fork_history_from_snapshot(
            ForkSnapshot::Interrupted,
            InitialHistory::Forked(forked_rollout_items),
            InterruptedTurnHistoryMarker::Disabled,
        ) else {
            unreachable!("a forked snapshot remains forked");
        };
        forked_rollout_items = items;
    }
    // 构造保留判定闭包：处理单个响应项（含开发者指令替换）。
    let retain_forked_item = |envelope: &mut ResponseItemEnvelope, replaced: &mut bool| {
        let response_item = &mut envelope.item;
        // 工具声明及其比较基线必须一起保留或重建；对独立项与压缩替换历史都适用。
        if matches!(response_item, ResponseItem::AdditionalTools { .. }) {
            return preserve_context_baselines;
        }
        // AgentMessage 一律丢弃。
        if matches!(response_item, ResponseItem::AgentMessage { .. }) {
            return false;
        }
        // 开发者消息过滤。
        if !retain_forked_developer_message(
            response_item,
            &multi_agent_v2_usage_hint_texts_to_filter,
        ) {
            return false;
        }

        // 开发者消息的进一步处理（替换父开发者指令）。
        if matches!(response_item, ResponseItem::Message { role, .. } if role == "developer") {
            let Some(mut content) = to_annotated_content(response_item) else {
                return false;
            };
            content.retain_mut(|content_item| {
                // 基础指令与增量工具更新：仅在保留基线时保留。
                if matches!(
                    content_item.kind().as_str(),
                    BaseInstructionsFragment::KIND | IncrementalToolsUpdate::KIND
                ) {
                    return preserve_context_baselines;
                }
                let ContentItem::InputText { text } = content_item.content_mut() else {
                    return true;
                };
                // 托管开发者指令 / 模型指令 / 持久模式状态：
                // 若子代理将重建初始上下文，则丢弃继承的指令（启动时会重新添加一次）。
                if ManagedDeveloperInstructions::matches_text(text)
                    || ModelInstructions::matches_text(text)
                    || PersistentModeState::matches_text(text)
                {
                    return preserve_context_baselines;
                }
                // 仅在同时具备父与子开发者指令时进行替换。
                let (Some(parent_developer_instructions), Some(subagent_developer_instructions)) = (
                    parent_developer_instructions.as_ref(),
                    subagent_developer_instructions.as_ref(),
                ) else {
                    return true;
                };
                // TODO(anp)：在 rollout 中更好地追踪消息片段的来源。
                if !text.contains(parent_developer_instructions) {
                    return true;
                }

                *replaced = true;
                // 保留基线时替换为子指令，否则替换为空串（子代理将重建上下文）。
                let replacement = if preserve_context_baselines {
                    subagent_developer_instructions.as_str()
                } else {
                    ""
                };
                *text = text.replace(parent_developer_instructions, replacement);
                !text.is_empty()
            });
            return !content.is_empty() && set_annotated_content(response_item, content).is_some();
        }

        true
    };
    // 对全部 rollout 项做清洗。
    forked_rollout_items.retain_mut(|item| {
        // 若遇到带 replacement_history 的压缩检查点，之前已替换的开发者指令不再有效。
        if matches!(item, RolloutItem::Compacted(checkpoint) if checkpoint.replacement_history.is_some()) {
            // 该检查点之前的匹配无法在其替换历史中存活。
            replaced_parent_developer_instructions = false;
        }
        sanitize_forked_rollout_item(
            item,
            multi_agent_version,
            preserve_context_baselines,
            preserve_fork_prefix,
            parent_history_mode,
            |response| retain_forked_item(response, &mut replaced_parent_developer_instructions),
        )
    });
    // 保留前缀时，追加“子代理身份”提示。
    if preserve_fork_prefix {
        forked_rollout_items.push(RolloutItem::ResponseItem(
            ContextualUserFragment::into(MultiAgentUsageHint::new(
                "You are now a newly spawned child agent. The preceding conversation is inherited parent context. Follow your own role, identity, and task below; earlier identities, tasks, and action-specific approvals belong to your ancestors. Inherited tool calls are historical records; live tool sessions and process handles are not inherited. Report your result to your parent.",
            )).into(),
        ));
    }
    // 完整 fork 复用父的引用上下文而非重建。若该上下文省略了父的开发者片段，
    // 则追加子代理的覆盖指令，使指令仍恰好一次到达模型。
    if let Some(subagent_developer_instructions) = subagent_developer_instructions.as_ref()
        && preserve_context_baselines
        && !replaced_parent_developer_instructions
        && !subagent_developer_instructions.is_empty()
        && parent_thread
            .session
            .reference_context_item()
            .await
            .is_some()
    {
        let developer_message = ContextualUserFragment::into(DeveloperInstructions::new(
            subagent_developer_instructions,
        ));
        forked_rollout_items.push(RolloutItem::ResponseItem(developer_message.into()));
    }
    // 保留基线且为 V2 时，追加子代理用量提示。
    if preserve_context_baselines
        && multi_agent_version == MultiAgentVersion::V2
        && let Some(subagent_usage_hint) = options
            .multi_agent_v2_usage_hints
            .as_ref()
            .map(|hints| hints.subagent.clone())
            .unwrap_or_else(|| {
                resolve_usage_hints(
                    &config.multi_agent_v2,
                    ResolvedModelMessages::bundled().multi_agent(),
                    !config.update_plan_enabled,
                )
                .subagent
            })
    {
        let subagent_usage_hint_message = ContextualUserFragment::into(subagent_usage_hint);
        forked_rollout_items.push(RolloutItem::ResponseItem(
            subagent_usage_hint_message.into(),
        ));
    }
    Ok((
        InitialHistory::Forked(forked_rollout_items),
        destination_history_mode,
    ))
}