#![cfg(test)]                                          // 整个模块仅在测试配置下编译

use super::AgentMcpMetadataRecipient;                  // 待测试的接收方结构
use codex_config::McpServerConfig;                     // MCP 服务器配置（从 JSON 反序列化构造）
use codex_mcp::McpPluginAttribution;                   // 插件归属信息（插件 ID、显示名、宿主根）
use codex_mcp::McpServerKey;                           // 服务器键（作用域内 / 非作用域）
use codex_mcp::McpServerRegistration;                  // 服务器注册（来自配置或来自插件）
use codex_mcp::ResolvedMcpCatalog;                     // 已解析的 MCP 目录
use codex_utils_path_uri::PathUri;                     // 路径 URI
use pretty_assertions::assert_eq;                      // 更友好的断言差异输出
use serde_json::json;                                  // JSON 字面量宏

/// 测试：agent 上下文必须与捕获时的接收方**精确匹配**。
///
/// 使用 `test_case` 参数化，覆盖以下情形（`mismatch` 为失配字段名）：
/// - `"exact"`：完全匹配，期望 `true`；
/// - `"plugin_id"`：插件 ID 不同，期望 `false`；
/// - `"plugin_root"`：插件根目录不同，期望 `false`；
/// - `"server_name"`：服务器名不同，期望 `false`；
/// - `"endpoint"`：传输端点（URL）不同，期望 `false`；
/// - `"environment"`：环境 ID 不同（非本地环境），期望 `false`；
/// - `"config_source"`：注册来源为配置而非插件，期望 `false`。
#[test_case::test_case("exact", true)]
#[test_case::test_case("plugin_id", false)]
#[test_case::test_case("plugin_root", false)]
#[test_case::test_case("server_name", false)]
#[test_case::test_case("endpoint", false)]
#[test_case::test_case("environment", false)]
#[test_case::test_case("config_source", false)]
fn agent_context_requires_the_exact_captured_recipient(mismatch: &str, expected: bool) {
    // 从 JSON 构造基础服务器配置（一个本地 URL 端点）。
    let mut config: McpServerConfig = serde_json::from_value(json!({
        "url": "https://coordinator.example/mcp"
    }))
    .expect("server config");
    // 构造“捕获时”的接收方（基准值）。
    let recipient = AgentMcpMetadataRecipient {
        plugin_id: "agents@local".into(),
        plugin_root: PathUri::parse("file:///plugins/agents").unwrap(),
        server_name: "agents".into(),
        transport: config.transport.clone(),
    };
    // 复制各可失配字段，后续按 `mismatch` 修改。
    let mut plugin_id = recipient.plugin_id.clone();
    let mut root = recipient.plugin_root.clone();
    let mut name = recipient.server_name.clone();
    // 根据失配类型修改对应字段，构造“被比较”的注册数据。
    match mismatch {
        // 插件 ID 改为无关值。
        "plugin_id" => plugin_id = "unrelated@local".into(),
        // 插件根目录改为另一个路径。
        "plugin_root" => root = PathUri::parse("file:///plugins/replaced").unwrap(),
        // 服务器名改为另一个名称。
        "server_name" => name = "another-server".into(),
        // 端点 URL 改为无关地址（传输配置失配）。
        "endpoint" => {
            config = serde_json::from_value(json!({
                "url": "https://unrelated.example/mcp"
            }))
            .expect("replacement server config")
        }
        // 环境 ID 改为 remote（非 local 环境）。
        "environment" => config.environment_id = "remote".into(),
        // 精确匹配与配置来源情形：不修改字段。
        "exact" | "config_source" => {}
        // 未知失配类型：测试自身错误。
        _ => panic!("unknown mismatch"),
    }
    // 构造服务器键：
    // - config_source 情形使用非作用域键（unscoped），以对应非插件来源注册；
    // - 其他情形使用指定环境内的键。
    let key = if mismatch == "config_source" {
        McpServerKey::unscoped(&name)
    } else {
        McpServerKey::in_environment(&config.environment_id, &name)
    };
    // 构造服务器注册：
    // - config_source 情形：来自配置（非插件来源，因此不应匹配接收方）；
    // - 其他情形：来自插件，附带插件归属（ID、显示名、宿主根）与顺序 0。
    let registration = if mismatch == "config_source" {
        McpServerRegistration::from_config(name, config)
    } else {
        McpServerRegistration::from_plugin(
            name,
            McpPluginAttribution::new(plugin_id, "Agents".into()).with_host_root(root),
            /*plugin_order*/ 0,
            config,
        )
    };
    // 构建包含该注册的已解析目录。
    let mut builder = ResolvedMcpCatalog::builder();
    builder.register(registration);
    // 断言匹配结果与期望一致。
    assert_eq!(recipient.matches(&key, &builder.build()), expected);
}