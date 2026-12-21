// 引入钩子提示条目类型
use codex_protocol::items::HookPromptItem;
// 引入解析钩子提示片段的函数
use codex_protocol::items::parse_hook_prompt_fragment;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入响应条目类型
use codex_protocol::models::ResponseItem;

// 引入代理消息公告板通知类型
use super::AgentMessageBoardNotification;
// 引入带上下文用户片段 trait
use super::ContextualUserFragment;
// 引入 Guardian 保留指令类型
use super::GuardianRetainedInstructions;
// 引入内部模型上下文片段类型
use super::InternalModelContextFragment;
// 引入旧版 apply_patch exec 命令警告类型
use super::LegacyApplyPatchExecCommandWarning;
// 引入旧版模型不匹配警告类型
use super::LegacyModelMismatchWarning;
// 引入旧版统一 exec 进程限制警告类型
use super::LegacyUnifiedExecProcessLimitWarning;
// 引入推荐插件指令类型
use super::RecommendedPluginsInstructions;
// 引入子代理通知类型
use super::SubagentNotification;
// 引入轮次中止类型
use super::TurnAborted;
// 引入不支持的媒体类型
use super::UnsupportedMedia;
// 引入用户目标更新类型
use super::UserGoalUpdate;
// 引入用户指令类型
use super::UserInstructions;
// 引入用户 shell 命令类型
use super::UserShellCommand;
// 引入世界状态附加上下文状态类型
use super::world_state::AdditionalContextState;
// 引入世界状态环境状态类型
use super::world_state::EnvironmentsState;
// 引入图像准备错误类型
use crate::image_preparation::ImagePreparationError;

// 上下文用户片段文本匹配函数列表
const CONTEXTUAL_USER_FRAGMENT_MATCHERS: &[fn(&str) -> bool] = &[
    // 匹配用户指令
    UserInstructions::matches_text,
    // 匹配环境状态
    EnvironmentsState::matches_text,
    // 匹配附加上下文用户文本
    AdditionalContextState::matches_user_text,
    // 匹配代理消息公告板通知
    AgentMessageBoardNotification::matches_text,
    // 匹配技能提示片段
    codex_skills_extension::is_skill_prompt_fragment,
    // 匹配用户 shell 命令
    UserShellCommand::matches_text,
    // 匹配轮次中止
    TurnAborted::matches_text,
    // 匹配子代理通知
    SubagentNotification::matches_text,
    // 匹配内部模型上下文片段
    InternalModelContextFragment::matches_text,
    // 兼容既有 rollout 中用户角色的推荐消息
    RecommendedPluginsInstructions::matches_text,
    // 匹配旧版统一 exec 进程限制警告
    LegacyUnifiedExecProcessLimitWarning::matches_text,
    // 匹配旧版 apply_patch exec 命令警告
    LegacyApplyPatchExecCommandWarning::matches_text,
    // 匹配旧版模型不匹配警告
    LegacyModelMismatchWarning::matches_text,
];

/// 隐藏的运行时上下文不是用户授权，显式的用户目标编辑才是。
pub(crate) fn is_guardian_context_message(item: &ResponseItem) -> bool {
    matches!(item, ResponseItem::Message { role, content, internal_chat_message_metadata_passthrough, .. }
        if role == "user"
            // 内容含上下文片段，或元数据全部为 Guardian 保留指令
            && (content.iter().any(is_contextual_user_fragment)
                || internal_chat_message_metadata_passthrough.as_ref()
                    .and_then(|metadata| metadata.content_item_kinds.as_ref())
                    .is_some_and(|kinds| !kinds.is_empty() && kinds.len() == content.len()
                        && kinds.iter().all(|kind| kind.0 == GuardianRetainedInstructions::KIND)))
            // 且不是用户目标更新
            && UserGoalUpdate::message_text(item).is_none())
}

/// 使用宿主注解而非文本标记来识别用户授权变更。
pub(crate) fn is_user_authorization_message(item: &ResponseItem) -> bool {
    let ResponseItem::Message {
        role,
        content,
        internal_chat_message_metadata_passthrough,
        ..
    } = item
    else {
        return false;
    };
    role == "user"
        && internal_chat_message_metadata_passthrough
            .as_ref()
            .and_then(|metadata| metadata.content_item_kinds.as_ref())
            // 未知、不完整与旧版消息一律保守处理
            .is_none_or(|kinds| {
                kinds.is_empty()
                    || kinds.len() != content.len()
                    || kinds.iter().any(|kind| {
                        // 用户前缀、空或未知种类，以及媒体准备替换的内容均视为授权变更
                        kind.0.starts_with("user.")
                            || matches!(
                                kind.0.as_str(),
                                "" | "unknown"
                                    // 媒体准备可能替换真实用户输入
                                    | ImagePreparationError::KIND
                                    | UnsupportedMedia::IMAGE_KIND
                                    | UnsupportedMedia::AUDIO_KIND
                            )
                    })
            })
}

// 判断文本是否为标准上下文用户片段
fn is_standard_contextual_user_text(text: &str) -> bool {
    CONTEXTUAL_USER_FRAGMENT_MATCHERS
        .iter()
        .any(|matches_text| matches_text(text))
}

// 判断内容条目是否为上下文用户片段
pub(crate) fn is_contextual_user_fragment(content_item: &ContentItem) -> bool {
    let ContentItem::InputText { text } = content_item else {
        return false;
    };
    parse_hook_prompt_fragment(text).is_some() || is_standard_contextual_user_text(text)
}

// 从消息内容中解析可见的钩子提示条目，非钩子内容须全为上下文片段
pub(crate) fn parse_visible_hook_prompt_message(
    id: Option<&str>,
    content: &[ContentItem],
) -> Option<HookPromptItem> {
    let mut fragments = Vec::new();

    for content_item in content {
        let ContentItem::InputText { text } = content_item else {
            return None;
        };
        // 是钩子提示片段则收集
        if let Some(fragment) = parse_hook_prompt_fragment(text) {
            fragments.push(fragment);
            continue;
        }
        // 标准上下文用户文本则跳过
        if is_standard_contextual_user_text(text) {
            continue;
        }
        // 其他内容导致整体解析失败
        return None;
    }

    // 无任何钩子片段时返回 None
    if fragments.is_empty() {
        return None;
    }

    Some(HookPromptItem::from_fragments(id, fragments))
}

// 测试模块：上下文用户消息测试
#[cfg(test)]
#[path = "contextual_user_message_tests.rs"]
mod tests;