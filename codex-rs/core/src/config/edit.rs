// 配置编辑（ConfigEdit）与持久化引擎：支持离散的配置变更，并以原子方式写回 config.toml。

use crate::path_utils::resolve_symlink_write_paths;    // 解析符号链接的写入路径
use crate::path_utils::write_atomically;               // 原子写入文件
use anyhow::Context;                                   // anyhow 的 Context 扩展（为错误添加上下文）
use codex_config::CONFIG_TOML_FILE;                    // 配置文件名（config.toml）
use codex_config::is_structured_feature_path;          // 判断是否为结构化特性路径
use codex_config::structured_feature_toggle_field;     // 获取结构化特性的开关字段名
use codex_config::types::McpServerConfig;              // MCP 服务器配置
use codex_config::types::ResumeCwdMode;                // 恢复时 cwd 模式
use codex_config::types::SessionPickerViewMode;        // 会话选择器视图模式
use codex_config::types::ToolSuggestDisabledTool;      // 工具建议禁用工具
use codex_features::FEATURES;                          // 全部特性定义（用于判断默认启用状态）
use codex_protocol::config_types::ServiceTier;         // 服务层级
use codex_protocol::config_types::TrustLevel;          // 信任级别
use codex_protocol::openai_models::ReasoningEffort;    // 推理努力
use std::borrow::Cow;                                  // 写时克隆
use std::collections::BTreeMap;                        // 有序映射
use std::collections::HashMap;                         // 哈希表
use std::collections::HashSet;                         // 哈希集合
use std::path::Path;                                   // 路径
use std::path::PathBuf;                                // 路径缓冲
use tokio::task;                                       // tokio 任务（用于阻塞卸载）
use toml_edit::ArrayOfTables;                          // TOML 表数组
use toml_edit::DocumentMut;                            // 可变的 TOML 文档
use toml_edit::Item as TomlItem;                       // TOML 项
use toml_edit::Table as TomlTable;                     // TOML 表
use toml_edit::value;                                  // 构造 TOML 值的辅助函数

/// 通知表的键名（`[notice]`）。
const NOTICE_TABLE_KEY: &str = "notice";

mod bedrock;                                           // Bedrock 相关的配置编辑逻辑
mod document_helpers;                                  // TOML 文档操作辅助函数

/// 持久化引擎支持的离散配置变更（ConfigEdit 枚举）。
#[derive(Clone, Debug)]
pub enum ConfigEdit {
    /// 更新当前（或默认）模型选择与可选的推理努力。
    SetModel {
        model: Option<String>,
        effort: Option<ReasoningEffort>,
    },
    /// 更新未来回合的 service tier 偏好。
    SetServiceTier { service_tier: Option<String> },
    /// 切换 `[notice]` 下的完全访问警告确认标志。
    SetNoticeHideFullAccessWarning(bool),
    /// 切换速率限制模型提示的确认标志。
    SetNoticeHideRateLimitModelNudge(bool),
    /// 切换模型迁移提示的确认标志（按迁移配置名区分）。
    SetNoticeHideModelMigrationPrompt(String, bool),
    /// 切换 home 外部配置迁移提示的确认标志。
    SetNoticeHideExternalConfigMigrationPromptHome(bool),
    /// 记录 home 外部配置迁移提示最近一次展示的时间戳。
    SetNoticeExternalConfigMigrationPromptHomeLastPromptedAt(i64),
    /// 切换项目外部配置迁移提示的确认标志（按项目区分）。
    SetNoticeHideExternalConfigMigrationPromptProject(String, bool),
    /// 记录项目外部配置迁移提示最近一次展示的时间戳。
    SetNoticeExternalConfigMigrationPromptProjectLastPromptedAt(String, i64),
    /// 记录某个模型迁移提示（from → to）已展示。
    RecordModelMigrationSeen { from: String, to: String },
    /// 替换整个 `[mcp_servers]` 表。
    ReplaceMcpServers(BTreeMap<String, McpServerConfig>),
    /// 在 `[tool_suggest].disabled_tools` 下追加一个禁用的工具建议。
    AddToolSuggestDisabledTool(ToolSuggestDisabledTool),
    /// 按路径设置或清除 `[[skills.config]]` 中的一条技能配置。
    SetSkillConfig { path: PathBuf, enabled: bool },
    /// 按名称设置或清除 `[[skills.config]]` 中的一条技能配置。
    SetSkillConfigByName { name: String, enabled: bool },
    /// 启用或禁用 TUI 通知，但不替换自定义的事件过滤器。
    SetTuiNotificationsEnabled { enabled: bool },
    /// 设置 `[projects."<path>"]` 下的 `trust_level`（内联表会迁移为显式表）。
    SetProjectTrustLevel { path: PathBuf, level: TrustLevel },
    /// 在精确的点分路径上设置值。
    SetPath {
        segments: Vec<String>,
        value: TomlItem,
    },
    /// 移除精确的点分路径上的值。
    ClearPath { segments: Vec<String> },
    /// 关闭根 opt-in，但不清除单独的子代理设置。
    DisableRootAsyncMessages,
}

/// 技能配置选择器：按名称或按路径定位技能条目。
#[derive(Clone, Debug, PartialEq, Eq)]
enum SkillConfigSelector {
    Name(String),
    Path(PathBuf),
}

/// 生成设置 `[tui].theme = "<name>"` 的配置编辑。
pub fn syntax_theme_edit(name: &str) -> ConfigEdit {
    ConfigEdit::SetPath {
        segments: vec!["tui".to_string(), "theme".to_string()],
        value: value(name.to_string()),
    }
}

/// 生成设置 `[tui].pet = "<name>"` 的配置编辑。
pub fn tui_pet_edit(name: &str) -> ConfigEdit {
    ConfigEdit::SetPath {
        segments: vec!["tui".to_string(), "pet".to_string()],
        value: value(name.to_string()),
    }
}

/// 生成设置 `[tui].session_picker_view = "<mode>"` 的配置编辑。
pub fn session_picker_view_edit(mode: SessionPickerViewMode) -> ConfigEdit {
    ConfigEdit::SetPath {
        segments: vec!["tui".to_string(), "session_picker_view".to_string()],
        value: value(mode.to_string()),
    }
}

/// 生成设置 `[tui].status_line` 为显式有序列表的配置编辑。
///
/// 即便列表为空也会写入数组，使“隐藏状态栏”与“未设置（使用默认值）”保持区分。
pub fn status_line_items_edit(items: &[String]) -> ConfigEdit {
    let array = items.iter().cloned().collect::<toml_edit::Array>();

    ConfigEdit::SetPath {
        segments: vec!["tui".to_string(), "status_line".to_string()],
        value: TomlItem::Value(array.into()),
    }
}

/// 生成设置 `[tui].status_line_use_colors` 的配置编辑。
pub fn status_line_use_colors_edit(enabled: bool) -> ConfigEdit {
    ConfigEdit::SetPath {
        segments: vec!["tui".to_string(), "status_line_use_colors".to_string()],
        value: value(enabled),
    }
}

/// 生成设置 `[tui].terminal_title` 为显式有序列表的配置编辑。
///
/// 即便列表为空也会写入数组，使“禁用标题更新”与“未设置（使用默认值）”保持区分。
pub fn terminal_title_items_edit(items: &[String]) -> ConfigEdit {
    let array = items.iter().cloned().collect::<toml_edit::Array>();

    ConfigEdit::SetPath {
        segments: vec!["tui".to_string(), "terminal_title".to_string()],
        value: TomlItem::Value(array.into()),
    }
}

/// 将键列表序列化为 TOML 值：单个键写为字符串，多个键写为数组。
fn keymap_binding_value(keys: &[String]) -> TomlItem {
    if let [key] = keys {
        value(key.to_string())
    } else {
        let array = keys.iter().cloned().collect::<toml_edit::Array>();
        TomlItem::Value(array.into())
    }
}

/// 生成替换某个根级 TUI 键位映射绑定列表的配置编辑。
pub fn keymap_bindings_edit(context: &str, action: &str, keys: &[String]) -> ConfigEdit {
    ConfigEdit::SetPath {
        segments: vec![
            "tui".to_string(),
            "keymap".to_string(),
            context.to_string(),
            action.to_string(),
        ],
        value: keymap_binding_value(keys),
    }
}

/// 生成替换某个根级 TUI 键位映射绑定（单键）的配置编辑。
pub fn keymap_binding_edit(context: &str, action: &str, key: &str) -> ConfigEdit {
    keymap_bindings_edit(context, action, &[key.to_string()])
}

/// 生成移除某个根级 TUI 键位映射绑定的配置编辑。
pub fn keymap_binding_clear_edit(context: &str, action: &str) -> ConfigEdit {
    ConfigEdit::ClearPath {
        segments: vec![
            "tui".to_string(),
            "keymap".to_string(),
            context.to_string(),
            action.to_string(),
        ],
    }
}

/// 根据 `shown_count` 生成一组配置编辑：
/// 先清除整个 `[tui].model_availability_nux` 表，再按模型名排序逐个写入计数。
pub fn model_availability_nux_count_edits(shown_count: &HashMap<String, u32>) -> Vec<ConfigEdit> {
    let mut shown_count_entries: Vec<_> = shown_count.iter().collect();
    // 按键排序，保证输出稳定。
    shown_count_entries.sort_unstable_by_key(|(left, _)| *left);

    let mut edits = vec![ConfigEdit::ClearPath {
        segments: vec!["tui".to_string(), "model_availability_nux".to_string()],
    }];
    for (model_slug, count) in shown_count_entries {
        edits.push(ConfigEdit::SetPath {
            segments: vec![
                "tui".to_string(),
                "model_availability_nux".to_string(),
                model_slug.clone(),
            ],
            value: value(i64::from(*count)),
        });
    }

    edits
}

/// 包装可变的 TOML 文档（配置文档）。
struct ConfigDocument {
    doc: DocumentMut,
}

/// 遍历模式：创建缺失的表，或仅遍历已存在的表。
#[derive(Copy, Clone)]
enum TraversalMode {
    Create,
    Existing,
}

impl ConfigDocument {
    /// 用给定的 TOML 文档构造配置文档。
    fn new(doc: DocumentMut) -> Self {
        Self { doc }
    }

    /// 应用一条配置编辑，返回是否发生了实际变更。
    fn apply(&mut self, edit: &ConfigEdit) -> anyhow::Result<bool> {
        match edit {
            // 设置模型与推理努力（None 表示清除该键）。
            ConfigEdit::SetModel { model, effort } => Ok({
                let mut mutated = false;
                mutated |= self.write_optional_value(
                    &["model"],
                    model.as_ref().map(|model_value| value(model_value.clone())),
                );
                mutated |= self.write_optional_value(
                    &["model_reasoning_effort"],
                    effort.as_ref().map(|effort| value(effort.to_string())),
                );
                mutated
            }),
            // 设置 service tier；保持旧式配置拼写（priority → fast）。
            ConfigEdit::SetServiceTier { service_tier } => Ok(self.write_optional_value(
                &["service_tier"],
                service_tier.as_ref().map(|service_tier| {
                    // 保持旧式配置拼写稳定：运行时使用 `priority`，但 config.toml 仍写为 `fast`。
                    let config_value = match ServiceTier::from_request_value(service_tier) {
                        Some(ServiceTier::Fast) => "fast",
                        Some(ServiceTier::Flex) => "flex",
                        None => service_tier.as_str(),
                    };
                    value(config_value)
                }),
            )),
            // 各类 notice 确认标志的写入。
            ConfigEdit::SetNoticeHideFullAccessWarning(acknowledged) => Ok(self.write_value(
                &[NOTICE_TABLE_KEY, "hide_full_access_warning"],
                value(*acknowledged),
            )),
            ConfigEdit::SetNoticeHideRateLimitModelNudge(acknowledged) => Ok(self.write_value(
                &[NOTICE_TABLE_KEY, "hide_rate_limit_model_nudge"],
                value(*acknowledged),
            )),
            ConfigEdit::SetNoticeHideModelMigrationPrompt(migration_config, acknowledged) => {
                Ok(self.write_value(
                    &[NOTICE_TABLE_KEY, migration_config.as_str()],
                    value(*acknowledged),
                ))
            }
            ConfigEdit::SetNoticeHideExternalConfigMigrationPromptHome(acknowledged) => Ok(self
                .write_value(
                    &[
                        NOTICE_TABLE_KEY,
                        "external_config_migration_prompts",
                        "home",
                    ],
                    value(*acknowledged),
                )),
            ConfigEdit::SetNoticeExternalConfigMigrationPromptHomeLastPromptedAt(timestamp) => {
                Ok(self.write_value(
                    &[
                        NOTICE_TABLE_KEY,
                        "external_config_migration_prompts",
                        "home_last_prompted_at",
                    ],
                    value(*timestamp),
                ))
            }
            ConfigEdit::SetNoticeHideExternalConfigMigrationPromptProject(
                project,
                acknowledged,
            ) => Ok(self.write_value(
                &[
                    NOTICE_TABLE_KEY,
                    "external_config_migration_prompts",
                    "projects",
                    project.as_str(),
                ],
                value(*acknowledged),
            )),
            ConfigEdit::SetNoticeExternalConfigMigrationPromptProjectLastPromptedAt(
                project,
                timestamp,
            ) => Ok(self.write_value(
                &[
                    NOTICE_TABLE_KEY,
                    "external_config_migration_prompts",
                    "project_last_prompted_at",
                    project.as_str(),
                ],
                value(*timestamp),
            )),
            // 记录已展示的模型迁移。
            ConfigEdit::RecordModelMigrationSeen { from, to } => Ok(self.write_value(
                &[NOTICE_TABLE_KEY, "model_migrations", from.as_str()],
                value(to.clone()),
            )),
            // 替换整个 MCP 服务器表。
            ConfigEdit::ReplaceMcpServers(servers) => self.replace_mcp_servers(servers),
            // 追加禁用的工具建议。
            ConfigEdit::AddToolSuggestDisabledTool(disabled_tool) => {
                Ok(self.add_tool_suggest_disabled_tool(disabled_tool))
            }
            // 按路径设置技能配置。
            ConfigEdit::SetSkillConfig { path, enabled } => {
                Ok(self.set_skill_config(SkillConfigSelector::Path(path.clone()), *enabled))
            }
            // 按名称设置技能配置。
            ConfigEdit::SetSkillConfigByName { name, enabled } => {
                Ok(self.set_skill_config(SkillConfigSelector::Name(name.clone()), *enabled))
            }
            // 启用/禁用 TUI 通知（存在自定义事件过滤器时报错）。
            ConfigEdit::SetTuiNotificationsEnabled { enabled } => {
                let segments = ["tui", "notifications"];
                let custom_filters = segments
                    .iter()
                    .try_fold(self.doc.as_item(), |item, segment| {
                        item.as_table_like()?.get(segment)
                    })
                    .and_then(TomlItem::as_array)
                    .is_some();
                if custom_filters {
                    anyhow::bail!(
                        "Event-specific notifications are configured. Edit those filters in the config file."
                    );
                }
                Ok(self.write_value(&segments, value(*enabled)))
            }
            // 在精确路径上设置值（结构化特性且目标是表时，写入其开关字段）。
            ConfigEdit::SetPath { segments, value } => {
                let mut path = Cow::Borrowed(segments.as_slice());
                if value.as_bool().is_some()
                    && let Some(toggle_field) = structured_feature_toggle_field(segments)
                {
                    // 若目标已是表（结构化特性），则改为写入其开关字段。
                    let mut existing = Some(self.doc.as_item());
                    for segment in segments {
                        existing = existing.and_then(|item| item.as_table_like()?.get(segment));
                    }
                    if existing.and_then(TomlItem::as_table_like).is_some() {
                        path.to_mut().push(toggle_field.to_string());
                    }
                }
                anyhow::ensure!(
                    self.insert(&path, value.clone()),
                    "could not set config path `{}`",
                    segments.join(".")
                );
                Ok(true)
            }
            // 关闭根异步消息 opt-in（保留单独的子代理设置）。
            ConfigEdit::DisableRootAsyncMessages => {
                let key = codex_features::Feature::SendMessageToUserAsync.key();
                if self
                    .doc
                    .get("features")
                    .and_then(|features| features.get(key))
                    .and_then(|feature| feature.get("subagents"))
                    .is_some()
                {
                    // 存在 subagents 子表：只写开关字段，保留子代理设置。
                    let toggle_field = codex_features::feature_toggle_field(key);
                    Ok(self.write_value(&["features", key, toggle_field], value(false)))
                } else {
                    // 否则直接清除该特性键。
                    Ok(self.clear(&["features", key]))
                }
            }
            // 清除精确路径上的值；特殊情况下（network_proxy 的 credential_broker/credentials）
            // 改为写入 enabled = false 以保留 broker 设置。
            ConfigEdit::ClearPath { segments } => {
                let preserves_broker_settings = is_structured_feature_path(segments)
                    && segments
                        .last()
                        .is_some_and(|feature| feature == "network_proxy")
                    && segments
                        .iter()
                        .try_fold(self.doc.as_item(), |item, segment| {
                            item.as_table_like()?.get(segment)
                        })
                        .and_then(TomlItem::as_table_like)
                        .is_some_and(|feature| {
                            feature.contains_key("credential_broker")
                                || feature.contains_key("credentials")
                        });
                if preserves_broker_settings {
                    // 保留 broker 设置：改为写 enabled = false。
                    let mut enabled_segments = segments.clone();
                    enabled_segments.push("enabled".to_string());
                    Ok(self.insert(&enabled_segments, value(false)))
                } else {
                    Ok(self.clear_owned(segments))
                }
            }
            // 设置项目信任级别（复用 config.rs 中已测试的逻辑）。
            ConfigEdit::SetProjectTrustLevel { path, level } => {
                // 委托给 config.rs 中的既有逻辑，确保表为显式表并保留迁移。
                crate::config::set_project_trust_level_inner(
                    &mut self.doc,
                    path.as_path(),
                    *level,
                )?;
                Ok(true)
            }
        }
    }

    /// 写入可选值：Some 则写入，None 则清除。
    fn write_optional_value(&mut self, segments: &[&str], value: Option<TomlItem>) -> bool {
        match value {
            Some(item) => self.write_value(segments, item),
            None => self.clear(segments),
        }
    }

    /// 将字符串切片路径转为 owned 并写入值。
    fn write_value(&mut self, segments: &[&str], value: TomlItem) -> bool {
        let resolved = segments
            .iter()
            .map(|segment| (*segment).to_string())
            .collect::<Vec<_>>();
        self.insert(&resolved, value)
    }

    /// 清除字符串切片路径上的值。
    fn clear(&mut self, segments: &[&str]) -> bool {
        let resolved = segments
            .iter()
            .map(|segment| (*segment).to_string())
            .collect::<Vec<_>>();
        self.remove(&resolved)
    }

    /// 在 `[tool_suggest].disabled_tools` 中追加一个禁用的工具建议（去重后写回）。
    fn add_tool_suggest_disabled_tool(&mut self, disabled_tool: &ToolSuggestDisabledTool) -> bool {
        let disabled_tools_item = self
            .doc
            .get("tool_suggest")
            .and_then(|item| item.as_table_like())
            .and_then(|table| table.get("disabled_tools"));
        // 从数组形式读取已有条目。
        let existing_from_array = disabled_tools_item
            .and_then(|item| item.as_value())
            .and_then(|value| value.as_array())
            .into_iter()
            .flat_map(|array| array.iter())
            .filter_map(document_helpers::parse_tool_suggest_disabled_tool);
        // 从表数组形式读取已有条目。
        let existing_from_tables = disabled_tools_item
            .and_then(|item| match item {
                TomlItem::ArrayOfTables(array) => Some(array),
                _ => None,
            })
            .into_iter()
            .flat_map(|array| array.iter())
            .filter_map(document_helpers::parse_tool_suggest_disabled_tool_table);

        // 合并、归一化并去重后写回。
        let mut seen = HashSet::new();
        let disabled_tools = existing_from_array
            .chain(existing_from_tables)
            .chain(std::iter::once(disabled_tool.clone()))
            .filter_map(|disabled_tool| disabled_tool.normalized())
            .filter(|disabled_tool| seen.insert(disabled_tool.clone()))
            .collect::<Vec<_>>();
        self.write_value(
            &["tool_suggest", "disabled_tools"],
            document_helpers::tool_suggest_disabled_tools_value(&disabled_tools),
        )
    }

    /// 清除 owned 字符串路径上的值。
    fn clear_owned(&mut self, segments: &[String]) -> bool {
        self.remove(segments)
    }

    /// 替换整个 `[mcp_servers]` 表。
    ///
    /// 处理：
    /// - 服务器为空：清除 `mcp_servers` 键；
    /// - 确保根表与 `mcp_servers` 表存在；
    /// - 删除不再出现的服务器键；
    /// - 对已存在为内联表的项，做内联表合并（保留装饰）；否则整体序列化替换；
    /// - 新服务器直接插入序列化结果。
    fn replace_mcp_servers(
        &mut self,
        servers: &BTreeMap<String, McpServerConfig>,
    ) -> anyhow::Result<bool> {
        if servers.is_empty() {
            return Ok(self.clear(&["mcp_servers"]));
        }

        let root = self.doc.as_table_mut();
        if !root.contains_key("mcp_servers") {
            root.insert(
                "mcp_servers",
                TomlItem::Table(document_helpers::new_implicit_table()),
            );
        }

        let Some(item) = root.get_mut("mcp_servers") else {
            return Ok(false);
        };

        if document_helpers::ensure_table_for_write(item).is_none() {
            *item = TomlItem::Table(document_helpers::new_implicit_table());
        }

        let Some(table) = item.as_table_mut() else {
            return Ok(false);
        };

        // 删除不在新集合中的服务器。
        let keys_to_remove: Vec<String> = table
            .iter()
            .map(|(key, _)| key.to_string())
            .filter(|key| !servers.contains_key(key.as_str()))
            .collect();

        for key in keys_to_remove {
            table.remove(&key);
        }

        // 逐个写入或合并服务器配置。
        for (name, config) in servers {
            if let Some(existing) = table.get_mut(name.as_str()) {
                if let TomlItem::Value(value) = existing
                    && let Some(inline) = value.as_inline_table_mut()
                {
                    // 已存在为内联表：合并（保留装饰）。
                    let replacement = document_helpers::serialize_mcp_server_inline(config)?;
                    document_helpers::merge_inline_table(inline, replacement);
                } else {
                    // 其他形式：整体替换为序列化结果。
                    *existing = document_helpers::serialize_mcp_server(config)?;
                }
            } else {
                // 新服务器：直接插入。
                table.insert(name, document_helpers::serialize_mcp_server(config)?);
            }
        }

        Ok(true)
    }

    /// 按名称或路径设置技能配置（`[[skills.config]]`）。
    ///
    /// 逻辑：
    /// - 归一化选择器（名称去空白；路径做规范路径）；
    /// - 名称为空则返回 false；
    /// - 逐层确保 `skills` / `skills.config` 存在（若仅清除而表不存在则直接返回 false）；
    /// - 在 `[[skills.config]]` 数组中查找匹配条目：
    ///   - `enabled = true`：移除匹配条目（若数组清空则移除 `config` 甚至 `skills` 表）；
    ///   - `enabled = false` 且已存在：更新该条目（写选择器 + `enabled = false`）；
    ///   - `enabled = false` 且不存在：追加新条目；
    /// - 返回是否发生变更。
    fn set_skill_config(&mut self, selector: SkillConfigSelector, enabled: bool) -> bool {
        // 归一化选择器。
        let selector = match selector {
            SkillConfigSelector::Name(name) => SkillConfigSelector::Name(name.trim().to_string()),
            SkillConfigSelector::Path(path) => {
                SkillConfigSelector::Path(PathBuf::from(normalize_skill_config_path(&path)))
            }
        };
        // 空名称无效。
        if matches!(&selector, SkillConfigSelector::Name(name) if name.is_empty()) {
            return false;
        }
        let mut remove_skills_table = false;
        let mut mutated = false;

        {
            let root = self.doc.as_table_mut();
            // 确保 skills 表存在。
            let skills_item = match root.get_mut("skills") {
                Some(item) => item,
                None => {
                    if enabled {
                        return false;
                    }
                    root.insert(
                        "skills",
                        TomlItem::Table(document_helpers::new_implicit_table()),
                    );
                    let Some(item) = root.get_mut("skills") else {
                        return false;
                    };
                    item
                }
            };

            if document_helpers::ensure_table_for_write(skills_item).is_none() {
                if enabled {
                    return false;
                }
                *skills_item = TomlItem::Table(document_helpers::new_implicit_table());
            }
            let Some(skills_table) = skills_item.as_table_mut() else {
                return false;
            };

            // 确保 skills.config 存在为表数组。
            let config_item = match skills_table.get_mut("config") {
                Some(item) => item,
                None => {
                    if enabled {
                        return false;
                    }
                    skills_table.insert("config", TomlItem::ArrayOfTables(ArrayOfTables::new()));
                    let Some(item) = skills_table.get_mut("config") else {
                        return false;
                    };
                    item
                }
            };

            if !matches!(config_item, TomlItem::ArrayOfTables(_)) {
                if enabled {
                    return false;
                }
                *config_item = TomlItem::ArrayOfTables(ArrayOfTables::new());
            }

            let TomlItem::ArrayOfTables(overrides) = config_item else {
                return false;
            };

            // 查找匹配条目。
            let existing_index = overrides.iter().enumerate().find_map(|(idx, table)| {
                skill_config_selector_from_table(table)
                    .filter(|value| value == &selector)
                    .map(|_| idx)
            });

            if enabled {
                // 启用：移除匹配条目。
                if let Some(index) = existing_index {
                    overrides.remove(index);
                    mutated = true;
                    if overrides.is_empty() {
                        skills_table.remove("config");
                        if skills_table.is_empty() {
                            remove_skills_table = true;
                        }
                    }
                }
            } else if let Some(index) = existing_index {
                // 禁用且已存在：更新该条目。
                for (idx, table) in overrides.iter_mut().enumerate() {
                    if idx == index {
                        write_skill_config_selector(table, &selector);
                        table["enabled"] = value(false);
                        mutated = true;
                        break;
                    }
                }
            } else {
                // 禁用且不存在：追加新条目。
                let mut entry = TomlTable::new();
                entry.set_implicit(false);
                write_skill_config_selector(&mut entry, &selector);
                entry["enabled"] = value(false);
                overrides.push(entry);
                mutated = true;
            }
        }

        // 若 skills 表已空，移除之。
        if remove_skills_table {
            let root = self.doc.as_table_mut();
            root.remove("skills");
        }

        mutated
    }

    /// 在给定路径上插入值（必要时创建父表，并保留已有装饰）。
    fn insert(&mut self, segments: &[String], value: TomlItem) -> bool {
        let Some((last, parents)) = segments.split_last() else {
            return false;
        };

        let Some(parent) = self.descend(parents, TraversalMode::Create) else {
            return false;
        };

        let mut value = value;
        if let Some(existing) = parent.get(last) {
            Self::preserve_decor(existing, &mut value);
        }
        parent[last] = value;
        true
    }

    /// 在给定路径上移除值。
    fn remove(&mut self, segments: &[String]) -> bool {
        let Some((last, parents)) = segments.split_last() else {
            return false;
        };

        let Some(parent) = self.descend(parents, TraversalMode::Existing) else {
            return false;
        };

        parent.remove(last).is_some()
    }

    /// 沿路径下降到目标父表。
    ///
    /// `Create` 模式：缺失的表会创建；若是布尔值且命中结构化特性路径，
    /// 会把布尔值转换为带开关字段的表。
    /// `Existing` 模式：仅遍历已存在的表（内联表会转换为表）。
    fn descend(&mut self, segments: &[String], mode: TraversalMode) -> Option<&mut TomlTable> {
        let mut current = self.doc.as_table_mut();

        for (index, segment) in segments.iter().enumerate() {
            match mode {
                TraversalMode::Create => {
                    if !current.contains_key(segment.as_str()) {
                        current.insert(
                            segment.as_str(),
                            TomlItem::Table(document_helpers::new_implicit_table()),
                        );
                    }

                    let item = current.get_mut(segment.as_str())?;
                    // 布尔值且命中结构化特性路径：转换为带开关字段的表。
                    if let Some(enabled) = item.as_bool()
                        && let Some(toggle_field) =
                            structured_feature_toggle_field(&segments[..=index])
                    {
                        let mut feature = document_helpers::new_implicit_table();
                        feature.insert(toggle_field, value(enabled));
                        *item = TomlItem::Table(feature);
                    }
                    current = document_helpers::ensure_table_for_write(item)?;
                }
                TraversalMode::Existing => {
                    let item = current.get_mut(segment.as_str())?;
                    current = document_helpers::ensure_table_for_read(item)?;
                }
            }
        }

        Some(current)
    }

    /// 保留既有项的装饰（空白/注释等），复制到替换项上。
    fn preserve_decor(existing: &TomlItem, replacement: &mut TomlItem) {
        match (existing, replacement) {
            (TomlItem::Table(existing_table), TomlItem::Table(replacement_table)) => {
                replacement_table
                    .decor_mut()
                    .clone_from(existing_table.decor());
                for (key, existing_item) in existing_table.iter() {
                    if let (Some(existing_key), Some(mut replacement_key)) =
                        (existing_table.key(key), replacement_table.key_mut(key))
                    {
                        replacement_key
                            .leaf_decor_mut()
                            .clone_from(existing_key.leaf_decor());
                        replacement_key
                            .dotted_decor_mut()
                            .clone_from(existing_key.dotted_decor());
                    }
                    if let Some(replacement_item) = replacement_table.get_mut(key) {
                        Self::preserve_decor(existing_item, replacement_item);
                    }
                }
            }
            (TomlItem::Value(existing_value), TomlItem::Value(replacement_value)) => {
                replacement_value
                    .decor_mut()
                    .clone_from(existing_value.decor());
            }
            _ => {}
        }
    }
}

/// 归一化技能配置路径（尽量做规范路径，失败则用原路径）。
fn normalize_skill_config_path(path: &Path) -> String {
    dunce::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

/// 从技能配置表中读取选择器（name 或 path，二者之一）。
fn skill_config_selector_from_table(table: &TomlTable) -> Option<SkillConfigSelector> {
    let path = table
        .get("path")
        .and_then(|item| item.as_str())
        .map(Path::new)
        .map(|path| SkillConfigSelector::Path(PathBuf::from(normalize_skill_config_path(path))));
    let name = table
        .get("name")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| SkillConfigSelector::Name(name.to_string()));

    // 必须且只能有 name 或 path 之一。
    match (path, name) {
        (Some(selector), None) | (None, Some(selector)) => Some(selector),
        _ => None,
    }
}

/// 将选择器写入技能配置表（name 与 path 互斥）。
fn write_skill_config_selector(table: &mut TomlTable, selector: &SkillConfigSelector) {
    match selector {
        SkillConfigSelector::Name(name) => {
            table.remove("path");
            table["name"] = value(name.clone());
        }
        SkillConfigSelector::Path(path) => {
            table.remove("name");
            table["path"] = value(path.to_string_lossy().to_string());
        }
    }
}

/// 以阻塞方式持久化配置编辑（写入 codex_home/config.toml）。
pub fn apply_blocking(codex_home: &Path, edits: &[ConfigEdit]) -> anyhow::Result<()> {
    let config_path = codex_home.join(CONFIG_TOML_FILE);
    apply_blocking_to_resolved_file(&config_path, edits)
}

/// 以阻塞方式把编辑应用到已解析的配置文件路径。
///
/// 流程：
/// 1. 无编辑则直接返回；
/// 2. 解析符号链接的读写路径，读取（或空）现有内容；
/// 3. 解析为 TOML 文档，逐条应用编辑；
/// 4. 若无实际变更则返回；
/// 5. 原子写入文件（写入失败附带路径上下文）。
fn apply_blocking_to_resolved_file(
    resolved_config_file: &Path,
    edits: &[ConfigEdit],
) -> anyhow::Result<()> {
    if edits.is_empty() {
        return Ok(());
    }

    // 解析符号链接的读写路径。
    let write_paths = resolve_symlink_write_paths(resolved_config_file)?;
    // 读取现有内容（不存在视为空）。
    let serialized = match write_paths.read_path {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(err.into()),
        },
        None => String::new(),
    };

    // 解析为 TOML 文档（空内容则新建）。
    let doc = if serialized.is_empty() {
        DocumentMut::new()
    } else {
        serialized.parse::<DocumentMut>()?
    };

    let mut document = ConfigDocument::new(doc);
    let mut mutated = false;

    // 逐条应用编辑。
    for edit in edits {
        mutated |= document.apply(edit)?;
    }

    // 无变更则跳过写入。
    if !mutated {
        return Ok(());
    }

    // 原子写入。
    write_atomically(&write_paths.write_path, &document.doc.to_string()).with_context(|| {
        format!(
            "failed to persist config at {}",
            write_paths.write_path.display()
        )
    })?;

    Ok(())
}

/// 流式构建器：批量收集配置编辑并以原子方式应用。
#[derive(Default)]
pub struct ConfigEditsBuilder {
    /// 目标配置文件路径。
    config_path: PathBuf,
    /// 待应用的编辑列表。
    edits: Vec<ConfigEdit>,
}

impl ConfigEditsBuilder {
    /// 以 codex_home 构造（目标为 codex_home/config.toml）。
    pub fn new(codex_home: &Path) -> Self {
        Self::for_config_path(&codex_home.join(CONFIG_TOML_FILE))
    }

    /// 以 Config 构造（优先使用其用户配置文件，否则回退到 codex_home/config.toml）。
    pub fn for_config(config: &crate::config::Config) -> Self {
        let config_path = config
            .config_layer_stack
            .get_user_config_file()
            .map(codex_utils_absolute_path::AbsolutePathBuf::to_path_buf)
            .unwrap_or_else(|| config.codex_home.join(CONFIG_TOML_FILE).to_path_buf());
        Self::for_config_path(&config_path)
    }

    /// 以指定配置文件路径构造。
    pub fn for_config_path(config_path: &Path) -> Self {
        Self {
            config_path: config_path.to_path_buf(),
            edits: Vec::new(),
        }
    }

    /// 添加设置模型与推理努力的编辑。
    pub fn set_model(mut self, model: Option<&str>, effort: Option<ReasoningEffort>) -> Self {
        self.edits.push(ConfigEdit::SetModel {
            model: model.map(ToOwned::to_owned),
            effort,
        });
        self
    }

    /// 添加设置 service tier 的编辑。
    pub fn set_service_tier(mut self, service_tier: Option<String>) -> Self {
        self.edits.push(ConfigEdit::SetServiceTier { service_tier });
        self
    }

    /// 添加切换“完全访问警告”确认标志的编辑。
    pub fn set_hide_full_access_warning(mut self, acknowledged: bool) -> Self {
        self.edits
            .push(ConfigEdit::SetNoticeHideFullAccessWarning(acknowledged));
        self
    }

    /// 添加切换“速率限制模型提示”确认标志的编辑。
    pub fn set_hide_rate_limit_model_nudge(mut self, acknowledged: bool) -> Self {
        self.edits
            .push(ConfigEdit::SetNoticeHideRateLimitModelNudge(acknowledged));
        self
    }

    /// 添加记录模型迁移已展示的编辑。
    pub fn record_model_migration_seen(mut self, from: &str, to: &str) -> Self {
        self.edits.push(ConfigEdit::RecordModelMigrationSeen {
            from: from.to_string(),
            to: to.to_string(),
        });
        self
    }

    /// 添加更新模型可用性提示计数的编辑（批量）。
    pub fn set_model_availability_nux_count(mut self, shown_count: &HashMap<String, u32>) -> Self {
        self.edits
            .extend(model_availability_nux_count_edits(shown_count));
        self
    }

    /// 添加替换 MCP 服务器表的编辑。
    pub fn replace_mcp_servers(mut self, servers: &BTreeMap<String, McpServerConfig>) -> Self {
        self.edits
            .push(ConfigEdit::ReplaceMcpServers(servers.clone()));
        self
    }

    /// 添加设置项目信任级别的编辑。
    pub fn set_project_trust_level<P: Into<PathBuf>>(
        mut self,
        project_path: P,
        trust_level: TrustLevel,
    ) -> Self {
        self.edits.push(ConfigEdit::SetProjectTrustLevel {
            path: project_path.into(),
            level: trust_level,
        });
        self
    }

    /// 按 key 启用或禁用 `[features]` 下的特性开关。
    ///
    /// 说明：
    /// - 禁用“默认关闭”的特性时，清除该键而非持久化 `false`，避免特性转正后仍被钉住；
    /// - 结构化特性可保留 `false` 开关以保留其他设置；
    /// - `multi_agent_v2` 禁用时写入 `enabled = false`；
    /// - `SendMessageToUserAsync` 的禁用走专门的 `DisableRootAsyncMessages`（保留子代理设置）。
    pub fn set_feature_enabled(mut self, key: &str, enabled: bool) -> Self {
        let mut segments = vec!["features".to_string(), key.to_string()];
        // multi_agent_v2 禁用：写 enabled 字段。
        if key == "multi_agent_v2" && !enabled {
            segments.push("enabled".to_string());
            self.edits.push(ConfigEdit::SetPath {
                segments,
                value: value(false),
            });
            return self;
        }
        // 判断是否为默认关闭的特性。
        let is_default_false_feature = FEATURES
            .iter()
            .find(|spec| spec.key == key)
            .is_some_and(|spec| !spec.default_enabled);
        if enabled || !is_default_false_feature {
            self.edits.push(ConfigEdit::SetPath {
                segments,
                value: value(enabled),
            });
        } else if key == codex_features::Feature::SendMessageToUserAsync.key() {
            self.edits.push(ConfigEdit::DisableRootAsyncMessages);
        } else {
            self.edits.push(ConfigEdit::ClearPath { segments });
        }
        self
    }

    /// 添加设置 Windows 沙箱模式的编辑。
    pub fn set_windows_sandbox_mode(mut self, mode: &str) -> Self {
        self.edits.push(ConfigEdit::SetPath {
            segments: vec!["windows".to_string(), "sandbox".to_string()],
            value: value(mode),
        });
        self
    }

    /// 添加设置实时麦克风（或清除）的编辑。
    pub fn set_realtime_microphone(mut self, microphone: Option<&str>) -> Self {
        let segments = vec!["audio".to_string(), "microphone".to_string()];
        match microphone {
            Some(microphone) => self.edits.push(ConfigEdit::SetPath {
                segments,
                value: value(microphone),
            }),
            None => self.edits.push(ConfigEdit::ClearPath { segments }),
        }
        self
    }

    /// 添加设置实时扬声器（或清除）的编辑。
    pub fn set_realtime_speaker(mut self, speaker: Option<&str>) -> Self {
        let segments = vec!["audio".to_string(), "speaker".to_string()];
        match speaker {
            Some(speaker) => self.edits.push(ConfigEdit::SetPath {
                segments,
                value: value(speaker),
            }),
            None => self.edits.push(ConfigEdit::ClearPath { segments }),
        }
        self
    }

    /// 添加设置实时语音（或清除）的编辑。
    pub fn set_realtime_voice(mut self, voice: Option<&str>) -> Self {
        let segments = vec!["realtime".to_string(), "voice".to_string()];
        match voice {
            Some(voice) => self.edits.push(ConfigEdit::SetPath {
                segments,
                value: value(voice),
            }),
            None => self.edits.push(ConfigEdit::ClearPath { segments }),
        }
        self
    }

    /// 添加清除旧式 Windows 沙箱特性键的编辑（三条）。
    pub fn clear_legacy_windows_sandbox_keys(mut self) -> Self {
        for key in [
            "experimental_windows_sandbox",
            "elevated_windows_sandbox",
            "enable_experimental_windows_sandbox",
        ] {
            let segments = vec!["features".to_string(), key.to_string()];
            self.edits.push(ConfigEdit::ClearPath { segments });
        }
        self
    }

    /// 添加设置会话选择器视图模式的编辑。
    pub fn set_session_picker_view(mut self, mode: SessionPickerViewMode) -> Self {
        self.edits.push(ConfigEdit::SetPath {
            segments: vec!["tui".to_string(), "session_picker_view".to_string()],
            value: value(mode.to_string()),
        });
        self
    }

    /// 添加设置恢复时 cwd 模式的编辑。
    pub fn set_resume_cwd(mut self, mode: ResumeCwdMode) -> Self {
        self.edits.push(ConfigEdit::SetPath {
            segments: vec!["tui".to_string(), "resume_cwd".to_string()],
            value: value(mode.as_str()),
        });
        self
    }

    /// 追加一批编辑。
    pub fn with_edits<I>(mut self, edits: I) -> Self
    where
        I: IntoIterator<Item = ConfigEdit>,
    {
        self.edits.extend(edits);
        self
    }

    /// 以阻塞方式应用编辑。
    pub fn apply_blocking(self) -> anyhow::Result<()> {
        apply_blocking_to_resolved_file(&self.config_path, &self.edits)
    }

    /// 以异步方式应用编辑（通过阻塞卸载到线程池）。
    pub async fn apply(self) -> anyhow::Result<()> {
        task::spawn_blocking(move || {
            apply_blocking_to_resolved_file(&self.config_path, &self.edits)
        })
        .await
        .context("config persistence task panicked")?
    }
}

#[cfg(test)]
#[path = "edit_tests.rs"]                            // 测试模块位于同目录的 edit_tests.rs
mod tests;