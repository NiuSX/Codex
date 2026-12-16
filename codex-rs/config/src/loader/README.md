# `codex-config` loader

本模块是**加载和描述 Codex 配置层**（用户配置、CLI/会话覆盖、云托管配置、托管配置以及 MDM 托管偏好）的规范位置，并负责生成：

- **合并后的有效** TOML 配置。
- **逐键来源**元数据（哪个层对给定键“获胜”）。
- **逐层版本**（稳定指纹），用于乐观并发 / 冲突检测。

## 公共接口

从 `codex_config::loader` 导出：

- `load_config_layers_state(fs, codex_home, cwd_opt, cli_overrides, options, thread_config_loader) -> ConfigLayerStack`
- `ConfigLayerStack`
  - `effective_config() -> toml::Value`
  - `origins() -> HashMap<String, ConfigLayerMetadata>`
  - `layers_high_to_low() -> impl Iterator<Item = &ConfigLayerEntry>`
  - `with_user_config(user_config) -> ConfigLayerStack`
- `ConfigLayerEntry`（单个层的 `{name, config, version, disabled_reason}`；`name` 携带来源元数据）
- `ConfigLoadOptions`（面向用户的加载行为，例如严格的配置校验）
- `LoaderOverrides`（用于托管配置来源的测试/覆盖钩子）
- `merge_toml_values(base, overlay)`（在其他地方使用的公共辅助函数）

## 分层模型

优先级规则是**上层覆盖下层**：

1. `LegacyManagedConfigTomlFromMdm`（MDM 下发的 `managed_config.toml`，正在逐步淘汰）
2. `LegacyManagedConfigTomlFromFile`（`managed_config.toml`，正在逐步淘汰）
3. `SessionFlags`（CLI 覆盖，以点分路径 TOML 写入的形式应用）
4. `Project` 配置（`.codex/config.toml`）
5. `User` profile 配置（存在时）
6. `User` 配置（`config.toml`）
7. `EnterpriseManaged` 云托管配置 bundle 层
8. `System` 配置（`/etc/codex/config.toml` 或 Windows 系统配置路径）

`ConfigLayerStack` 内部按相反顺序存储层：最低优先级在前，最高优先级在后，因此折叠时后加入的层覆盖前面的层。由 `thread_config_loader` 提供的线程配置条目会按其转换后的 `ConfigLayerSource` 优先级插入。

项目根目录发现和项目信任使用适用的非项目层，包括按正常优先级参与的旧版托管文件和 MDM 配置。最终栈中托管层仍位于项目和会话层之上。执行器本地读取使用其自身的系统、基础用户和旧版托管来源；它们不包含云配置、选定 profile 或会话 flags。

带有 `disabled_reason` 的层仍会呈现给 UI，但在计算有效配置和来源元数据时被忽略。这就是 `ConfigLayerStack::effective_config()` 的实现。

## 典型用法

大多数调用方需要有效配置以及元数据：

```rust
use codex_config::LoaderOverrides;
use codex_config::NoopThreadConfigLoader;
use codex_config::loader::load_config_layers_state;
use codex_exec_server::LOCAL_FS;
use codex_utils_absolute_path::AbsolutePathBuf;
use toml::Value as TomlValue;

let cli_overrides: Vec<(String, TomlValue)> = Vec::new();
let cwd = AbsolutePathBuf::current_dir()?;
let layers = load_config_layers_state(
    LOCAL_FS.as_ref(),
    &codex_home,
    Some(cwd),
    &cli_overrides,
    LoaderOverrides::default(),
    &NoopThreadConfigLoader,
).await?;

let effective = layers.effective_config();
let origins = layers.origins();
let layers_for_ui = layers.layers_high_to_low().collect::<Vec<_>>();
```

## 内部布局

实现按职责拆分：

- `state.rs`：公共类型（`ConfigLayerEntry`、`ConfigLayerStack`）+ 合并/来源便捷方法。
- `layer_io.rs`：读取 `config.toml`、托管配置和托管偏好输入。
- `project_discovery.rs`：用于项目根目录和信任发现的共享托管配置组合。
- `overrides.rs`：CLI 点分路径覆盖 → TOML“session flags”层。
- `merge.rs`：递归 TOML 合并。
- `fingerprint.rs`：稳定的逐层哈希和逐键来源遍历。
- `macos.rs`：托管偏好集成（仅 macOS）。
