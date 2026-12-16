# Windows 远程环境测试

这个仅限 Bazel 的 `test_codex` 集成测试在固定版本的 Wine 下运行 Windows exec-server fixture，并走通正常的模型工具调用和远程执行路径。

## 运行测试

```sh
bazel test \
  //codex-rs/core/tests/remote_env_windows:smoke-test \
  --test_output=errors
```

不需要系统安装 Wine。每个进程都会获得全新的 `WINEPREFIX` 和隔离的 wineserver。

## 当前限制

- 尚未覆盖 ConPTY/TTY 行为。
- Wine 在运行时加载共享库和 PE DLL，因此宿主机仍须提供所声明的兼容 glibc 版本。
- 为了简单起见，目标平台有意限定为 x86-64。如果发现值得测试的 aarch64 特有行为，可以再扩展。
