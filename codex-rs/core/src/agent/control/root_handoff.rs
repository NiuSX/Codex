//! Best-effort handoff windows plus recent root context, without saved handoff state.
//! History position approximates dispatch order; absent calls leave the existing context unchanged.
//! User inputs bypass relevance filtering; only assistant context is narrowed.

use codex_history::ResponseItemEnvelope;
use codex_history::RetainedContextOrder;
use codex_protocol::AgentPath;
use codex_protocol::ToolName;
use codex_protocol::models::ExecutedToolCallArguments;
use codex_protocol::models::ResponseItem;

/// 根交接记录：表示某次派发给指定接收方的边界位置。
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct RootHandoff {
    /// 交接的接收方代理路径。
    recipient: AgentPath,
    /// 该交接在保留上下文中的边界位置（即派发发生处的顺序）。
    boundary: RetainedContextOrder,
}

/// 从历史记录中提取根交接信息（派发给其他代理的调用）。
pub(super) fn handoffs(
    history: &[ResponseItemEnvelope],
    tool_namespace: Option<&str>,
) -> Vec<RootHandoff> {
    // 预先计算"配置的交接工具名"到"原始工具名"的映射，
    // 用于识别代码模式下记录的工具调用名称。
    let configured_handoff_names = ["spawn_agent", "send_message", "followup_task"].map(|name| {
        (
            codex_tools::code_mode_name_for_tool_name(&ToolName::new(
                tool_namespace.map(str::to_owned),
                name,
            )),
            name,
        )
    });
    let mut handoffs = Vec::new();
    // 记录当前最近一次（非继承的）用户输入顺序，作为后续调用的边界。
    let mut preceding_order = None;
    for envelope in history {
        // 若该条目是本地用户输入（非继承），则更新当前边界位置。
        if let Some(order) = envelope.metadata.as_ref().and_then(|metadata| {
            (!metadata.inherited_user_message)
                .then_some(metadata.user_input_order)
                .flatten()
        }) {
            preceding_order = Some(RetainedContextOrder::Local(order));
        }
        // 尚无用户输入边界时，后续调用无法归属，跳过。
        let Some(boundary) = preceding_order else {
            continue;
        };
        // 处理直接记录的函数调用：命名空间需匹配协作相关命名空间之一。
        if let ResponseItem::FunctionCall {
            name,
            namespace,
            arguments,
            ..
        } = &envelope.item
            && namespace.as_deref().is_none_or(|namespace| {
                namespace == "collaboration"
                    || Some(namespace) == tool_namespace
                    || namespace == codex_protocol::DEFAULT_FUNCTION_NAMESPACE
            })
            && let Ok(args) = serde_json::from_str(arguments)
            && let Some(recipient) = recipient(name, &args)
        {
            handoffs.push(RootHandoff {
                recipient,
                boundary,
            });
        }
        // Only recorded nested invocations are evidence; never infer sends by parsing JavaScript.
        // 只有已记录（recorded）的嵌套调用才是证据；绝不要通过解析 JavaScript 来推断发送。
        if let Some(metadata) = envelope.item.executed_tool_call_metadata() {
            for call in metadata.executed_tool_calls.iter().flatten() {
                // 仅处理原始参数形式的已执行调用。
                let ExecutedToolCallArguments::Raw(args) = call.arguments() else {
                    continue;
                };
                // 将记录的代码模式工具名映射回原始名称；未知名称则保持原样。
                let name = configured_handoff_names
                    .iter()
                    .find_map(|(recorded_name, name)| {
                        (recorded_name == &call.name).then_some(*name)
                    })
                    .unwrap_or(&call.name);
                // 解析接收方并记录交接。
                if let Some(recipient) = recipient(name, args) {
                    handoffs.push(RootHandoff {
                        recipient,
                        boundary,
                    });
                }
            }
        }
    }
    handoffs
}

/// 计算给定 worker 路径对应的所有交接边界：
/// 匹配直接接收方，或 worker 位于该接收方路径之下（前缀 + '/'）。
pub(super) fn handoff_boundaries(
    handoffs: &[RootHandoff],
    worker: &AgentPath,
) -> Vec<RetainedContextOrder> {
    handoffs
        .iter()
        .filter(|handoff| {
            // worker 正好是该接收方，或是以"接收方/"为前缀的子孙路径。
            worker == &handoff.recipient
                || worker
                    .as_str()
                    .strip_prefix(handoff.recipient.as_str())
                    .is_some_and(|suffix| suffix.starts_with('/'))
        })
        .map(|handoff| handoff.boundary)
        .collect()
}

/// 从工具名与参数中解析出接收方代理路径；非交接类工具返回 None。
fn recipient(name: &str, args: &serde_json::Value) -> Option<AgentPath> {
    // 去除代码模式前缀（"collaboration." 或 "collaboration__"）得到原始工具名。
    let name = name
        .strip_prefix("collaboration.")
        .or_else(|| name.strip_prefix("collaboration__"))
        .unwrap_or(name);
    // 根据工具名确定目标参数字段：spawn_agent 用 task_name，其余用 target。
    let field = match name {
        "spawn_agent" => "task_name",
        "send_message" | "followup_task" => "target",
        _ => return None,
    };
    // 读取目标字符串，解析为相对根代理的路径，并排除根自身。
    args[field]
        .as_str()
        .and_then(|target| AgentPath::root().resolve(target).ok())
        .filter(|path| !path.is_root())
}