# 原生硬件测试

`tests/hardware.rs` 使用真实持久化的 Secure Enclave 密钥来测试 macOS provider：创建并重新加载密钥、验证签名、取消认证请求，并使用同一密钥签署新的挑战。该测试默认被忽略。

请在一台已录入指纹且打开上盖的实体 Touch ID Mac 上运行。使用现有的**隔离开发用 app**，它需具备有效的 provisioning profile 和 Keychain Sharing entitlements，以及其 Apple Development 签名身份。测试不使用 Wallet 账户，也不发起购买。一次只能运行一个副本；它会保留 `codex-user-verification-hardware-test` 密钥命名空间，并在测试前后移除该命名空间的密钥。

从仓库根目录开始，将 `TEMPLATE_APP` 设为该已签名的开发用 `.app`，将 `SIGNING_IDENTITY` 设为其签名身份，然后在 Bash 中运行。仅给 runner 签名是不够的：测试可执行文件本身需要 profile 和 entitlements。

```bash
set -euo pipefail
: "${TEMPLATE_APP:?Set the path to the isolated signed development app}"
: "${SIGNING_IDENTITY:?Set its Apple Development identity}"
run_dir=$(mktemp -d)
app="$run_dir/HardwareTest.app"
(cd codex-rs && cargo build --locked -p codex-user-verification --test hardware \
  --message-format=json) > "$run_dir/build.jsonl"
binary=$(jq -r 'select(.reason == "compiler-artifact" and .target.name == "hardware" and .executable != null) | .executable' "$run_dir/build.jsonl")
mkdir -p "$app/Contents/MacOS"
cp "$binary" "$app/Contents/MacOS/hardware"
cp "$TEMPLATE_APP/Contents/Info.plist" "$app/Contents/Info.plist"
cp "$TEMPLATE_APP/Contents/embedded.provisionprofile" "$app/Contents/embedded.provisionprofile"
/usr/libexec/PlistBuddy -c 'Set :CFBundleExecutable hardware' "$app/Contents/Info.plist"
codesign -d --xml --entitlements - "$TEMPLATE_APP" > "$run_dir/entitlements.plist"
codesign --force --options runtime --entitlements "$run_dir/entitlements.plist" \
  --sign "$SIGNING_IDENTITY" "$app"
codesign --verify --strict "$app"
echo "Test bundle: $app"
"$app/Contents/MacOS/hardware" --ignored --exact \
  persisted_key_signing_cancellation_and_retry --nocapture --test-threads=1
```

首次提示时使用 Touch ID，然后移开手指。不要触碰**取消**提示，观察它自行出现并关闭。对**重试签名**提示认证一次。通过的断言会验证两次签名、取消结果和密钥移除；确认可见提示关闭是操作者需要完成的测试部分。提前中断会导致测试失败，而不会计为取消。

如果取消请求发出 10 秒后仍未返回，watchdog 会以失败退出而不是挂起。强制退出后，请停止所有残留测试进程，并使用同一个已签名 bundle 移除保留的密钥：

```bash
CODEX_HARDWARE_TEST_CLEANUP=1 "$app/Contents/MacOS/hardware" --ignored --exact \
  persisted_key_signing_cancellation_and_retry --nocapture --test-threads=1
```

此测试覆盖原生 provider。它不测试 app-server 路由、UI 状态、合盖恢复或托管 Wallet 完成流程。
