// 引入 tungstenite 的 http 模块中的 Uri 类型（用于解析 URL）
use tokio_tungstenite::tungstenite::http::Uri;

// 引入上级模块中的 is_loopback_destination 函数（用于判断目标地址是否为回环地址）
use super::is_loopback_destination;

// 测试：识别回环（loopback）的 WebSocket 目标地址
#[test]
fn recognizes_loopback_websocket_destinations() {
    // 遍历一组预期的回环地址
    for destination in [
        "ws://localhost:8080",     // 使用 localhost 主机名
        "ws://LOCALHOST:8080",     // 大写 LOCALHOST，验证大小写不敏感
        "ws://127.0.0.1:8080",     // IPv4 回环地址
        "ws://[::1]:8080",         // IPv6 回环地址（方括号包裹）
    ] {
        // 将字符串解析为 Uri 对象
        let uri = destination.parse::<Uri>().unwrap();
        // 断言：is_loopback_destination 对该 Uri 返回 true
        assert!(
            is_loopback_destination(&uri),
            "expected loopback destination: {destination}; parsed host: {:?}",
            uri.host()
        );
    }
}

// 测试：拒绝非回环（non-loopback）的 WebSocket 目标地址
#[test]
fn rejects_non_loopback_websocket_destinations() {
    // 遍历一组非回环地址（外部域名、公网 IP、缺少主机名等）
    for destination in [
        "ws://relay.example:8080",   // 外部域名
        "ws://192.0.2.1:8080",       // 公网 IPv4 地址（保留测试网段）
        "ws://[2001:db8::1]:8080",   // 公网 IPv6 地址（保留测试网段）
        "/missing-host",             // 缺少主机名的相对路径
    ] {
        // 断言：is_loopback_destination 对这些 Uri 返回 false
        assert!(!is_loopback_destination(
            &destination.parse::<Uri>().unwrap()
        ));
    }
}

// 引入 cookie 相关的测试模块（从独立文件 cookie_tests.rs 加载）
#[path = "cookie_tests.rs"]
mod cookie_tests;
// 引入网络策略相关的测试模块（从独立文件 network_policy_tests.rs 加载）
#[path = "network_policy_tests.rs"]
mod network_policy_tests;