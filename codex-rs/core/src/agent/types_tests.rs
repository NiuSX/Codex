//! 验证共享执行守卫（execution guard）在完成与取消路径下的所有权语义。

use super::AgentExecutionGuard;                        // 被测试的执行守卫
use pretty_assertions::assert_eq;                      // 更友好的断言差异输出
use std::sync::Arc;                                    // 原子引用计数
use tokio::sync::Semaphore;                            // 异步信号量（模拟后端容量）
use tokio::sync::oneshot;                              // 单次通道（用于测试同步）

/// 测试：丢弃守卫（drop）应释放后端预留（模拟信号量许可归还）。
///
/// 步骤：
/// 1. 创建容量为 1 的信号量并获取一个 owned permit；
/// 2. 用该 permit 构造执行守卫；
/// 3. 断言此时可用许可为 0（容量被占用）；
/// 4. 丢弃守卫；
/// 5. 断言可用许可恢复为 1（预留已释放）。
#[tokio::test]
async fn dropping_guard_releases_backend_reservation() {
    // 创建容量为 1 的信号量，并获取一个 owned permit。
    let capacity = Arc::new(Semaphore::new(/*permits*/ 1));
    let permit = Arc::clone(&capacity).acquire_owned().await.unwrap();
    // 用 permit 构造守卫。
    let guard = AgentExecutionGuard::new(permit);
    // 此时容量已被占用。
    assert_eq!(capacity.available_permits(), 0);
    // 丢弃守卫应归还许可。
    drop(guard);
    assert_eq!(capacity.available_permits(), 1);
}

/// 测试：取消（abort）持有守卫的任务应释放后端预留。
///
/// 步骤：
/// 1. 创建容量为 1 的信号量并获取 permit；
/// 2. 用 oneshot 通道协调：任务内持有守卫、发出 started 信号后永久挂起（模拟运行中的回合）；
/// 3. 等待任务发出 started 信号；
/// 4. 断言此时可用许可为 0；
/// 5. abort 该任务；
/// 6. 断言任务被取消（返回 Cancelled 错误）；
/// 7. 断言可用许可恢复为 1（守卫随任务取消被 drop，预留释放）。
#[tokio::test]
async fn cancelling_turn_releases_backend_reservation() {
    // 创建容量为 1 的信号量，并获取一个 owned permit。
    let capacity = Arc::new(Semaphore::new(/*permits*/ 1));
    let permit = Arc::clone(&capacity).acquire_owned().await.unwrap();
    // oneshot 通道：`started` 用于任务发出“已开始”信号，`running` 用于等待该信号。
    let (started, running) = oneshot::channel();
    // 启动任务：持有守卫、发信号、然后永久挂起（模拟长时间运行的回合）。
    let turn = tokio::spawn(async move {
        let _guard = AgentExecutionGuard::new(permit);
        started.send(()).unwrap();
        std::future::pending::<()>().await;
    });
    // 等待任务发出“已开始”信号。
    running.await.unwrap();
    // 此时容量被占用。
    assert_eq!(capacity.available_permits(), 0);
    // 取消任务。
    turn.abort();
    // 任务应被取消（abort 后 join 返回 JoinError::Cancelled）。
    assert!(turn.await.unwrap_err().is_cancelled());
    // 守卫随任务取消被 drop，许可归还。
    assert_eq!(capacity.available_permits(), 1);
}