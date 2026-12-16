# codex-network-proxy

`codex-network-proxy` 是 Codex 的本地网络策略执行代理。它运行：

- 一个 HTTP 代理（默认 `127.0.0.1:3128`）
- 一个 SOCKS5 代理（默认 `127.0.0.1:8081`，默认启用）

在 Windows 上，受管理的 HTTP 监听器优先使用 `3128-3159` 端口，SOCKS5 监听器优先使用 `8081-8112` 端口。会先尝试显式配置的端口。如果所有偏好端口都被占用，代理保留现有的临时回环回退。

它执行允许/拒绝策略，以及一种用于只读网络访问的“limited”模式。

## 快速开始

### 1) 配置

`codex-network-proxy` 从 Codex 合并后的 `config.toml` 读取配置（通过 `codex-core` 配置加载）。

网络设置位于所选权限 profile 下。示例配置：

```toml
default_permissions = "workspace"

[permissions.workspace.network]
enabled = true
proxy_url = "http://127.0.0.1:3128"
# SOCKS5 监听器（默认启用）。
enable_socks5 = true
socks_url = "http://127.0.0.1:8081"
enable_socks5_udp = true
# 当 `enabled` 为 false 时，代理不执行操作且不绑定监听器。
# 当为 true 时，上游请求遵循 HTTP(S)_PROXY/ALL_PROXY（仅 HTTP(S) 代理），
# 包括 full 模式下的 CONNECT 隧道。
allow_upstream_proxy = true
# 默认情况下，为安全起见，非回环绑定会被限制为回环。
# 如果希望将这些监听器暴露到 localhost 之外，必须显式选择启用。
dangerously_allow_non_loopback_proxy = false
mode = "full" # 未设置时的默认值；只读模式请用 "limited"
# 当 `mode = "limited"` 或配置了 MITM hooks 时，自动启用 HTTPS MITM。
# CA 私钥保留在代理内存中。MITM 启用时，派生命令会获得 CA bundle 环境变量，
# 指向 $CODEX_HOME/proxy/ 下不可变的公共文件，以便常见 HTTPS 客户端信任受管理的 CA。

# 如果为 false，本地/私有网络会被拒绝。需要显式将本地 IP 字面量（或 `localhost`）
# 加入允许列表才能放行。
# 解析到本地/私有 IP 的主机名即使被加入允许列表也会被阻止。
# 对回环始终绕过代理的客户端（例如 Go 的 `net/http`），在禁用本地绑定时仍会被
# 操作系统沙箱阻止。
# 省略时：MXC 为 true，其他为 false。MXC 会拒绝实际生效的 false。
# allow_local_binding = false

# 危险（仅 macOS）：绕过 unix socket 允许列表，允许 `x-unix-socket` 中的任意绝对 socket 路径。
dangerously_allow_all_unix_sockets = false

# 主机必须匹配允许列表（除非被拒绝）。
# 使用精确主机或作用域通配符，如 `*.openai.com` 或 `**.openai.com`。
# 全局 `*` 通配符会被拒绝。
# 如果没有域条目标记为 `allow`，代理会在配置允许列表之前阻止请求。
[permissions.workspace.network.domains]
"*.openai.com" = "allow"
"localhost" = "allow"
"127.0.0.1" = "allow"
"::1" = "allow"
"evil.example" = "deny"

# MITM hooks 在 CONNECT 终止后匹配 HTTPS 请求。
[permissions.workspace.network.mitm.hooks.github_write]
host = "api.github.com"
methods = ["POST", "PUT"]
path_prefixes = ["/repos/openai/"]
action = ["strip_auth"]

# 命名 action 可在多个 hook 之间共享，并可被更高优先级配置层覆盖。
[permissions.workspace.network.mitm.actions.strip_auth]
strip_request_headers = ["authorization"]

# 仅 macOS：当请求包含 `x-unix-socket: /path` 时允许代理到 unix socket。
[permissions.workspace.network.unix_sockets]
"/tmp/example.sock" = "allow"
```

### 2) 运行代理

在 Codex 权限 profile 中，使用作用域 hook 或凭据替换之前，请在 `[permissions.<profile>.network.mitm]` 上设置 `version = 2`。较旧的客户端会拒绝该表键，因此回滚时不会静默启用无条件的 header 注入。

代理也可以在没有完整 Codex 权限 profile 的情况下运行。将网络策略放入独立的 JSON 文件：

```json
{
  "network": {
    "enabled": true,
    "proxy_url": "http://127.0.0.1:3128",
    "enable_socks5": false,
    "enable_socks5_udp": false,
    "allow_upstream_proxy": false,
    "allow_local_binding": false,
    "mode": "full",
    "mitm": false,
    "domains": {
      "api.example.com": "allow"
    }
  }
}
```

`mitm` 默认为 `false`。`mitm_ca` 默认为 `None`，未设置时在序列化 JSON 中省略。limited 模式或配置了 `mitm_hooks` 时会自动启用 HTTPS MITM。将 `mitm` 设为 `true` 可显式启用。代理要求 `network.enabled = true`。两种模式下都会拒绝未知策略字段。独立文档可以包含顶层 `metadata` 值并省略 `constraints`。

```bash
cargo run -p codex-network-proxy -- --config /path/to/network-proxy.json
```

受管理主机必须传入 `--strict`，它会在每个类型化层级拒绝未知字段，并要求显式的 `constraints` 对象。库调用方使用 `StaticNetworkProxyConfig::from_slice_strict` 获得相同检查。

### 3) 将客户端指向它

对于 HTTP(S) 流量：

```bash
export HTTP_PROXY="http://127.0.0.1:3128"
export HTTPS_PROXY="http://127.0.0.1:3128"
export WS_PROXY="http://127.0.0.1:3128"
export WSS_PROXY="http://127.0.0.1:3128"
```

对于 SOCKS5 流量（当 `enable_socks5 = true` 时）：

```bash
export ALL_PROXY="socks5h://127.0.0.1:8081"
```

### 4) 理解拦截 / 调试

当请求被阻止时，代理返回 `403`，并包含：

- `x-proxy-error`：以下之一：
  - `blocked-by-allowlist`
  - `blocked-by-denylist`
  - `blocked-by-method-policy`
  - `blocked-by-policy`

在“limited”模式下，只允许 `GET`、`HEAD` 和 `OPTIONS`。HTTPS `CONNECT` 请求以及 `:443` 上的 HTTPS SOCKS5 TCP 目标需要 MITM 来执行 limited 模式的方法策略；否则会被阻止。SOCKS5 UDP 和非 HTTPS 的 SOCKS5 TCP 在 limited 模式下仍被阻止。

Websocket 客户端通常通过 HTTPS `CONNECT` 隧道传输 `wss://`；这些 CONNECT 目标仍会经过相同的主机允许/拒绝列表检查。

### 上游请求上的工具调用归属

受管理的执行器可以设置 `CODEX_TOOL_CALL_ATTRIBUTION_PROXY` 为上游代理的 HTTP(S) URL，该代理会消费并剥离 `x-openai-internal-tool-call-id`。当选择该端点时，执行作用域代理会将控制器的 tool-call ID 附加到明文 HTTP 请求或外层 HTTPS CONNECT 上。请在执行器进程环境中设置此选项。不设置则禁用归属。直连目标和其他上游代理不会收到归属 header。

## 库 API

`codex-network-proxy` 可以作为库嵌入，API 很薄：

```rust
use codex_network_proxy::{NetworkProxy, NetworkDecision, NetworkPolicyRequest};

let proxy = NetworkProxy::builder()
    .http_addr("127.0.0.1:8080".parse()?)
    .policy_decider(|request: NetworkPolicyRequest| async move {
        // 示例：当 exec 策略已批准命令前缀时自动放行。
        if let Some(command) = request.command.as_deref() {
            if command.starts_with("curl ") {
                return NetworkDecision::Allow;
            }
        }
        NetworkDecision::Deny {
            reason: "policy_denied".to_string(),
        }
    })
    .build()
    .await?;

let handle = proxy.run().await?;
handle.shutdown().await?;
```

启用 unix socket 代理时（`unix_sockets` 或 `dangerously_allow_all_unix_sockets`），代理绑定覆盖仍会被限制为回环，以避免将代理变成通往本地守护进程的远程桥接。

### 策略 hook（exec-policy 映射）

代理暴露策略 hook（`NetworkPolicyDecider`），可以覆盖仅基于允许列表的阻止。当嵌入应用提供 `command` 和 `exec_policy_hint` 字段时，它会收到这些字段。这使 core 能将 exec 批准映射到网络访问，例如用户已经为某个会话批准 `curl *`，decider 可以自动放行源自该命令的网络请求。

**重要：** 显式拒绝规则仍然优先。decider 只有机会覆盖 `not_allowed`（允许列表未命中），而不能覆盖 `denied` 或 `not_allowed_local`。

## OTEL 审计事件（嵌入/托管）

当 `codex-network-proxy` 嵌入受管理的 Codex 运行时，策略决策会发出结构化的 OTEL 兼容事件，`target=codex_otel.network_proxy`。

事件名称：

- `codex.network_proxy.policy_decision`
  - 对每次策略决策发出（`domain` 和 `non_domain`）。
  - 主机策略评估（`evaluate_host_policy`）时 `network.policy.scope = "domain"`。
  - 模式守卫/代理状态检查（包括 unix-socket 守卫路径和 unix-socket 允许决策）时 `network.policy.scope = "non_domain"`。

常见字段：

- `event.name`
- `event.timestamp`（RFC3339 UTC，毫秒精度）
- 可选元数据：
  - `conversation.id`
  - `app.version`
  - `user.account_id`
- 策略/网络：
  - `network.policy.scope`（`domain` 或 `non_domain`）
  - `network.policy.decision`（`allow`、`deny` 或 `ask`）
  - `network.policy.source`（`baseline_policy`、`mode_guard`、`proxy_state`、`decider`）
  - `network.policy.reason`
  - `network.transport.protocol`
  - `server.address`
  - `server.port`
  - `http.request.method`（缺失时默认为 `"none"`）
  - `client.address`（缺失时默认为 `"unknown"`）
  - `network.policy.override`（仅当 decider 允许覆盖基线 `not_allowed` 时为 `true`）

Unix-socket 阻止路径审计使用哨兵端点值：

- `server.address = "unix-socket"`
- `server.port = 0`

审计事件有意避免记录完整 URL/路径/查询数据。

## 平台说明

- 通过 `x-unix-socket` header 的 Unix socket 代理**仅 macOS**；其他平台会拒绝 unix socket 请求。
- HTTPS 隧道通过 Rama 的 `rama-tls-rustls` 使用 rustls；这避免了混合 TLS 依赖图中的 BoringSSL/OpenSSL 符号冲突。

## 安全说明（重要）

本节记录 `codex-network-proxy` 已实现的保护，以及它能够合理保证的边界。

- 允许列表优先策略：如果 `domains` 没有 `allow` 条目，请求会被阻止，直到配置允许列表。
- 域模式：支持精确主机，`*.example.com` 仅匹配子域，`**.example.com` 匹配 apex 加子域；全局 `*` 通配符仅在显式启用以编译允许列表时接受，否则会被拒绝。
- 在域模式内，`?` 精确匹配一个字节，包括点。例如，`api?.example.com` 匹配 `api1.example.com`，但不匹配 `api.example.com` 或 `api12.example.com`。它可以在允许和拒绝条目中与 `*`、`*.` 和 `**.` 组合使用。匹配使用 UTF-8 字节并采用 ASCII 不区分大小写；它不会在 Unicode 域名与 IDNA/Punycode 之间转换。以 Punycode 形式到达的国际化域名必须使用其 Punycode 拼写进行匹配。
- 拒绝优先：标记为 `deny` 的 `domains` 条目始终覆盖允许列表。
- 本地/私有网络保护：当 `allow_local_binding = false` 时，代理会阻止回环以及常见的私有/链路本地范围。需要显式将本地 IP 字面量（或 `localhost`）加入允许列表才能放行；解析到本地/私有 IP 的主机名即使被加入允许列表仍会被阻止（尽力而为的 DNS 查询）。
- Limited 模式执行：
  - 仅允许 `GET`、`HEAD` 和 `OPTIONS`
  - HTTPS `CONNECT` 请求以及 `:443` 上的 HTTPS SOCKS5 TCP 目标需要 MITM，以便代理执行 limited 模式方法策略；SOCKS5 UDP 和非 HTTPS SOCKS5 TCP 仍被阻止
- 监听器安全默认值：
  - HTTP 代理监听器会限制非回环绑定，除非通过 `dangerously_allow_non_loopback_proxy` 显式启用
- 启用 unix socket 代理时，所有代理监听器都被强制为回环，以避免将代理变成通往本地守护进程的远程桥接。
- `dangerously_allow_all_unix_sockets = true` 完全绕过 unix socket 允许列表（仍仅限 macOS 且仅限绝对路径）。仅在严格控制的环境中使用。
- `enabled` 在运行时强制执行；为 false 时代理不执行操作且不绑定监听器。
  限制：

- 如果不将解析出的 IP 一直固定到传输层，DNS rebinding 很难完全防止。如果你的威胁模型包含恶意 DNS，请在更低层也强制执行网络出口（例如防火墙 / VPC / 企业代理策略）。

### 原生 AWS 签名与精确机密替换

受信任的 `aws_sigv4` action 将 `placeholder_access_key_id` 与真实的 `access_key_id`、`secret_access_key` 以及可选的 `session_token` 配对。后三者引用代理进程中的文件或环境变量。请在启动时解析它们，并通过替换代理安装来轮换它们。

对于本地 Codex，请在 `config.toml` 的 `[features]` 下启用 `credential_masking = true`，并在代理 action 上设置 `placeholder_access_key_id = "CODEXMASKEDWORKSPACE"`。本地受管理命令会在其标准 AWS 环境中收到虚拟访问密钥、secret 以及（对于临时凭据）session token。空的 AWS 环境会选择单个已配置配对。存在多个配对时，将 `AWS_ACCESS_KEY_ID` 设为预期的占位符。无关的访问密钥或显式的 `AWS_PROFILE` 保留自己的选择。已配置凭据的继承副本会在子进程环境值和受保护的 shell 快照中被掩码。基于文件的凭据需要能阻止子进程访问的文件系统权限。AWS CLI 或 SDK 使用虚拟 secret 签名。在精确的主机、方法和路径 hook 授权请求后，代理会识别 SigV4 凭据范围中的占位符，并针对配置的 HTTPS 端口（默认 443）、区域和服务重新签名。虚拟 ID 用于选择配对，且对工作负载可见。未签名请求和使用其他凭据的请求会按其原始 AWS 身份遵循普通网络和 hook 策略。匹配到占位符但范围无效或不支持的签名会被拒绝。

重新签名会保留客户端时间戳和已签名 header，并在配置时替换为真实 session token。AWS SDK 在 header 变更后对转发的字节签名。字面载荷使用 30 秒截止时间和默认 8 MiB 缓冲区限制（最大 16 MiB）。显式 `UNSIGNED-PAYLOAD` 以流式处理，不使用签名缓冲区。OpenSearch Serverless 需要字面载荷哈希。被掩码的预签名 URL、SigV4a、AWS 签名流和声明的 trailer 会被拒绝。

注入的 header 还可以设置 `placeholder`，要求在替换机密之前匹配一个精确的完整 header 值。缺失、不匹配或重复的值会失败关闭。此形式要求 HTTPS 端口 443，且不能修改路由或分帧 header。解析出的机密 header 和签名 header 在诊断中标记为敏感。正文替换可通过 `body_secret_substitution` 使用，包含 `replacements`（每项包含精确的 `placeholder` 和受信任的 `secret` 来源）、`port` 和 `max_body_bytes`。标记必须是不透明的 ASCII 值，长度 16–256 字节。输入和扩展输出有界（默认 8 MiB，最大 16 MiB），每个解析出的凭据上限为 64 KiB，最多可替换 65,536 次出现。搜索工作量上限为 256 MiB 的最坏情况字节比较；请求可能在达到正文大小限制前就超过此限制。压缩载荷、trailer、提供的载荷完整性 header 和 AWS 流式签名会失败关闭。支持跨 HTTP 正文分块拆分的标记；重叠绑定或出现会被拒绝。替换是字节精确的，不执行 JSON/form 转义或正则解释。调用方必须选择适合载荷编码的标记。会重新计算内容长度，SigV4 在替换后运行，因此它哈希的是实际传输的正文。每个请求最多匹配一个签名 action 和一个正文替换 action；请将正文绑定合并在一个 action 中，以避免歧义的转换顺序。

所有原生缓冲阶段共享八个请求槽位，等待上限为五秒。每个租约跟随已准备的正文直到被消费或丢弃；即使上游连接缓慢，16 MiB 正文上限也限制了保留的内存。
