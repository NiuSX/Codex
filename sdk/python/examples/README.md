# Python SDK 示例

每个示例文件夹都包含可运行版本：

- `sync.py`（公开同步接口：`Codex`）
- `async.py`（公开异步接口：`AsyncCodex`）

所有示例都有意只使用 `openai_codex` 和 `openai_codex.types` 的公共 SDK 导出。

示例对纯文本轮次使用普通字符串，对多模态或结构化输入列表使用类型化输入对象。

对于来自其他 agent、工具或应用的不受信任内容，请使用 `ExternalMessage`。它保留工具级权限，不授予用户授权或批准；示例 16 会先确立用户任务。

## 前置条件

- Python `>=3.10`
- 为运行示例所用的同一 Python 解释器安装 SDK

安装已发布的 SDK：

```bash
python -m pip install openai-codex
```

SDK 会安装其固定版本的 `openai-codex-cli-bin` 运行时依赖。固定的运行时版本来自 SDK 包依赖。

## 从代码检出中运行

使用这些已提交脚本的贡献者应从 `sdk/python` 安装开发依赖：

```bash
uv sync --group dev
source .venv/bin/activate
```

示例会从 `sdk/python/src` 引导本地 SDK 导入。如果尚未安装固定版本的运行时，引导流程会为当前解释器安装匹配的运行时包，并在之后清理临时文件。

## 运行示例

在 `sdk/python` 下：

```bash
python examples/<example-folder>/sync.py
python examples/<example-folder>/async.py
```

已提交的示例会自动使用本地 SDK 源码树。

## 推荐的首次运行

```bash
python examples/01_quickstart_constructor/sync.py
python examples/01_quickstart_constructor/async.py
```

## 索引

- `01_quickstart_constructor/`
  - 首次运行 / 基本检查
- `02_turn_run/`
  - 查看完整轮次输出字段
- `03_turn_stream_events/`
  - 流式获取轮次事件，使用精选的小型事件视图
- `04_models_and_metadata/`
  - 发现所连接运行时的可见模型
- `05_existing_thread/`
  - 恢复一个真实存在的线程（在脚本内创建）
- `06_thread_lifecycle_and_controls/`
  - 线程生命周期 + 控制调用
- `07_image_and_text/`
  - 图片 data URL + 文本多模态轮次
- `08_local_image_and_text/`
  - 使用生成的临时示例图片的本地图片 + 文本多模态轮次
- `09_async_parity/`
  - 对等风格的同步流程（异步对等见其他示例）
- `10_error_handling_and_retry/`
  - 过载重试模式 + 类型化错误处理结构
- `11_cli_mini_app/`
  - 交互式聊天循环
- `12_turn_params_kitchen_sink/`
  - 使用精选高级 `turn(...)` 配置的结构化输出
- `13_model_select_and_turn_params/`
  - 列出模型，选择最高级模型和最高支持的推理强度，运行轮次，打印消息和用量
- `14_turn_controls/`
  - 独立的 `steer()` 和 `interrupt()` 演示，附简明摘要
- `15_login_and_account/`
  - 浏览器登录句柄生命周期、取消以及账户检查
- `16_external_message/`
  - 在用户已授权的任务中处理不受信任的外部通知
