# SSH 门户传输

将 `codex tcp-tunnel --environment-id ENV` 作为 OpenSSH 的 `ProxyCommand` 使用。该辅助程序优先使用 QUIC/HTTP/3，在 250 ms 后启动 TLS/HTTP/2，并选择经过验证的网关接受的第一个已认证 CONNECT。统一的 10 秒建立连接截止时间涵盖传输、凭据获取和准入。SSH 字节流绝不会跨传输重放。

当标准 HTTPS 代理设置选中了代理时，辅助程序会使用该路由，而不尝试直连 QUIC。它遵循 `HTTPS_PROXY`、`ALL_PROXY`、`NO_PROXY` 以及受支持的操作系统代理配置，通过隧道连接到网关，并在发送准入凭据前验证网关的 TLS 证书。直连 TCP 会对解析出的地址并发竞速，以 TLS 和 HTTP/2 就绪为准。

桌面端使用相同的 stdio 路径，并在私有目录中使用一次性 `--token-file`。OAuth 使用环境 ID 和已发布端口；旧版 JWT 准入还会使用 `--target IP:PORT`。辅助程序只在验证网关之后读取并删除 token 文件。SSH 拥有每个辅助进程的生命周期；多路复用由 OpenSSH ControlMaster 负责。

在 Linux 上，可运行 `codex-rs/tcp-tunnel/tests/real-ssh.sh`，通过真实的 OpenSSH 服务器和 HTTP/3 隧道验证完整上传以及本地 stdin 仍保持打开时的远程退出。它需要 OpenSSH、Python、`timeout` 以及常规 Rust 测试工具。
