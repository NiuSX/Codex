//! 注入模型输入的上下文片段。

// 代理消息公告板通知模块
mod agent_message_board_notification;
// 已批准命令前缀保存模块
mod approved_command_prefix_saved;
// Apps 指令模块
mod apps_instructions;
// 可用插件指令模块
mod available_plugins_instructions;
// 基础指令模块
mod base_instructions;
// 压缩摘要模块
mod compaction_summary;
// 内容过滤器指引模块
mod content_filter_guidance;
// 上下文用户消息模块
mod contextual_user_message;
// 当前时间提醒模块
mod current_time_reminder;
// 开发者指令模块
mod developer_instructions;
// 环境上下文模块
mod environment_context;
// 环境指引模块
mod environments_instructions;
// Guardian 已批准动作模块
mod guardian_approved_action;
// Guardian 助手上下文模块
mod guardian_assistant_context;
// Guardian 预算省略模块
mod guardian_budget_omission;
// Guardian 对话历史模块
mod guardian_conversation_history;
// 用户目标模块
mod user_goal;
// 重导出 Guardian 预算省略类型
pub use guardian_budget_omission::GuardianBudgetOmission;
// Guardian 后续审查提醒模块
mod guardian_followup_review_reminder;
// Guardian 节点 REPL 策略模块
mod guardian_node_repl_policy;
// Guardian 策略模块
mod guardian_policy;
// Guardian 保留指令模块
mod guardian_retained_instructions;
// Guardian 审查证据模块
mod guardian_review_evidence;
// Guardian 发送者消息模块
mod guardian_sender_messages;
// 钩子附加上下文模块
mod hook_additional_context;
// 图片缩放通知模块
mod image_resize_notice;
// 代理间完成消息模块
mod inter_agent_completion_message;
// 代理间消息模块
mod inter_agent_message;
// 内部模型上下文模块
mod internal_model_context;
// 旧版 apply_patch exec 命令警告模块
mod legacy_apply_patch_exec_command_warning;
// 旧版模型不匹配警告模块
mod legacy_model_mismatch_warning;
// 旧版统一 exec 进程限制警告模块
mod legacy_unified_exec_process_limit_warning;
// 记忆模块
mod memory;
// 模型指令模块
mod model_instructions;
// 模型切换指令模块
mod model_switch_instructions;
// 多代理模式指令模块
mod multi_agent_mode_instructions;
// 多代理使用提示模块
mod multi_agent_usage_hint;
// 网络规则保存模块
mod network_rule_saved;
// 节点 REPL 审查证据模块
mod node_repl_review_evidence;
// 插件指令模块
mod plugin_instructions;
// 实时委托模块
mod realtime_delegation;
// 实时结束指令模块
mod realtime_end_instructions;
// 实时开始指令模块
mod realtime_start_instructions;
// 带指令的实时开始片段模块
mod realtime_start_with_instructions;
// 推荐插件指令模块
mod recommended_plugins_instructions;
// rollout 预算模块
mod rollout_budget;
// 子代理通知模块
mod subagent_notification;
// 令牌预算上下文模块
mod token_budget_context;
// 轮次中止模块
mod turn_aborted;
// 不支持的媒体模块
mod unsupported_media;
// 用户指令模块
mod user_instructions;
// 用户 shell 命令模块
mod user_shell_command;
// 用户验证通知模块
mod user_verification_notice;
// 世界状态模块
pub(crate) mod world_state;

// 重导出代理消息公告板通知
pub(crate) use agent_message_board_notification::AgentMessageBoardNotification;
// 重导出已批准命令前缀消息前缀常量
pub(crate) use approved_command_prefix_saved::APPROVED_COMMAND_PREFIX_SAVED_MESSAGE_PREFIX;
// 重导出已批准命令前缀保存类型
pub(crate) use approved_command_prefix_saved::ApprovedCommandPrefixSaved;
// 重导出已保存前缀种类常量
pub(crate) use approved_command_prefix_saved::SAVED_PREFIX_KIND;
// 重导出内置 Apps 指令类型
pub(crate) use apps_instructions::AppsInstructions;
// 重导出目录 Apps 指令类型
pub(crate) use apps_instructions::CatalogAppsInstructions;
// 重导出可用插件指令类型
pub(crate) use available_plugins_instructions::AvailablePluginsInstructions;
// 重导出基础指令片段类型
pub(crate) use base_instructions::BaseInstructionsFragment;
// 重导出已回答问题类型
pub use codex_context_fragments::AnsweredQuestion;
// 重导出带上下文用户片段 trait
pub use codex_context_fragments::ContextualUserFragment;
// 重导出 Guardian 权限上下文类型别名
pub(crate) use codex_guardian_context::PermissionContext as GuardianPermissionContext;
// 重导出 Guardian 上下文模式类型
pub use codex_guardian_reviewer::GuardianContextMode;
// 重导出多代理角色指令类型
pub(crate) use codex_prompts::MultiAgentRoleInstructions;
// 重导出权限指令类型
pub use codex_prompts::PermissionsInstructions;
// 重导出压缩摘要类型
pub(crate) use compaction_summary::CompactionSummary;
// 重导出内容过滤器指引类型
pub(crate) use content_filter_guidance::ContentFilterGuidance;
// 重导出上下文用户片段判断函数
pub(crate) use contextual_user_message::is_contextual_user_fragment;
// 重导出 Guardian 上下文消息判断函数
pub(crate) use contextual_user_message::is_guardian_context_message;
// 重导出用户授权消息判断函数
pub(crate) use contextual_user_message::is_user_authorization_message;
// 重导出可见钩子提示消息解析函数
pub(crate) use contextual_user_message::parse_visible_hook_prompt_message;
// 重导出当前时间提醒类型
pub(crate) use current_time_reminder::CurrentTimeReminder;
// 重导出当前时间不可用类型
pub(crate) use current_time_reminder::CurrentTimeUnavailable;
// 重导出开发者指令类型
pub(crate) use developer_instructions::DeveloperInstructions;
// 重导出环境指引类型
pub(crate) use environments_instructions::EnvironmentsInstructions;
// 重导出 Guardian 已批准动作类型
pub(crate) use guardian_approved_action::GuardianApprovedAction;
// 重导出原始助手上下文渲染函数
pub use guardian_assistant_context::render_original_assistant_context;
// 重导出保留助手上下文渲染函数
pub use guardian_assistant_context::render_retained_assistant_context;
// 重导出 Guardian 对话历史类型
pub(crate) use guardian_conversation_history::GuardianConversationHistory;
// 重导出 Guardian 后续审查提醒类型
pub(crate) use guardian_followup_review_reminder::GuardianFollowupReviewReminder;
// 重导出 Guardian 节点 REPL 策略类型
pub(crate) use guardian_node_repl_policy::GuardianNodeReplPolicy;
// 重导出 Guardian 策略类型
pub(crate) use guardian_policy::GuardianPolicy;
// 重导出 Guardian 保留指令类型
pub(crate) use guardian_retained_instructions::GuardianRetainedInstructions;
// 重导出 Guardian 审查证据类型
pub use guardian_review_evidence::GuardianReviewEvidence;
// 重导出 Guardian 审查证据片段类型
pub use guardian_review_evidence::GuardianReviewEvidenceFragment;
// 重导出 Guardian 审查证据记录类型
pub use guardian_review_evidence::GuardianReviewEvidenceRecord;
// 重导出 Guardian 用户输入快照类型
pub use guardian_review_evidence::GuardianUserInputSnapshot;
// 重导出 Guardian 发送者消息类型
pub(crate) use guardian_sender_messages::GuardianSenderMessages;
// 重导出钩子附加上下文类型
pub(crate) use hook_additional_context::HookAdditionalContext;
// 重导出图片缩放通知类型
pub(crate) use image_resize_notice::ImageResizeNotice;
// 重导出图片缩放通知来源枚举
pub(crate) use image_resize_notice::ImageResizeNoticeSource;
// 重导出已缩放图片类型
pub(crate) use image_resize_notice::ResizedImage;
// 重导出代理间完成消息类型
pub(crate) use inter_agent_completion_message::InterAgentCompletionMessage;
// 重导出代理间消息类型
pub(crate) use inter_agent_message::InterAgentMessage;
// 重导出代理间消息类型枚举
pub(crate) use inter_agent_message::InterAgentMessageType;
// 重导出内部上下文来源类型
pub use internal_model_context::InternalContextSource;
// 重导出内部模型上下文片段类型
pub use internal_model_context::InternalModelContextFragment;
// 重导出非法内部上下文来源错误类型
pub use internal_model_context::InvalidInternalContextSource;
// 重导出旧版 apply_patch exec 命令警告类型
pub(crate) use legacy_apply_patch_exec_command_warning::LegacyApplyPatchExecCommandWarning;
// 重导出旧版模型不匹配警告类型
pub(crate) use legacy_model_mismatch_warning::LegacyModelMismatchWarning;
// 重导出旧版统一 exec 进程限制警告类型
pub(crate) use legacy_unified_exec_process_limit_warning::LegacyUnifiedExecProcessLimitWarning;
// 重导出记忆上下文片段类型
pub use memory::MemoryContextFragment;
// 重导出模型指令类型
pub(crate) use model_instructions::ModelInstructions;
// 重导出模型切换指令类型
pub(crate) use model_switch_instructions::ModelSwitchInstructions;
// 重导出多代理模式指令类型
pub(crate) use multi_agent_mode_instructions::MultiAgentModeInstructions;
// 重导出多代理使用提示类型
pub(crate) use multi_agent_usage_hint::MultiAgentUsageHint;
// 重导出网络规则保存类型
pub(crate) use network_rule_saved::NetworkRuleSaved;
// 重导出节点 REPL 审查证据类型
pub use node_repl_review_evidence::NodeReplReviewEvidence;
// 重导出节点 REPL 审查证据模式类型
pub(crate) use node_repl_review_evidence::NodeReplReviewEvidenceMode;
// 重导出节点 REPL 审查证据模式函数
pub(crate) use node_repl_review_evidence::node_repl_review_evidence_mode;
// 重导出插件指令类型
pub(crate) use plugin_instructions::PluginInstructions;
// 重导出实时委托类型
pub(crate) use realtime_delegation::RealtimeDelegation;
// 重导出实时委托来源类型
pub(crate) use realtime_delegation::RealtimeDelegationSource;
// 重导出实时结束指令类型
pub(crate) use realtime_end_instructions::RealtimeEndInstructions;
// 重导出实时开始指令类型
pub(crate) use realtime_start_instructions::RealtimeStartInstructions;
// 重导出带指令的实时开始片段类型
pub(crate) use realtime_start_with_instructions::RealtimeStartWithInstructions;
// 重导出推荐插件指令类型
pub(crate) use recommended_plugins_instructions::RecommendedPluginsInstructions;
// 重导出 rollout 预算上下文类型
pub(crate) use rollout_budget::RolloutBudgetContext;
// 重导出子代理通知类型
pub(crate) use subagent_notification::SubagentNotification;
// 重导出自动压缩回退提示类型
pub(crate) use token_budget_context::AutoCompactFallbackPrompt;
// 重导出上下文窗口指引类型
pub(crate) use token_budget_context::ContextWindowGuidance;
// 重导出令牌预算上下文类型
pub(crate) use token_budget_context::TokenBudgetContext;
// 重导出令牌预算剩余上下文类型
pub(crate) use token_budget_context::TokenBudgetRemainingContext;
// 重导出令牌预算提醒类型
pub(crate) use token_budget_context::TokenBudgetReminder;
// 重导出轮次中止类型
pub(crate) use turn_aborted::TurnAborted;
// 重导出不支持的媒体类型
pub(crate) use unsupported_media::UnsupportedMedia;
// 重导出用户目标更新类型
pub use user_goal::UserGoalUpdate;
// 重导出用户指令类型
pub(crate) use user_instructions::UserInstructions;
// 重导出用户 shell 命令类型
pub(crate) use user_shell_command::UserShellCommand;
// 重导出用户验证通知类型
pub(crate) use user_verification_notice::UserVerificationNotice;
// 重导出世界状态托管开发者指令类型
pub(crate) use world_state::ManagedDeveloperInstructions;