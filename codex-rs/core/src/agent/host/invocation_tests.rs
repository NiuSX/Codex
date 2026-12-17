#![cfg(test)]                                          // 整个模块仅在测试配置下编译

use super::HostToolInvocationLookup;                   // 宿主工具调用查找的 opt-in 标记
use super::InvocationContexts;                         // 按 (turn_id, call_id) 索引的调用上下文表
use crate::session::step_context::StepContext;         // 步骤上下文
use crate::tools::context::ToolCallSource;             // 工具调用来源（Direct / CodeMode 等）
use crate::tools::context::ToolPayload;                // 工具负载（此处为 Function 参数）
use crate::tools::handlers::ListMcpResourcesHandler;   // 测试用的工具处理器
use crate::tools::parallel::ToolCallRuntime;           // 工具调用运行时（负责调度）
use crate::tools::registry::ToolRegistry;              // 工具注册表
use crate::tools::router::ToolCall;                    // 一次工具调用的描述
use crate::tools::router::ToolRouter;                  // 工具路由器
use codex_extension_api::ToolFinishInput;              // 工具结束回调入参
use codex_extension_api::ToolLifecycleContributor;     // 工具生命周期贡献者 trait
use codex_extension_api::ToolLifecycleFuture;          // 生命周期回调返回的 future 类型
use codex_extension_api::ToolStartInput;               // 工具开始回调入参
use codex_protocol::openai_models::ToolMode;           // 工具模式（此处为 Direct）
use codex_protocol::protocol::MultiAgentVersion;       // 多 agent 协议版本
use codex_tools::ToolName;                             // 工具名称
use std::sync::Arc;                                    // 原子引用计数
use std::time::Duration;                               // 时长（测试超时）
use tokio::sync::Notify;                               // 异步通知原语（用于测试同步）
use tokio_util::sync::CancellationToken;               // 取消令牌

/// 测试用回调闸门：让工具生命周期的开始/结束回调停在某处，
/// 以便测试在回调执行期间检查调用状态。
#[derive(Default)]
struct CallbackGate {
    /// 进入回调时触发（通知测试“已进入回调”）。
    entered: Notify,
    /// 测试放行回调时触发（回调等待此通知后继续）。
    release: Notify,
}

impl ToolLifecycleContributor for CallbackGate {
    /// 工具开始回调：通知测试已进入，等待放行；
    /// 若来源为 CodeMode（嵌套调用）且被放行，则 panic 以模拟“调度栈展开（unwound）”。
    fn on_tool_start<'a>(&'a self, input: ToolStartInput<'a>) -> ToolLifecycleFuture<'a> {
        Box::pin(async move {
            // 通知测试：已进入开始回调。
            self.entered.notify_one();
            // 等待测试放行。
            self.release.notified().await;
            // 若为 CodeMode 来源，则模拟调度栈展开（panic）。
            if matches!(
                input.source,
                codex_extension_api::ToolCallSource::CodeMode { .. }
            ) {
                panic!("dispatch unwound");
            }
        })
    }

    /// 工具结束回调：同样通知测试已进入并等待放行（不额外 panic）。
    fn on_tool_finish<'a>(&'a self, _input: ToolFinishInput<'a>) -> ToolLifecycleFuture<'a> {
        Box::pin(async {
            self.entered.notify_one();
            self.release.notified().await;
        })
    }
}

/// 测试：调度结束后应撤销访问权限，并在回调期间保持调用 ID 的占用。
///
/// 覆盖三种场景：
/// 1. CodeMode 来源（嵌套调用）：回调 panic（栈展开）后仍应撤销访问并释放 ID；
/// 2. Direct 来源 + 取消（abort）：取消后撤销访问并释放 ID；
/// 3. Direct 来源正常结束：结束回调期间 ID 仍被占用（重复调用被拒），
///    回调返回后撤销访问并释放 ID。
#[tokio::test]
async fn dispatch_revokes_access_and_holds_call_id_through_callbacks() -> anyhow::Result<()> {
    // 构造测试用会话与上下文。
    let (mut session, mut turn, _events) =
        crate::session::tests::make_session_and_context_with_rx().await;
    // 设置多 agent 版本为 V2（启用调用 ID 唯一性要求）。
    Arc::get_mut(&mut turn).unwrap().multi_agent_version = MultiAgentVersion::V2;
    // 安装 opt-in 标记，启用宿主工具调用查找。
    session
        .services
        .thread_extension_data
        .insert(HostToolInvocationLookup);
    // 构造回调闸门并注册为工具生命周期贡献者。
    let gate = Arc::new(CallbackGate::default());
    let mut extensions = codex_extension_api::ExtensionRegistryBuilder::new();
    extensions.tool_lifecycle_contributor(gate.clone());
    // 将扩展注册表装入会话服务。
    Arc::get_mut(&mut session).unwrap().services.extensions = Arc::new(extensions.build());
    // 构造工具注册表并添加测试用处理器（无需消息、不包含环境 ID）。
    let mut registry = ToolRegistry::default();
    registry.add(ListMcpResourcesHandler::new(
        /*messages*/ None, /*include_environment_id*/ false,
    ));
    // 用注册表构造工具路由器（Direct 模式）。
    let router = ToolRouter::from_parts(
        registry,
        vec![],
        ToolMode::Direct,
        Default::default(),
        /*exec_definitions*/ None,
        /*tool_namespaces_info*/ None,
        &[],
    );
    // 构造测试步骤上下文，并注入路由器。
    let step = StepContext::for_test(turn.clone()).with_tool_router_for_test(Arc::new(router));
    // 构造工具调用运行时。
    let runtime = ToolCallRuntime::new(session.clone(), step.clone(), Default::default());
    // 便捷闭包：以指定来源、取消令牌与参数发起一次 list_mcp_resources 调用。
    let dispatch = |source, token, args: &str| {
        runtime.clone().handle_tool_call_with_source(
            step.clone(),
            ToolCall {
                tool_name: ToolName::plain("list_mcp_resources"),
                call_id: "shared".into(),
                payload: ToolPayload::Function {
                    arguments: args.into(),
                },
                encrypted_function_args: None,
                native_call: None,
            },
            source,
            token,
            Default::default(),
        )
    };
    // 测试超时上限，避免死等。
    let wait_limit = Duration::from_secs(5);
    // 便捷闭包：发起一次“重复 ID”调用并断言被拒绝（RespondToModel 且含 "already active"）。
    let duplicate = async |args: &str| {
        let result = tokio::time::timeout(
            wait_limit,
            dispatch(ToolCallSource::Direct, CancellationToken::new(), args),
        )
        .await
        .unwrap();
        assert!(
            matches!(result, Err(crate::function_tool::FunctionCallError::RespondToModel(msg)) if msg.contains("already active"))
        );
    };
    // 本测试使用的 (turn_id, call_id) 键。
    let key = (turn.sub_id.clone(), String::from("shared"));
    // 等待回调进入的辅助闭包。
    let at_callback = || tokio::time::timeout(wait_limit, gate.entered.notified());
    // 获取或初始化调用上下文表，便于直接检查内部状态。
    let contexts = session
        .services
        .thread_extension_data
        .get_or_init(InvocationContexts::default);
    // 遍历三种场景：(来源, 是否取消)。
    for (source, abort) in [
        (
            ToolCallSource::CodeMode {
                cell_id: "cell".into(),
                runtime_tool_call_id: "nested".into(),
            },
            false,
        ),
        (ToolCallSource::Direct, true),
        (ToolCallSource::Direct, false),
    ] {
        // 是否为 CodeMode 场景（该场景会 panic）。
        let panics = matches!(source, ToolCallSource::CodeMode { .. });
        // 本次调用的取消令牌。
        let token = CancellationToken::new();
        // 在独立任务中发起调用。
        let owner = tokio::spawn(dispatch(source, token.clone(), "{}"));
        // 等待 owner 进入开始回调。
        at_callback()
            .await
            .expect("owner entered its start callback");
        // 捕获当前登记的真实调用上下文。
        let captured = contexts.0.lock().unwrap()[&key].upgrade().unwrap();
        // 在回调期间发起重复 ID 调用，应被拒绝。
        duplicate("invalid json").await;
        // 断言上下文未被替换（仍为同一个 Arc）。
        assert!(Arc::ptr_eq(
            &captured,
            &contexts.0.lock().unwrap()[&key].upgrade().unwrap()
        ));
        // 此时调用尚未结束（未取消）。
        assert!(!captured.finished().is_cancelled());
        // 根据场景决定：取消调用，或放行开始回调。
        if abort {
            token.cancel();
        } else {
            gate.release.notify_one();
        }
        // 非 panic 场景：等待进入结束回调。
        if !panics {
            at_callback()
                .await
                .expect("owner entered its terminal callback");
            // 结束回调期间，访问应已被撤销（finished 已取消）。
            assert!(captured.finished().is_cancelled());
            // 此时重复 ID 调用仍应被拒绝（ID 尚未释放）。
            duplicate("{}").await;
            // 放行结束回调。
            gate.release.notify_one();
        }
        // 等待 owner 任务结束，并取回其返回值。
        let outcome = tokio::time::timeout(wait_limit, owner).await??;
        // CodeMode 场景：应得到 Fatal 错误，且信息含 "dispatch unwound"。
        if panics {
            assert!(
                matches!(outcome, Err(crate::function_tool::FunctionCallError::Fatal(message)) if message.contains("dispatch unwound"))
            );
        } else {
            // 其他场景：应成功。
            outcome?;
        }
        // 任务结束后：访问已撤销。
        assert!(captured.finished().is_cancelled());
        // 且调用 ID 已从表中移除（预留已释放）。
        assert!(!contexts.0.lock().unwrap().contains_key(&key));
    }
    Ok(())
}