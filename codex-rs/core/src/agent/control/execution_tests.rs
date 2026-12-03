use crate::agent::LocalAgentControl;
use codex_protocol::error::CodexErrorDetails;
use codex_protocol::protocol::MultiAgentVersion;
use codex_protocol::protocol::SessionSource;
use codex_protocol::protocol::SubAgentSource;
use pretty_assertions::assert_eq;

/// 构造一个带有指定最大线程数限制的 LocalAgentControl。
fn control_with_limit(max_threads: usize) -> LocalAgentControl {
    let control = LocalAgentControl::default();
    control
        .runtime
        .agent_execution_limiter
        .initialize(max_threads);
    control
}

/// 测试：执行守卫会统计活跃的 V2 子代理轮次。
#[test]
fn execution_guards_count_active_v2_subagent_turns() {
    let control = control_with_limit(/*max_threads*/ 1);
    // Child role configs cannot replace the root-derived session limit.
    // 子角色配置无法覆盖由根派生的会话上限。
    control
        .runtime
        .agent_execution_limiter
        .initialize(/*max_threads*/ 2);
    let source = SessionSource::SubAgent(SubAgentSource::Other("worker".to_string()));

    // 第一个活跃轮次应当可以容纳。
    control
        .ensure_execution_capacity(MultiAgentVersion::V2, &source)
        .expect("first active turn should fit");
    // 获取第一个执行守卫（V2 子代理执行应被计入）。
    let first = control
        .execution_guard(MultiAgentVersion::V2, &source)
        .expect("v2 subagent execution should be counted");
    // 第二个活跃轮次应超出派生的非根上限，返回错误。
    let Err(err) = control.ensure_execution_capacity(MultiAgentVersion::V2, &source) else {
        panic!("second active turn should exceed the derived non-root cap");
    };
    // 校验错误详情为 AgentLimitReached，且上限为 1。
    let CodexErrorDetails::AgentLimitReached { max_threads } = err.details() else {
        panic!("expected AgentLimitReached");
    };
    assert_eq!(*max_threads, 1);

    // 释放第一个守卫后，容量应被归还，可以再次容纳新的执行。
    drop(first);
    control
        .ensure_execution_capacity(MultiAgentVersion::V2, &source)
        .expect("capacity should be released when the running task drops");
}

/// 测试：执行守卫会忽略根代理与 V1 轮次（不计数）。
#[test]
fn execution_guards_ignore_root_and_v1_turns() {
    // 上限为 0 时，若不计数则不会报错，因此下面断言守卫为 None。
    let control = control_with_limit(/*max_threads*/ 0);

    // 根会话（Cli）不应被计入，故守卫为 None。
    assert!(
        control
            .execution_guard(MultiAgentVersion::V2, &SessionSource::Cli)
            .is_none()
    );
    // V1 版本下的子代理轮次不应被计入，故守卫为 None。
    assert!(
        control
            .execution_guard(
                MultiAgentVersion::V1,
                &SessionSource::SubAgent(SubAgentSource::Other("worker".to_string())),
            )
            .is_none()
    );
}