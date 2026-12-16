# codex-http-client

`codex-http-client` 是 Codex 各 crate 共享的底层 HTTP 传输层。它旨在成为工作区中 `reqwest` 直接集成的唯一所有者；产品 crate 应使用本 crate 中的类型，而不是自行构造 `reqwest::Client` 值。

集中构造客户端可以让出站请求遵循相同策略，并避免创建短命客户端导致 reqwest 连接池碎片化。具体而言，本 crate 拥有：

- 用于出站 HTTP 调用的请求、响应、流和传输类型；
- 通过 `CODEX_CA_CERTIFICATE` 和 `SSL_CERT_FILE` 处理自定义 CA；
- 显式出站代理策略，包括系统、PAC/WPAD、环境和直连路由；
- 路由感知的客户端池和重定向处理；
- tracing header 注入和可选的请求诊断；以及
- 可选启用的 ChatGPT Cloudflare cookie 存储。

另一个重要动机是一致地支持 `respect_system_proxy` 特性。该特性不仅仅需要启用 reqwest 的默认代理行为：Codex 必须为每个目标解析平台系统设置和 PAC/WPAD、在不混合路由的情况下池化连接，并独立解析重定向目标。

更高层的重试、SSE 和请求尝试遥测策略仍保留在 `codex-client` 中。

## 出站代理策略

从有效的应用配置构造一个 `HttpClientFactory`，并将其传递给发起请求的组件。调用点不应独立检查特性标志或选择 `OutboundProxyPolicy::ReqwestDefault`。

factory 的策略有两种模式：

- `RespectSystemProxy` 会为完整请求 URL 解析路由。首先考虑平台系统设置和 PAC/WPAD，然后是显式代理环境变量，最后是直连。
- `ReqwestDefault` 保留传输层旧版代理行为。它用于禁用系统代理支持的配置，而不是作为新调用点的便利默认值。

存在这两种模式是因为 `respect_system_proxy` 目前可配置。如果它升级为不可配置的内置行为，应用层特性解析、策略选择以及大部分条件性 `ReqwestDefault` 接线都可以移除。路由感知实现仍然需要：系统和 PAC 决策可能因完整 URL 而异，重定向可能选择不同路由，且例外直连路由要求必须保持显式且可审计。

对于只与一个已知目标通信的客户端，应构建一次并保留复用：

```rust
use codex_http_client::ClientRouteClass;

let client = http_client_factory.build_client(api_url, ClientRouteClass::Api)?;
let response = client.get(api_url).send().await?;
```

当客户端需要额外的共享配置时，使用 `HttpClientBuilder`：

```rust
use codex_http_client::ClientRouteClass;
use codex_http_client::HttpClientBuilder;

let client = HttpClientBuilder::new()
    .default_headers(default_headers)
    .build_respecting_outbound_proxy_policy(
        &http_client_factory,
        api_url,
        ClientRouteClass::Api,
    )?;
```

终止方法有意保持显式。产品流量通常应使用 `build_respecting_outbound_proxy_policy`。`build_direct` 仅用于例外情况，应保留给有文档说明的需求，例如封闭的本地测试 fixture、localhost 回调，或出站路由单独处理的沙箱流量。transport-default 和 custom-CA-fallback 终止方法是已弃用的旧版兼容路径，不得用于新的产品流量。

## 路由感知池化

当组件可能向多个 URL 发送请求或跟随重定向时，使用长生命周期的 `RouteAwareClientPool`：

```rust
use codex_http_client::ClientRouteClass;
use codex_http_client::RouteAwareClientPool;

let client_pool =
    RouteAwareClientPool::new(http_client_factory.clone(), ClientRouteClass::Api);
let response = client_pool.get(request_url).send().await?;
```

在 `RespectSystemProxy` 下，代理选择可能取决于完整 URL，而不仅仅是其 origin。因此池会解析每个请求 URL，并按解析出的路由最多缓存 16 个传输客户端。这在保持连接复用的同时，避免意外通过固定到错误路由的客户端发送 URL。

重定向需要同样处理。Reqwest 通常会在单个客户端执行内跟随重定向，这会跳过 Codex 对重定向目标的路由选择。在 `RespectSystemProxy` 模式下，池会自行跟随重定向、解析每一跳，并在 origin 变化时移除敏感请求头。

不要为每个请求创建新的 `HttpClient`、`HttpClientFactory` 或 `RouteAwareClientPool`。将客户端或池存储在拥有该流量的组件上，以便复用其连接。

## 敏感请求数据

普通客户端会输出包含请求 URL 和响应头的调试诊断信息。对于这些值可能包含凭据的端点，请使用 `HttpClientFactory::build_client_without_request_logging` 或 `RouteAwareClientPool::new_without_request_logging`。对应的 ChatGPT cookie 池构造函数是 `with_chatgpt_cloudflare_cookies_without_request_logging`。

wrapper 的 `Debug` 实现会脱敏请求 URL 和解析后的代理设置，但调用方仍应尽可能避免在 URL 中放置机密信息。

## 适配更高层客户端

使用传输抽象的代码应转换已配置的 wrapper，而不是构造原始 reqwest 客户端：

```rust
use codex_http_client::ClientRouteClass;
use codex_http_client::ReqwestTransport;

let client = http_client_factory.build_client(api_url, ClientRouteClass::Api)?;
let transport = ReqwestTransport::from_http_client(client);
```

如果现有 wrapper 接口无法支持某个用例，请扩展 `codex-http-client`，而不是向其他第一方 crate 添加直接的 `reqwest` 依赖。
