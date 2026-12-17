//! 将私有 agent 归属信息（attribution）绑定到某一个由宿主选定的 MCP 插件注册上。

use codex_config::McpServerTransportConfig;           // MCP 服务器传输配置（可能含凭据）
use codex_mcp::McpServerKey;                          // MCP 服务器键（用于在目录中查找）
use codex_mcp::McpServerSource;                       // MCP 服务器来源（此处关注 Plugin 来源）
use codex_mcp::ResolvedMcpCatalog;                    // 已解析的 MCP 目录（服务器注册表）
use codex_utils_path_uri::PathUri;                    // 路径 URI（插件根目录）

/// 安装在线程扩展数据中，用于向该插件注册下的每个工具发送
/// `x-codex-root-turn-id` 与 `x-codex-cyber-access-program` 请求头。
///
/// 匹配条件（必须全部满足）：
/// - 只有来自宿主插件管理器、且位于 `local` MCP 环境中的注册才可能匹配；
/// - 完整插件配置名（例如 `agents@marketplace`）、已安装插件根目录、
///   服务器名，以及已加载的传输配置，都必须与生效的注册完全一致；
/// - 没有该挂载（attachment）或无法精确匹配时，Core 会**同时省略**这两个请求头；
/// - 同名配置覆盖（same-name config overrides）、线程选择的插件（thread-selected plugins）
///   以及扩展注册（extension registrations）均**不**匹配；
/// - 匹配的注册在值为未设置（unset）时会收到 JSON `null`；
/// - 传输配置可能包含凭据，**不得**写入日志。
#[derive(Clone)]
pub struct AgentMcpMetadataRecipient {
    /// 完整插件配置名，例如 `agents@marketplace`。
    pub plugin_id: String,
    /// 已安装插件的根目录。
    pub plugin_root: PathUri,
    /// MCP 服务器名称。
    pub server_name: String,
    /// 已加载的 MCP 传输配置（可能含凭据，禁止日志输出）。
    pub transport: McpServerTransportConfig,
}

impl AgentMcpMetadataRecipient {
    /// 判断本接收方（recipient）是否与给定的服务器键及已解析目录中的注册相匹配。
    ///
    /// 匹配需同时满足：
    /// 1. 目录中存在该 `server_key` 对应的注册；
    /// 2. 注册名等于 `self.server_name`；
    /// 3. 注册配置属于 `local` 环境（`is_local_environment()`）；
    /// 4. 注册的传输配置与本接收方的 `transport` 完全相等；
    /// 5. 注册来源为 `Plugin`，且插件 ID 与 `plugin_id` 相等、
    ///    宿主根目录与 `plugin_root` 相等（`host_root()` 为 `Some` 且相等）。
    ///
    /// 任一条件不满足即返回 `false`。
    pub(crate) fn matches(&self, server_key: &McpServerKey, catalog: &ResolvedMcpCatalog) -> bool {
        // 若目录中不存在该服务器键对应的注册，则不匹配。
        let Some(registration) = catalog.server(server_key) else {
            return false;
        };
        // 依次校验名称、本地环境、传输配置，以及插件来源的 ID 与根目录。
        registration.name() == self.server_name
            && registration.config().is_local_environment()
            && registration.config().transport == self.transport
            && matches!(registration.source(), McpServerSource::Plugin(plugin)
                if plugin.plugin_id() == self.plugin_id
                    && plugin.host_root() == Some(&self.plugin_root))
    }
}

#[cfg(test)]
#[path = "mcp_metadata_tests.rs"]                    // 测试模块位于同目录的 mcp_metadata_tests.rs
mod tests;