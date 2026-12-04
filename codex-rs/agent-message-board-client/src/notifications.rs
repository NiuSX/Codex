//! 通过扩展的回合钩子，为一个活跃回合接收实时的消息板预览。
//! 消息板由宿主（host）负责创建和持有。

use crate::RemoteAgentMessageBoard;
use codex_extension_api::ExtensionData;
use codex_extension_api::ExtensionFuture;
use codex_extension_api::ExtensionRegistryBuilder;
use codex_extension_api::TurnAbortInput;
use codex_extension_api::TurnErrorInput;
use codex_extension_api::TurnLifecycleContributor;
use codex_extension_api::TurnStartInput;
use codex_extension_api::TurnStartPhase;
use codex_extension_api::TurnStopInput;
use codex_message_board::MessageBoardHost;
use codex_protocol::ThreadId;
use codex_protocol::error::CodexErrKind;
use futures::channel::oneshot;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::task::AbortOnDropHandle;

/// 绑定关系：远程消息板客户端 + 通知投递宿主。
type Binding = (Arc<RemoteAgentMessageBoard>, Arc<dyn MessageBoardHost>);
/// 根据回合启动输入解析出绑定关系的函数。
type ResolveBinding = dyn Fn(&TurnStartInput<'_>) -> Option<Binding> + Send + Sync;

/// 回合生命周期贡献者，负责为每个回合建立通知接收器。
struct Notifications(Box<ResolveBinding>);

/// 持有后台接收任务；被 drop 时自动中止任务。
struct Receiver {
    _task: AbortOnDropHandle<()>,
}

impl TurnLifecycleContributor for Notifications {
    /// 声明本贡献者在“常规任务启动”阶段执行。
    fn turn_start_phase(&self, _thread_store: &ExtensionData) -> TurnStartPhase {
        TurnStartPhase::RegularTaskStart
    }

    /// 回合开始时：解析绑定、校验调用者、启动后台接收任务并等待首次连接尝试。
    fn on_turn_start<'a>(&'a self, input: TurnStartInput<'a>) -> ExtensionFuture<'a, ()> {
        Box::pin(async move {
            // 无法解析出绑定（消息板/宿主）时直接跳过。
            let Some((board, host)) = (self.0)(&input) else {
                return;
            };
            // 从线程存储的 level_id 解析出调用线程 ID，失败则跳过。
            let Ok(caller) = ThreadId::from_string(input.thread_store.level_id()) else {
                return;
            };
            let turn_id = input.turn_id.to_owned();
            // 用于通知“首次连接尝试已完成”。
            let (first_attempt_tx, first_attempt_rx) = oneshot::channel();
            // 把接收任务存入回合存储，回合结束时随存储清理自动中止。
            input.turn_store.insert(Receiver {
                _task: AbortOnDropHandle::new(tokio::spawn(async move {
                    let mut first_attempt_tx = Some(first_attempt_tx);
                    loop {
                        // 建立到消息板的实时通知连接。
                        let connection = board.notifications(caller, turn_id.clone()).await;
                        // 第一次尝试完成后通知等待方，仅发送一次。
                        if let Some(first_attempt_tx) = first_attempt_tx.take() {
                            let _ = first_attempt_tx.send(());
                        }
                        match connection {
                            Ok(mut stream) => loop {
                                match stream.next().await {
                                    // 收到通知：交给宿主投递；投递失败仅记录告警。
                                    Ok(Some(notice)) => {
                                        if let Err(error) = host.notify(caller, notice.post).await {
                                            tracing::warn!(
                                                %caller, %turn_id,
                                                error_kind = ?CodexErrKind::from(&error),
                                                "Remote board notification delivery failed"
                                            );
                                        }
                                    }
                                    // 流正常结束则跳出内层循环。
                                    Ok(None) => break,
                                    // 流错误：记录告警后跳出内层循环。
                                    Err(error) => {
                                        tracing::warn!(
                                            %caller, %turn_id,
                                            error_kind = ?CodexErrKind::from(&error),
                                            "Remote board notification stream failed"
                                        );
                                        break;
                                    }
                                }
                            },
                            // 连接失败：记录告警，稍后重试。
                            Err(error) => {
                                tracing::warn!(
                                    %caller, %turn_id,
                                    error_kind = ?CodexErrKind::from(&error),
                                    "Remote board notification connection failed"
                                );
                            }
                        }
                        // 为后续预览重新打开连接；服务端不会重放错过的通知。
                        tokio::time::sleep(Duration::from_secs(/*secs*/ 1)).await;
                    }
                })),
            });
            // 健康服务会在推理开始前就处于监听状态。若首次尝试失败，
            // 也会放行启动，由同一个回合持有的接收器继续重试。
            let _ = first_attempt_rx.await;
        })
    }

    /// 回合停止时：移除接收器，从而中止后台任务。
    fn on_turn_stop<'a>(&'a self, input: TurnStopInput<'a>) -> ExtensionFuture<'a, ()> {
        Box::pin(async move {
            input.turn_store.remove::<Receiver>();
        })
    }

    /// 回合中止时：移除接收器。
    fn on_turn_abort<'a>(&'a self, input: TurnAbortInput<'a>) -> ExtensionFuture<'a, ()> {
        Box::pin(async move {
            input.turn_store.remove::<Receiver>();
        })
    }

    /// 回合出错时：移除接收器。
    fn on_turn_error<'a>(&'a self, input: TurnErrorInput<'a>) -> ExtensionFuture<'a, ()> {
        Box::pin(async move {
            input.turn_store.remove::<Receiver>();
        })
    }
}

/// 安装实时通知投递。宿主负责解析已有的远程客户端与投递宿主。
/// 被接受的通知走宿主的普通消息策略。
/// 回合存储持有接收器，并在回合结束时取消它。
pub fn install_notifications<C: Sync>(
    registry: &mut ExtensionRegistryBuilder<C>,
    resolve: impl Fn(&TurnStartInput<'_>) -> Option<Binding> + Send + Sync + 'static,
) {
    registry.turn_lifecycle_contributor(Arc::new(Notifications(Box::new(resolve))));
}