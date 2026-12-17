// MCP 服务器配置的 TOML 序列化与解析辅助：包括表/内联表转换、配置写入、字段解析与合并。

use anyhow::Context;                                   // anyhow 的 Context 扩展（为错误添加上下文）
use codex_config::types::AppToolApproval;              // 应用工具审批模式
use codex_config::types::McpServerAuth;                // MCP 服务器认证方式
use codex_config::types::McpServerConfig;              // MCP 服务器配置
use codex_config::types::McpServerEnvVar;              // MCP 服务器环境变量（名称或带来源）
use codex_config::types::McpServerToolConfig;          // MCP 服务器单工具配置
use codex_config::types::McpServerTransportConfig;     // MCP 服务器传输配置（Stdio / StreamableHttp）
use codex_config::types::McpStartupReadiness;          // 启动就绪模式（Connection / Catalog）
use codex_config::types::ToolSuggestDisabledTool;      // 工具建议中禁用的工具
use codex_config::types::ToolSuggestDiscoverableType;  // 可发现类型（Connector / Plugin）
use toml_edit::Array as TomlArray;                     // TOML 数组
use toml_edit::InlineTable;                            // TOML 内联表
use toml_edit::Item as TomlItem;                       // TOML 项（表/值/无）
use toml_edit::Table as TomlTable;                     // TOML 表
use toml_edit::Value as TomlValue;                     // TOML 值
use toml_edit::value;                                  // 构造 TOML 值的辅助函数

/// 确保某个 TOML 项可写为表，并返回该表的可变引用。
///
/// 规则：
/// - 已是表：直接返回；
/// - 是值：若为内联表，则转换为表后返回；否则替换为新的隐式表并返回；
/// - 为 `None`：替换为新的隐式表并返回；
/// - 其他情况（如数组）：返回 `None`。
pub(super) fn ensure_table_for_write(item: &mut TomlItem) -> Option<&mut TomlTable> {
    match item {
        // 已是表：直接返回。
        TomlItem::Table(table) => Some(table),
        // 是值：按内联表或普通值分别处理。
        TomlItem::Value(value) => {
            if let Some(inline) = value.as_inline_table() {
                // 内联表 → 表。
                *item = TomlItem::Table(table_from_inline(inline));
                item.as_table_mut()
            } else {
                // 非内联表的值 → 替换为新的隐式表。
                *item = TomlItem::Table(new_implicit_table());
                item.as_table_mut()
            }
        }
        // 空项 → 新的隐式表。
        TomlItem::None => {
            *item = TomlItem::Table(new_implicit_table());
            item.as_table_mut()
        }
        // 其他（如数组）不支持写入。
        _ => None,
    }
}

/// 确保某个 TOML 项可读为表，并返回该表的可变引用。
///
/// 与写入版本的区别：只有“内联表”会被转换为表；普通值与空项均返回 `None`。
pub(super) fn ensure_table_for_read(item: &mut TomlItem) -> Option<&mut TomlTable> {
    match item {
        // 已是表：直接返回。
        TomlItem::Table(table) => Some(table),
        // 是值：仅内联表可转换。
        TomlItem::Value(value) => {
            let inline = value.as_inline_table()?;
            *item = TomlItem::Table(table_from_inline(inline));
            item.as_table_mut()
        }
        // 其他情况不可读为表。
        _ => None,
    }
}

/// 将 `McpServerConfig` 序列化为 TOML 表（不含外层包装）。
///
/// 处理流程：
/// 1. 按传输配置（Stdio / StreamableHttp）写入相应字段；
/// 2. 写入认证方式（OAuth 不写；ChatGpt / EmaAuth 写字符串）；
/// 3. 仅当非默认值时写入：`enabled`（false 时写）、`environment_id`（非本地环境时写）、
///    `required`（true 时写）、`startup_readiness`（Catalog 时写）、`supports_parallel_tool_calls`、
///    `tool_input_schema_max_bytes`、`omit_tools_from`、`startup_timeout_sec`、`tool_timeout_sec`、
///    `default_tools_approval_mode`、`enabled_tools`、`disabled_tools`、`scopes`；
/// 4. `oauth` 子表：仅当有任一字段时写入（`client_id`、`client_secret`、`token_endpoint_auth_method`、
///    `callback_url`、`authorization_server_issuer`、`callback_port`）；
/// 5. `oauth_resource`（非空时写）；
/// 6. `tools` 子表：按名称排序后逐个写入 `serialize_mcp_server_tool` 的结果。
fn serialize_mcp_server_table(config: &McpServerConfig) -> anyhow::Result<TomlTable> {
    let mut entry = TomlTable::new();
    // 显式表（非隐式），确保序列化时带表头。
    entry.set_implicit(false);

    // 按传输配置写入字段。
    match &config.transport {
        McpServerTransportConfig::Stdio {
            command,
            args,
            env,
            env_vars,
            cwd,
        } => {
            entry["command"] = value(command.clone());
            // 参数列表非空时才写入。
            if !args.is_empty() {
                entry["args"] = array_from_iter(args.iter().cloned());
            }
            // 环境变量表非空时才写入。
            if let Some(env) = env
                && !env.is_empty()
            {
                entry["env"] = table_from_pairs(env.iter());
            }
            // env_vars 数组非空时才写入。
            if !env_vars.is_empty() {
                entry["env_vars"] = array_from_env_vars(env_vars);
            }
            if let Some(cwd) = cwd {
                entry["cwd"] = value(cwd.as_str());
            }
        }
        McpServerTransportConfig::StreamableHttp {
            url,
            bearer_token_env_var,
            http_headers,
            env_http_headers,
            http_headers_helper,
        } => {
            entry["url"] = value(url.clone());
            if let Some(env_var) = bearer_token_env_var {
                entry["bearer_token_env_var"] = value(env_var.clone());
            }
            // HTTP 头表非空时才写入。
            if let Some(headers) = http_headers
                && !headers.is_empty()
            {
                entry["http_headers"] = table_from_pairs(headers.iter());
            }
            if let Some(headers) = env_http_headers
                && !headers.is_empty()
            {
                entry["env_http_headers"] = table_from_pairs(headers.iter());
            }
            if let Some(command) = http_headers_helper {
                entry["http_headers_helper"] = value(command.clone());
            }
        }
    }

    // 认证方式：OAuth 为默认值不写，其余写字符串。
    match config.auth {
        McpServerAuth::OAuth => {}
        McpServerAuth::ChatGpt => entry["auth"] = value("chatgpt"),
        McpServerAuth::EmaAuth => entry["auth"] = value("ema_auth"),
    }
    // 仅当非默认值时写入各可选字段。
    if !config.enabled {
        entry["enabled"] = value(false);
    }
    if !config.is_local_environment() {
        entry["environment_id"] = value(config.environment_id.clone());
    }
    if config.required {
        entry["required"] = value(true);
    }
    match config.startup_readiness {
        McpStartupReadiness::Connection => {}
        McpStartupReadiness::Catalog => entry["startup_readiness"] = value("catalog"),
    }
    if config.supports_parallel_tool_calls {
        entry["supports_parallel_tool_calls"] = value(true);
    }
    if let Some(budget) = config.tool_input_schema_max_bytes {
        entry["tool_input_schema_max_bytes"] = value(i64::try_from(budget.get())?);
    }
    if let Some(omit_tools_from) = &config.omit_tools_from {
        entry["omit_tools_from"] = array_from_iter(omit_tools_from.iter().map(ToString::to_string));
    }
    if let Some(timeout) = config.startup_timeout_sec {
        entry["startup_timeout_sec"] = value(timeout.as_secs_f64());
    }
    if let Some(timeout) = config.tool_timeout_sec {
        entry["tool_timeout_sec"] = value(timeout.as_secs_f64());
    }
    if let Some(approval_mode) = config.default_tools_approval_mode {
        entry["default_tools_approval_mode"] = value(match approval_mode {
            AppToolApproval::Auto => "auto",
            AppToolApproval::Prompt => "prompt",
            AppToolApproval::Writes => "writes",
            AppToolApproval::Approve => "approve",
        });
    }
    if let Some(enabled_tools) = &config.enabled_tools
        && !enabled_tools.is_empty()
    {
        entry["enabled_tools"] = array_from_iter(enabled_tools.iter().cloned());
    }
    if let Some(disabled_tools) = &config.disabled_tools
        && !disabled_tools.is_empty()
    {
        entry["disabled_tools"] = array_from_iter(disabled_tools.iter().cloned());
    }
    if let Some(scopes) = &config.scopes
        && !scopes.is_empty()
    {
        entry["scopes"] = array_from_iter(scopes.iter().cloned());
    }
    // oauth 子表：仅当有内容时写入。
    if let Some(oauth) = &config.oauth {
        let mut oauth_table = TomlTable::new();
        oauth_table.set_implicit(false);
        if let Some(client_id) = &oauth.client_id
            && !client_id.is_empty()
        {
            oauth_table["client_id"] = value(client_id.clone());
        }
        if let Some(client_secret) = &oauth.client_secret {
            oauth_table["client_secret"] = value(client_secret.as_str());
        }
        if let Some(method) = oauth.token_endpoint_auth_method {
            oauth_table["token_endpoint_auth_method"] = value(method.as_str());
        }
        if let Some(callback_url) = &oauth.callback_url {
            oauth_table["callback_url"] = value(callback_url.clone());
        }
        if let Some(issuer) = &oauth.authorization_server_issuer {
            oauth_table["authorization_server_issuer"] = value(issuer.clone());
        }
        if let Some(callback_port) = oauth.callback_port {
            oauth_table["callback_port"] = value(i64::from(callback_port));
        }
        if !oauth_table.is_empty() {
            entry["oauth"] = TomlItem::Table(oauth_table);
        }
    }
    if let Some(resource) = &config.oauth_resource
        && !resource.is_empty()
    {
        entry["oauth_resource"] = value(resource.clone());
    }
    // tools 子表：按名称排序后逐个序列化。
    if !config.tools.is_empty() {
        let mut tools = new_implicit_table();
        let mut tool_entries: Vec<_> = config.tools.iter().collect();
        tool_entries.sort_by_key(|(name, _)| *name);
        for (name, tool_config) in tool_entries {
            tools.insert(name, serialize_mcp_server_tool(tool_config)?);
        }
        entry.insert("tools", TomlItem::Table(tools));
    }

    Ok(entry)
}

/// 将单个 MCP 工具配置序列化为 TOML 项。
///
/// 写入 `approval_mode`（若有）与 `output_token_limit`（若有，超出 i64 范围时报错）。
fn serialize_mcp_server_tool(config: &McpServerToolConfig) -> anyhow::Result<TomlItem> {
    let mut entry = TomlTable::new();
    entry.set_implicit(false);
    if let Some(approval_mode) = config.approval_mode {
        entry["approval_mode"] = value(match approval_mode {
            AppToolApproval::Auto => "auto",
            AppToolApproval::Prompt => "prompt",
            AppToolApproval::Writes => "writes",
            AppToolApproval::Approve => "approve",
        });
    }
    if let Some(output_token_limit) = config.output_token_limit {
        entry["output_token_limit"] = value(
            i64::try_from(output_token_limit.get())
                .context("output_token_limit exceeds the TOML integer range")?,
        );
    }
    Ok(TomlItem::Table(entry))
}

/// 将 MCP 服务器配置序列化为 TOML 项（表形式）。
pub(super) fn serialize_mcp_server(config: &McpServerConfig) -> anyhow::Result<TomlItem> {
    Ok(TomlItem::Table(serialize_mcp_server_table(config)?))
}

/// 将 MCP 服务器配置序列化为 TOML 内联表。
pub(super) fn serialize_mcp_server_inline(config: &McpServerConfig) -> anyhow::Result<InlineTable> {
    Ok(serialize_mcp_server_table(config)?.into_inline_table())
}

/// 将 `replacement` 合并进 `existing` 内联表。
///
/// 规则：
/// - 先删除 `existing` 中不在 `replacement` 里的键（`retain`）；
/// - 对 `replacement` 中的每个键：
///   - 若 `existing` 已有该键：更新其值，但保留原有的装饰（decor，即空白/注释）；
///   - 否则插入新键。
pub(super) fn merge_inline_table(existing: &mut InlineTable, replacement: InlineTable) {
    // 删除 replacement 中不存在的键。
    existing.retain(|key, _| replacement.get(key).is_some());

    // 逐个合并值。
    for (key, value) in replacement.iter() {
        if let Some(existing_value) = existing.get_mut(key) {
            let mut updated_value = value.clone();
            // 保留原有装饰（注释/空白）。
            *updated_value.decor_mut() = existing_value.decor().clone();
            *existing_value = updated_value;
        } else {
            existing.insert(key.to_string(), value.clone());
        }
    }
}

/// 将内联表转换为普通表（隐式），并清除每个值的后缀装饰。
fn table_from_inline(inline: &InlineTable) -> TomlTable {
    let mut table = new_implicit_table();
    for (key, value) in inline.iter() {
        let mut value = value.clone();
        // 清除后缀装饰（内联表值的后缀通常为空/逗号，转换为表后需清理）。
        let decor = value.decor_mut();
        decor.set_suffix("");
        table.insert(key, TomlItem::Value(value));
    }
    table
}

/// 构造一个新的隐式 TOML 表。
pub(super) fn new_implicit_table() -> TomlTable {
    let mut table = TomlTable::new();
    table.set_implicit(true);
    table
}

/// 从 TOML 值（内联表）解析 `ToolSuggestDisabledTool`。
///
/// 要求内联表中含 `type`（"connector" 或 "plugin"）与 `id` 字段；否则返回 `None`。
pub(super) fn parse_tool_suggest_disabled_tool(
    value: &TomlValue,
) -> Option<ToolSuggestDisabledTool> {
    let table = value.as_inline_table()?;
    let kind = match table.get("type").and_then(TomlValue::as_str) {
        Some("connector") => ToolSuggestDiscoverableType::Connector,
        Some("plugin") => ToolSuggestDiscoverableType::Plugin,
        _ => return None,
    };
    let id = table.get("id").and_then(TomlValue::as_str)?;
    Some(ToolSuggestDisabledTool {
        kind,
        id: id.to_string(),
    })
}

/// 从 TOML 表解析 `ToolSuggestDisabledTool`（与内联表版本逻辑一致，只是取值方式不同）。
pub(super) fn parse_tool_suggest_disabled_tool_table(
    table: &TomlTable,
) -> Option<ToolSuggestDisabledTool> {
    let kind = match table.get("type").and_then(TomlItem::as_str) {
        Some("connector") => ToolSuggestDiscoverableType::Connector,
        Some("plugin") => ToolSuggestDiscoverableType::Plugin,
        _ => return None,
    };
    let id = table.get("id").and_then(TomlItem::as_str)?;
    Some(ToolSuggestDisabledTool {
        kind,
        id: id.to_string(),
    })
}

/// 将一组 `ToolSuggestDisabledTool` 序列化为 TOML 数组（每项为内联表）。
pub(super) fn tool_suggest_disabled_tools_value(
    disabled_tools: &[ToolSuggestDisabledTool],
) -> TomlItem {
    let mut array = TomlArray::new();
    for disabled_tool in disabled_tools {
        let mut table = InlineTable::new();
        // 写入 type 字段。
        table.insert(
            "type",
            match disabled_tool.kind {
                ToolSuggestDiscoverableType::Connector => "connector",
                ToolSuggestDiscoverableType::Plugin => "plugin",
            }
            .into(),
        );
        // 写入 id 字段。
        table.insert("id", disabled_tool.id.clone().into());
        array.push(table);
    }
    TomlItem::Value(array.into())
}

/// 将字符串迭代器序列化为 TOML 数组项。
fn array_from_iter<I>(iter: I) -> TomlItem
where
    I: Iterator<Item = String>,
{
    let mut array = TomlArray::new();
    for value in iter {
        array.push(value);
    }
    TomlItem::Value(array.into())
}

/// 将环境变量列表序列化为 TOML 数组项。
///
/// - `Name(name)` → 直接写入字符串；
/// - `Config { name, source }` → 写入内联表（含 name 与可选 source）。
fn array_from_env_vars(env_vars: &[McpServerEnvVar]) -> TomlItem {
    let mut array = TomlArray::new();
    for env_var in env_vars {
        match env_var {
            McpServerEnvVar::Name(name) => array.push(name.clone()),
            McpServerEnvVar::Config { name, source } => {
                let mut table = InlineTable::new();
                table.insert("name", name.clone().into());
                if let Some(source) = source {
                    table.insert("source", source.clone().into());
                }
                array.push(table);
            }
        }
    }
    TomlItem::Value(array.into())
}

/// 将键值对集合序列化为 TOML 表项（按键排序）。
fn table_from_pairs<'a, I>(pairs: I) -> TomlItem
where
    I: IntoIterator<Item = (&'a String, &'a String)>,
{
    // 收集并按 key 排序，保证输出稳定。
    let mut entries: Vec<_> = pairs.into_iter().collect();
    entries.sort_by_key(|(key, _)| *key);
    let mut table = TomlTable::new();
    table.set_implicit(false);
    for (key, val) in entries {
        table.insert(key, value(val.clone()));
    }
    TomlItem::Table(table)
}