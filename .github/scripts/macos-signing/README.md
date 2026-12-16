# 预置 CLI 签名身份

预置 CLI 有两个刻意分离的标识符：

| 用途                                 | 标识符                          |
| ------------------------------------ | ------------------------------- |
| 代码签名标识符                       | `codex`                         |
| Bundle 标识符                        | `com.openai.codex.cli`          |
| 预置 App ID 和 keychain 组           | `<TeamID>.com.openai.codex.cli` |

代码签名标识符用于保留对现有登录钥匙串条目的访问，这些条目的访问规则要求原始 CLI 身份。为 CLI 赋予 app bundle 不得改变该标识符。Bundle 标识符、App ID、entitlements、profile 和已批准证书仍分别单独验证。原生验证密钥使用预置 keychain 组；它们不会替换现有登录钥匙串的凭据访问规则。

将新二进制的指定要求改为同时接受两个标识符，并不会让它满足现有条目对 `codex` 的要求。由签名为 `com.openai.codex.cli` 的二进制创建的条目是另一种兼容性情况：恢复 `codex` 并不会静默授权访问这些条目。

签名后端在为 app bundle 签名时必须遵循显式指定的 `--binary-identifier`。wrapper 只对 bundle 签名一次；rcodesign 封装其元数据和资源，同时保留 `codex` 作为主可执行文件的身份。发布工具产物的 URI 和 SHA-256 摘要固定在签名环境配置中。

## 发布验证

启用 `CODEX_PROVISIONED_MACOS_CANDIDATE` 时，tag 发布会在两个架构包都通过现有的签名、entitlement、profile、架构、stapling、Gatekeeper 和包冒烟检查后，自动发布预置归档和带版本号的 `codex-provisioned` manifest。已启用的预置构建若验证失败，将阻塞发布。

签名驱动测试使用生成的凭据和打桩的原生工具。它们覆盖签名命令契约和失败处理。跨身份变更的实际钥匙串访问与凭据恢复需要在运行时测试；这些单元测试并不确立该行为。
