//! Exercise admission and slot reuse with real TCP sockets across multiple listeners.
//! 使用真实 TCP 套接字，在多个监听器之间验证准入控制与槽位复用。

// 引入父模块（super）的全部内容
use super::*;
// 友好断言
use pretty_assertions::assert_eq;
// 用于给测试加超时
use tokio::time::timeout;

// 测试：限制入站流数量，并在多个监听器之间复用已释放的槽位
#[tokio::test]
async fn caps_inbound_streams_and_reuses_slots_across_listeners() {
    // 整个测试最长 10 秒
    timeout(Duration::from_secs(/*secs*/ 10), async {
        // 使用默认的语音运行时
        let runtime = VoiceRuntime::default();
        // 在随机端口上创建两个 TCP 监听器，均由运行时包装（共享准入预算）
        let first = runtime
            .wrap_tcp_listener(std::net::TcpListener::bind("127.0.0.1:0").unwrap())
            .unwrap();
        let second = runtime
            .wrap_tcp_listener(std::net::TcpListener::bind("127.0.0.1:0").unwrap())
            .unwrap();
        // 保存客户端连接与已接受的流
        let mut clients = Vec::new();
        let mut streams = Vec::new();
        // 建立 MAX_INBOUND_STREAMS 个连接，占满准入配额
        for _ in 0..MAX_INBOUND_STREAMS {
            clients.push(
                runtime
                    .connect_tcp(first.local_addr().unwrap())
                    .await
                    .unwrap(),
            );
            streams.push(first.accept().await.unwrap().0);
        }
        // A second listener shares the budget; rejecting a connection closes its socket.
        // 第二个监听器共享同一份预算；被拒绝的连接其套接字会被关闭。
        let rejected = runtime
            .connect_tcp(second.local_addr().unwrap())
            .await
            .unwrap();
        // 第二个监听器接受连接时应返回“已达连接上限”错误
        assert_eq!(
            second.accept().await.unwrap_err().to_string(),
            "voice TCP connection limit reached"
        );
        // 被拒绝的客户端读取应返回 0（表示连接已被关闭）
        assert_eq!(rejected.read(&mut [0]).await.unwrap(), 0);
        // 运行时记录的已接受流数量应等于上限
        assert_eq!(runtime.accepted.lock().unwrap().len(), MAX_INBOUND_STREAMS);

        // 释放一个已接受的流，腾出一个槽位
        drop(streams.pop());
        // 在第二个监听器上重新建立一个连接，应能复用该槽位
        let replacement = runtime
            .connect_tcp(second.local_addr().unwrap())
            .await
            .unwrap();
        let (accepted, _) = second.accept().await.unwrap();
        // 客户端发送一个字节，服务端应能读到
        replacement.write_all(b"x").await.unwrap();
        let mut byte = [0];
        assert_eq!(accepted.read(&mut byte).await.unwrap(), 1);
        assert_eq!(byte, *b"x");
        // 已接受流数量仍应等于上限（槽位被复用）
        assert_eq!(runtime.accepted.lock().unwrap().len(), MAX_INBOUND_STREAMS);
        // 显式释放所有资源
        drop((clients, streams, accepted, replacement));
    })
    .await
    .unwrap();
}