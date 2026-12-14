//! Split readers keep their revocation wakeup and report denial even when writers fail first.
//! 拆分后的读取端（reader）会保留其撤销唤醒机制，并且即使写入端（writer）先失败，
//! 读取端也依然会报告拒绝错误。

use crate::*;
use codex_http_client::DestinationPolicy;
use codex_http_client::NetworkPolicyController;
use codex_http_client::OutboundProxyPolicy::ReqwestDefault;
use futures::SinkExt;
use futures::StreamExt;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

// 定义一个唤醒标志结构体，内部包含一个原子布尔值
struct WakeFlag(AtomicBool);

// 为 WakeFlag 实现 futures 的 ArcWake trait
impl futures::task::ArcWake for WakeFlag {
    // 当被唤醒时，将内部的原子布尔值设置为 true
    fn wake_by_ref(waker: &Arc<Self>) {
        waker.0.store(true, Ordering::SeqCst);
    }
}

// 异步测试：撤销操作能唤醒拆分后的读取端，并且即使写入端先观察到撤销，读取端也能存活
#[tokio::test]
async fn revocation_wakes_split_reader_and_survives_writer_observing_it_first() {
    // 绑定一个本地随机的 TCP 端口作为 WebSocket 服务器
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    // 拼接出 WebSocket 的 URL
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    // 启动一个异步任务作为服务器端
    let server = tokio::spawn(async move {
        // 接受一个客户端连接
        let (stream, _) = listener.accept().await.unwrap();
        // 将该 TCP 流升级为 WebSocket 连接
        let mut websocket = tokio_tungstenite::accept_async(stream).await.unwrap();
        // 等待读取客户端发来的一条消息（此处忽略结果）
        let _ = websocket.next().await;
    });
    // 创建一个默认的网络策略控制器
    let controller = NetworkPolicyController::default();
    // 获取当前的网络策略
    let policy = controller.policy();
    // 发布一个新的策略：将目标策略设置为不受限制（Unrestricted），并断言发布成功
    assert!(controller.publish(policy.revision(), DestinationPolicy::Unrestricted));
    // 使用默认的 Reqwest 代理策略创建 HTTP 客户端工厂，并绑定网络策略
    let factory = HttpClientFactory::new(ReqwestDefault).with_network_policy(policy.clone());
    // 使用工厂创建 WebSocket 连接器
    let connector = WebSocketConnector::new(&factory).unwrap();
    // 将 URL 转换为客户端请求
    let request = url.into_client_request().unwrap();
    // 发起 WebSocket 连接，获取连接对象（忽略响应头）
    let (connection, _) = connector
        .connect(request, WebSocketConfig::default())
        .await
        .unwrap();
    // 将连接拆分为写入端和读取端
    let (mut writer, mut reader) = connection.split();
    // 创建一个唤醒标志，初始值为 false
    let wake = Arc::new(WakeFlag(AtomicBool::new(false)));
    // 从唤醒标志创建一个 Waker
    let waker = futures::task::waker(Arc::clone(&wake));
    // 使用 Waker 创建一个异步上下文
    let mut context = Context::from_waker(&waker);
    // 断言：读取端当前处于 Pending 状态（因为没有数据可读）
    assert!(Pin::new(&mut reader).poll_next(&mut context).is_pending());
    // 刷新写入端缓冲区，确保之前的操作已发送
    writer.flush().await.unwrap();
    // 使当前的网络策略失效（触发撤销）
    policy.invalidate();
    // 断言：撤销操作触发了唤醒，唤醒标志已变为 true
    assert!(wake.0.load(Ordering::SeqCst));
    // 再次刷新写入端，此时应当因为策略失效而报错
    let error = writer.flush().await.unwrap_err();
    // 断言：该错误是网络策略拒绝错误
    assert!(network_policy_denial(&error).is_some());
    // 从读取端读取数据，期望得到一个错误
    let error = reader.next().await.unwrap().unwrap_err();
    // 断言：读取端得到的错误同样是网络策略拒绝错误
    assert!(network_policy_denial(&error).is_some());
    // 断言：读取端流已结束（返回 None）
    assert!(reader.next().await.is_none());
    // 中止服务器端的异步任务
    server.abort();
}