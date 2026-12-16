# 工作负载身份断言

本 crate 用断言换取短期的 OpenAI 访问令牌。交换过程会将访问令牌缓存在内存中，并在需要刷新时重新获取断言。登录 crate 会从进程环境中选择并固定来源。

文件获取仍是默认方式：设置 `OPENAI_FEDERATION_RULE_ID` 和绝对的 `OPENAI_IDENTITY_TOKEN_FILE`。每次交换都会重新打开该文件。

在 Unix 上使用 SPIFFE Workload API 获取时，请在拥有凭据的 Codex 进程中配置：

```sh
export OPENAI_FEDERATION_RULE_ID="<federation-rule-id>"
export OPENAI_IDENTITY_TOKEN_SOURCE="spiffe"
export SPIFFE_ENDPOINT_SOCKET="unix:///run/spire/agent.sock"
export OPENAI_SPIFFE_AUDIENCE="<audience-accepted-by-the-federation-rule>"
export OPENAI_SPIFFE_ID="spiffe://example.org/workload"
```

如果 agent 只返回一个 JWT-SVID，则 `OPENAI_SPIFFE_ID` 是可选的。SPIFFE 模式下必须取消设置 `OPENAI_IDENTITY_TOKEN_FILE`。仅存在环境中的 `SPIFFE_ENDPOINT_SOCKET` 不会选择工作负载身份认证。不支持 TCP 端点。远程 app-server 部署需要在拥有认证的主机上提供该 socket。

Codex 使用 SPIFFE 安全元数据调用标准 `FetchJWTSVID` RPC。它在交换期间将 JWT-SVID 保存在内存中，并在后续获取时重新连接。连接和请求时间合计限制为 10 秒。令牌端点仍负责签名和有效期验证。agent 可以复用 JWT-SVID；启用断言重放保护的部署必须相应配置其签发者。

agent 的工作负载证明策略控制哪些进程可以获取该身份。此功能不会为沙箱化工具添加 socket 权限，也不会使 bearer token 绑定到主机。OpenAI 特定的 WIF 设置会从模型启动的环境中移除；标准 SPIFFE 端点变量对其他工作负载保持原有行为。
