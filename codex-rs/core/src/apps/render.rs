use crate::connectors::AppInfo;                        // 应用（连接器）信息
use crate::context::AppsInstructions;                  // Apps 说明片段
use crate::context::ContextualUserFragment;            // 上下文用户片段 trait（render / expect_text）
use codex_protocol::protocol::APPS_INSTRUCTIONS_CLOSE_TAG; // Apps 说明的结束标签
use codex_protocol::protocol::APPS_INSTRUCTIONS_OPEN_TAG;  // Apps 说明的开始标签
use codex_protocol_test_support::ContentItemTestExt;   // 内容项测试扩展（提供 expect_text 等）

/// 渲染 Apps（连接器）说明段落。
///
/// 规则：
/// - 仅当 `connectors` 中至少存在一个**既可访问（is_accessible）又已启用（is_enabled）**
///   的应用时，才渲染 `AppsInstructions` 的文本；
/// - 否则返回 `None`（不输出该段落）。
pub(crate) fn render_apps_section(connectors: &[AppInfo]) -> Option<String> {
    connectors
        .iter()
        // 判断是否存在“可访问且已启用”的应用。
        .any(|connector| connector.is_accessible && connector.is_enabled)
        // 存在则渲染默认的 AppsInstructions 文本。
        .then(|| AppsInstructions::default().render().expect_text())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造一个测试用 `AppInfo`，仅关注 `is_accessible` 与 `is_enabled` 两个字段，
    /// 其余字段全部置为空/默认值。
    fn connector(id: &str, is_accessible: bool, is_enabled: bool) -> AppInfo {
        AppInfo {
            id: id.to_string(),
            name: id.to_string(),
            description: None,
            logo_url: None,
            logo_url_dark: None,
            icon_assets: None,
            icon_dark_assets: None,
            distribution_channel: None,
            branding: None,
            app_metadata: None,
            labels: None,
            install_url: None,
            is_accessible,
            is_enabled,
            plugin_display_names: Vec::new(),
        }
    }

    /// 测试：当没有“可访问且已启用”的应用时，不渲染 Apps 段落。
    ///
    /// 覆盖三种情况：
    /// 1. 空列表；
    /// 2. 可访问但未启用；
    /// 3. 不可访问但已启用。
    /// 均期望返回 `None`。
    #[test]
    fn omits_apps_section_without_accessible_and_enabled_apps() {
        assert_eq!(render_apps_section(&[]), None);
        assert_eq!(
            render_apps_section(&[connector(
                "calendar", /*is_accessible*/ true, /*is_enabled*/ false
            )]),
            None
        );
        assert_eq!(
            render_apps_section(&[connector(
                "calendar", /*is_accessible*/ false, /*is_enabled*/ true
            )]),
            None
        );
    }

    /// 测试：当存在一个“可访问且已启用”的应用时，应渲染 Apps 段落。
    ///
    /// 断言渲染结果：
    /// - 以 `APPS_INSTRUCTIONS_OPEN_TAG` 开头；
    /// - 包含标题 `## Apps (Connectors)`；
    /// - 以 `APPS_INSTRUCTIONS_CLOSE_TAG` 结尾。
    #[test]
    fn renders_apps_section_with_an_accessible_and_enabled_app() {
        let rendered = render_apps_section(&[connector(
            "calendar", /*is_accessible*/ true, /*is_enabled*/ true,
        )])
        .expect("expected apps section");

        assert!(rendered.starts_with(APPS_INSTRUCTIONS_OPEN_TAG));
        assert!(rendered.contains("## Apps (Connectors)"));
        assert!(rendered.ends_with(APPS_INSTRUCTIONS_CLOSE_TAG));
    }
}