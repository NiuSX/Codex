# codex-responses-api-proxy

#### 简述：

```
# 启动代理，将请求/响应对转储到 /tmp/proxy
cd path/to/codex/codex-rs
cargo build
echo $OPENAI_API_KEY | ./target/debug/codex-responses-api-proxy \
    --port 60001 \
    --dump-dir /tmp/proxy


# 将以下内容添加到 ~/.codex/config.toml：

[model_providers.codex-responses-api-proxy]
name = 'codex-responses-api-proxy'
base_url = 'http://127.0.0.1:60001/v1'
wire_api='responses'

[profiles.proxy]
model_provider = "codex-responses-api-proxy"


# 使用它
codex -p proxy
```

# 详细文档

这是一个严格的 HTTP 代理，将 `POST /v1/responses` 转发到 OpenAI API（`https://api.openai.com`）。它默认使用 API 密钥认证，或使用通过 GitHub Actions OIDC 获取的短期 OpenAI 凭据。其他请求会返回 `403 Forbidden`，下文描述的可选关闭端点除外。

## API 密钥用法（默认）

**重要：** `codex-responses-api-proxy` 设计为由可访问 `OPENAI_API_KEY` 的特权用户运行，以便非特权用户无法检查或篡改进程。不过，如果指定了 `--http-shutdown`，非特权用户_可以_向 `/shutdown` 发起 `GET` 请求来关闭服务器，因为非特权用户无法发送 `SIGTERM` 杀死进程。

拥有 `OPENAI_API_KEY` 访问权限的特权用户（即 `root` 或拥有 `sudo` 的用户）可按以下方式启动服务器，因为 `codex-responses-api-proxy` 从 `stdin` 读取 auth token：

```shell
printenv OPENAI_API_KEY | env -u OPENAI_API_KEY codex-responses-api-proxy --http-shutdown --server-info /tmp/server-info.json
```

随后非特权用户可按如下方式运行 Codex，动态指定 `model_provider`：

```shell
PROXY_PORT=$(jq .port /tmp/server-info.json)
PROXY_BASE_URL="http://127.0.0.1:${PROXY_PORT}"
codex exec -c "model_providers.openai-proxy={ name = 'OpenAI Proxy', base_url = '${PROXY_BASE_URL}/v1', wire_api='responses' }" \
    -c model_provider="openai-proxy" \
    'Your prompt here'
```

非特权用户完成后，可以使用 `curl` 关闭服务器（因为无法使用 `kill -SIGTERM`）：

```shell
curl --fail --silent --show-error "${PROXY_BASE_URL}/shutdown"
```

## GitHub Actions OIDC（OpenAI API）

代理可以用 GitHub Actions OIDC 身份换取短期的 OpenAI API 服务账户凭据。这消除了在 GitHub secrets 中存储长期 OpenAI API 密钥的需要。它要求 workflow/job 具有 `permissions: { id-token: write, contents: read }`，并由 OpenAI 组织所有者配置 workload identity provider 和服务账户映射。参见 [OpenAI GitHub Actions federation 指南](https://developers.openai.com/api/docs/guides/workload-identity-federation/github-actions)。请将 provider audience 设为 workflow 使用的确切值，并将映射限制到受信任的仓库、ref 和 workflow claim。

在此模式下，stdin 提供 GitHub 的 `ACTIONS_ID_TOKEN_REQUEST_TOKEN`，**不是**签发的 GitHub OIDC JWT 或 OpenAI API 密钥。代理需要该请求凭据以便在长时间运行期间请求新的 subject token。

对于通过 npm 安装的代理，下文示例请使用 Node.js 24 或更新版本。它设置 `NODE_OPTIONS=--disable-sigusr1` 以保护启动器的凭据输入免受 Node 调试器影响。npm 包接受的某些较旧 Node 版本不支持此选项，会在启动代理前退出。若不使用 Node.js，请将示例中的 `codex-responses-api-proxy` 替换为原生二进制路径；保持相同的管道和环境处理方式。

将 audience、provider ID 和 service account ID 提供为 GitHub Actions 变量（它们不是机密）。像 API 密钥示例一样，以特权用户身份启动代理：

```bash
printenv ACTIONS_ID_TOKEN_REQUEST_TOKEN | (
  exec env -u ACTIONS_ID_TOKEN_REQUEST_TOKEN -u NODE_OPTIONS \
    NODE_OPTIONS=--disable-sigusr1 \
    codex-responses-api-proxy \
    --github-oidc \
    --oidc-audience "$OPENAI_WIF_AUDIENCE" \
    --identity-provider-id "$OPENAI_IDENTITY_PROVIDER_ID" \
    --service-account-id "$OPENAI_SERVICE_ACCOUNT_ID" \
    --github-oidc-request-url "$ACTIONS_ID_TOKEN_REQUEST_URL" \
    --http-shutdown --server-info /tmp/server-info.json
)
```

所有四个 OIDC 设置在使用 `--github-oidc` 时都是必需的，未启用时会被拒绝。请直接传入由受信任 GitHub runner 提供的 `ACTIONS_ID_TOKEN_REQUEST_URL` 作为 `--github-oidc-request-url`，如上所示。不要从 workflow 输入、仓库内容或不受信任的子进程设置或覆盖它。代理会向该 URL 发送 GitHub 请求凭据。它要求 HTTPS 并拒绝重定向，但不验证目标是否归 GitHub 所有。不要替换为 OIDC 签发者或发现 URL。

在 OIDC 模式下，只允许默认上游 `https://api.openai.com/v1/responses`，并且 token 和 Responses 请求的重定向均被禁用。Azure/自定义 provider URL 在 API 密钥模式下继续可用。

对于任一凭据类型，请使用真实管道，如上例所示。Bash here-string 和 here-document 可能创建包含凭据的可 seek 临时文件。如果要在后台运行代理，不要把整个管道包进另一个 shell：它可能在等待期间保留原始凭据环境。

代理在写入 server info 之前执行初始交换。它将访问令牌保存在进程内存中，在过期前使用新的 GitHub JWT 续期，并串行化并发续期。续期失败会以 HTTP 502 失败关闭；不会复用过期令牌，也不会重放 Responses POST。它与等待中的请求共享失败，并将后续交换尝试延迟一秒，每次失败后翻倍，最多 30 秒。成功交换会重置该延迟。如果 Responses 端点返回 401，代理会透传该响应，并仅丢弃用于该请求的凭据；下一个请求可以获取新凭据。

代理绝不会通过其本地 HTTP API 返回令牌。token 端点错误响应体和包含凭据的 URL 错误会在诊断信息中被抑制。

**调用方责任：** 请使用现有的特权进程保护运行代理。在启动 Codex 或任何不受信任的子进程**之前**，从环境中移除 `ACTIONS_ID_TOKEN_REQUEST_TOKEN` 和 `ACTIONS_ID_TOKEN_REQUEST_URL`。代理无法为其他步骤清理父 GitHub runner 的环境。切勿将 GitHub 或 OpenAI bearer token 放入参数、Codex 配置、server-info 文件、`GITHUB_OUTPUT` 或 `GITHUB_ENV`。保持与 API 密钥模式相同的权限分离。OIDC 模式使用敏感 HTTP 头并清零临时凭据缓冲区；它不会为通过 HTTP/JSON 客户端传递的令牌提供 API 密钥路径那种单一静态、mlock 分配保证。

## 行为

- 默认从 `stdin` 读取 API 密钥。使用 `--github-oidc` 时改为读取 GitHub OIDC 请求凭据；见上文。
- 在 API 密钥模式下，将 header 值格式化为 `Bearer <key>`，并尝试对该 header 所在内存执行 `mlock(2)`，使其不会被交换到磁盘。
- 监听提供的端口；如果未指定 `--port`，则使用临时端口。
- 仅接受 `POST /v1/responses`（不接受查询字符串）。请求体会转发到配置的上游（默认 `https://api.openai.com/v1/responses`），并将 `Authorization` 设置为选定的 API 密钥或 OpenAI 访问令牌。所有原始请求头（除传入的 `Authorization` 外）都会转发到上游，`Host` 覆盖为上游主机。对于其他请求，除可选关闭端点外，一律返回 `403`。
- 可选写入单行 JSON 的 server info 文件，当前格式为 `{ "port": <u16>, "pid": <u32> }`。
- 可选将请求/响应 JSON 转储写入目录。每个被接受的请求会得到一对共享序号/时间戳前缀的文件，例如 `000001-1846179912345-request.json` 和 `000001-1846179912345-response.json`。Header 值完整转储，但 `Authorization` 和任何名称包含 `cookie` 的 header 会被脱敏。响应体尽可能以解析后的 JSON 写入，否则以 UTF-8 文本写入。
- 可选的 `--http-shutdown` 启用 `GET /shutdown`，以退出码 `0` 终止进程。这允许一个用户（例如 `root`）启动代理，而主机上的另一个非特权用户将其关闭。

## CLI

```
codex-responses-api-proxy [--port <PORT>] [--server-info <FILE>] [--http-shutdown] [--upstream-url <URL>] [--dump-dir <DIR>]
  [--github-oidc --oidc-audience <AUDIENCE> --identity-provider-id <ID>
   --service-account-id <ID> --github-oidc-request-url <URL>]
```

- `--port <PORT>`：绑定到 `127.0.0.1` 的端口。省略时选择临时端口。
- `--server-info <FILE>`：若设置，代理在监听后写入单行 JSON `{ "port": <PORT>, "pid": <PID> }`。
- `--http-shutdown`：若设置，启用 `GET /shutdown` 以退出码 `0` 退出进程。
- `--upstream-url <URL>`：转发请求的绝对 URL。默认为 `https://api.openai.com/v1/responses`。
- `--dump-dir <DIR>`：若设置，在该目录下为每次被接受的代理调用写入一个请求 JSON 文件和一个响应 JSON 文件。文件名使用共享序号/时间戳前缀，便于关联每一对文件。
- API 密钥模式下认证为 `Authorization: Bearer <key>`，OIDC 模式下为 `Authorization: Bearer <OpenAI access token>`。

例如 Azure（确保你的部署接受 `Authorization: Bearer <key>`）：

```shell
printenv AZURE_OPENAI_API_KEY | env -u AZURE_OPENAI_API_KEY codex-responses-api-proxy \
  --http-shutdown \
  --server-info /tmp/server-info.json \
  --upstream-url "https://YOUR_PROJECT_NAME.openai.azure.com/openai/deployments/YOUR_DEPLOYMENT/responses?api-version=2025-04-01-preview"
```

## 说明

- 仅允许 `POST /v1/responses`。不允许查询字符串。
- 所有请求头都会转发到上游调用（覆盖 `Authorization` 和 `Host` 之外）。响应状态和 content-type 从上游镜像。

## 加固细节

我们谨慎限制对保留在内存中的 `OPENAI_API_KEY` 值的访问/复制：

- 我们利用 [`codex_process_hardening`](https://github.com/openai/codex/blob/main/codex-rs/process-hardening/README.md)，使 `codex-responses-api-proxy` 使用标准进程加固技术运行。
- 启动时，我们在栈上分配一个 `1024` 字节缓冲区，并将 `"Bearer "` 复制到缓冲区开头。
- 然后从 `stdin` 读取，将内容复制到 `"Bearer "` 之后的缓冲区中。
- 验证密钥匹配 `/^[a-zA-Z0-9_-]+$/`（且不超过缓冲区）后，我们从该缓冲区创建 `String`（此时数据位于堆上）。
- 我们使用 https://crates.io/crates/zeroize 清零栈分配的缓冲区，以免被编译器优化掉。
- 我们对 `String` 调用 `.leak()`，使其内容可作为 `&'static str` 使用，因为它的生命周期持续到进程结束。
- 在 UNIX 上，我们对支撑该 `&'static str` 的内存执行 `mlock(2)`。
- 在构建 HTTP 请求时使用该 `&'static str`，我们使用 `HeaderValue::from_static()` 以避免复制 `&str`。
- 我们还对 `HeaderValue` 调用 `.set_sensitive(true)`，理论上这会告知 HTTP 栈的其他部分该 header 应受到“特殊对待”以避免泄漏：

https://github.com/hyperium/http/blob/439d1c50d71e3be3204b6c4a1bf2255ed78e1f93/src/header/value.rs#L346-L376
