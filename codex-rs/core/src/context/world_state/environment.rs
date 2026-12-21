// 引入放置策略类型
use super::Placement;
// 引入上一节状态类型
use super::PreviousSectionState;
// 引入节转换类型
use super::SectionTransition;
// 引入世界状态节 trait
use super::WorldStateSection;
// 引入世界状态更新类型
use super::WorldStateUpdate;
// 引入世界状态更新内容类型
use super::WorldStateUpdateContent;
// 引入带上下文用户片段 trait
use crate::context::ContextualUserFragment;
// 引入文件系统上下文类型
use crate::context::environment_context::FileSystemContext;
// 引入文件系统格式类型
use crate::context::environment_context::FileSystemFormat;
// 引入网络上下文类型
use crate::context::environment_context::NetworkContext;
// 引入 XML 转义文本追加函数
use crate::context::environment_context::push_xml_escaped_text;
// 引入轮次环境快照类型
use crate::environment_selection::TurnEnvironmentSnapshot;
// 引入轮次环境状态类型
use crate::environment_selection::TurnEnvironmentState;
// 引入轮次上下文类型
use crate::session::turn_context::TurnContext;
// 引入 shell 类型枚举
use crate::shell::ShellType;
// 引入特性枚举
use codex_features::Feature;
// 引入代理路径类型
use codex_protocol::AgentPath;
// 引入内容条目类型
use codex_protocol::models::ContentItem;
// 引入内容条目种类类型
use codex_protocol::models::ContentItemKind;
// 引入输入文本构造函数
use codex_protocol::models::input_text;
// 引入网络访问类型
use codex_protocol::protocol::NetworkAccess;
// 引入错误上下文预算类型
use codex_utils_output_truncation::ErrorContextBudget;
// 引入路径 URI 类型
use codex_utils_path_uri::PathUri;
// 引入反序列化 trait
use serde::Deserialize;
// 引入序列化 trait
use serde::Serialize;
// 引入有序映射类型
use std::collections::BTreeMap;
// 引入路径类型
use std::path::Path;
// 引入路径缓冲类型
use std::path::PathBuf;
// 引入标准输入输出类型
use std::process::Stdio;
// 引入惰性静态初始化类型
use std::sync::LazyLock;
// 引入时长类型
use std::time::Duration;
// 引入 Tokio 命令类型
use tokio::process::Command;
// 引入 Tokio 互斥锁类型
use tokio::sync::Mutex;

// 缓存 PowerShell 版本查询结果的全局映射
static POWERSHELL_VERSIONS: LazyLock<Mutex<BTreeMap<PathBuf, Option<String>>>> =
    LazyLock::new(Mutex::default);

/// 对模型可见的环境值。
#[derive(Clone, Debug, Default)]
pub(crate) struct EnvironmentsState {
    // 环境 ID 到环境状态的映射
    environments: BTreeMap<String, EnvironmentState>,
    // 即使只有一个环境也按环境命名分组其规则
    per_environment: bool,
    // 可选的 shell 版本
    shell_version: Option<String>,
    // 可选的当前日期
    current_date: Option<String>,
    // 当前日期是否为 UTC
    current_date_is_utc: bool,
    // 可选时区
    timezone: Option<String>,
    // 可选网络上下文
    network: Option<NetworkContext>,
    // 可选文件系统上下文
    filesystem: Option<FileSystemContext>,
    // 可选子代理信息
    subagents: Option<String>,
}

// 环境状态实现块
impl EnvironmentsState {
    // 从轮次上下文与环境快照异步构造状态
    pub(crate) async fn from_turn_context_with_environments(
        turn_context: &TurnContext,
        environments: &TurnEnvironmentSnapshot,
        current_date: Option<String>,
    ) -> Self {
        // 判断是否启用按环境分组上下文特性
        let per_environment = turn_context
            .config
            .features
            .enabled(Feature::PerEnvironmentContext);
        // 按特性选择紧凑或完整文件系统格式
        let filesystem_format = if turn_context
            .config
            .features
            .enabled(Feature::CompactFilesystemContext)
        {
            FileSystemFormat::Compact
        } else {
            FileSystemFormat::Full
        };
        // 启用 PowerShell 版本特性且本地唯一环境为 PowerShell 时查询版本
        let shell_version = if turn_context
            .config
            .features
            .enabled(Feature::PowerShellShellVersion)
            && let Some(environment) = environments.single_local_environment()
            && let Some(shell) = environment.shell.as_ref()
            && shell.shell_type == ShellType::PowerShell
        {
            powershell_version(&shell.shell_path).await
        } else {
            None
        };
        Self {
            environments: environment_states(environments, per_environment, filesystem_format),
            per_environment,
            shell_version,
            // 启用 UTC 特性且提供了日期时视为 UTC 日期
            current_date_is_utc: current_date.is_some()
                && turn_context
                    .config
                    .features
                    .enabled(Feature::UtcEnvironmentDate),
            current_date,
            // 仅当配置允许包含环境上下文时间时保留时区
            timezone: turn_context
                .timezone
                .clone()
                .filter(|_| turn_context.config.include_environment_context_time),
            network: network_from_turn_context(turn_context),
            // 非按环境分组时为主环境生成全局文件系统上下文
            filesystem: environments
                .primary()
                .filter(|_| !per_environment)
                .map(|environment| {
                    FileSystemContext::from_permission_profile(
                        environment.permission_profile(),
                        environment.workspace_roots(),
                        filesystem_format,
                    )
                }),
            subagents: None,
        }
    }

    // 附加子代理信息（非空时设置）
    pub(crate) fn with_subagents(mut self, subagents: String) -> Self {
        if !subagents.is_empty() {
            self.subagents = Some(subagents);
        }
        self
    }

    // 渲染网络上下文，按环境分组模式用线程级标签包裹
    fn rendered_network(&self) -> Option<String> {
        self.network.as_ref().map(|network| {
            let network = network.render();
            if self.per_environment {
                // 该共享列表不含各环境自身的域名限制
                format!("<thread_network_requirements>{network}</thread_network_requirements>")
            } else {
                network
            }
        })
    }

    // 渲染完整环境上下文
    fn rendered_full(&self) -> RenderedEnvironments {
        RenderedEnvironments {
            // 所有环境都以当前状态纳入更新
            updates: self
                .environments
                .iter()
                .map(|(id, environment)| {
                    (id.clone(), EnvironmentUpdate::Current(environment.clone()))
                })
                .collect(),
            legacy_single: !self.per_environment && is_legacy_single(&self.environments),
            include_primary: self.environments.len() > 1,
            shell_version: self.shell_version.clone(),
            shell_version_removed: false,
            current_date: self.current_date.clone(),
            current_date_removed: false,
            current_date_is_utc: self.current_date_is_utc,
            timezone: self.timezone.clone(),
            network: self.rendered_network(),
            filesystem: self.filesystem.clone(),
            subagents: self.subagents.clone(),
        }
    }
}

// 为环境状态实现世界状态节 trait
impl WorldStateSection for EnvironmentsState {
    // 节标识常量
    const ID: &'static str = "environments";
    // 快照类型
    type Snapshot = EnvironmentsSnapshot;

    // 渲染与上一快照的差异，仅输出变化的环境与上下文值
    fn render_diff(
        &self,
        previous: PreviousSectionState<'_, Self::Snapshot>,
    ) -> SectionTransition<Self::Snapshot> {
        // 构造当前快照
        let current = EnvironmentsSnapshot {
            per_environment: self.per_environment,
            environments: self
                .environments
                .iter()
                .map(|(id, environment)| {
                    (
                        id.clone(),
                        EnvironmentSnapshot {
                            cwd: environment.cwd.inferred_native_path_string(),
                            status: environment.status,
                            error: environment.error.clone(),
                            shell: environment.shell.clone(),
                            is_primary: self.environments.len() > 1 && environment.is_primary,
                            filesystem: environment.filesystem.clone(),
                            network_access: environment.network_access,
                        },
                    )
                })
                .collect(),
            shell_version: self.shell_version.clone(),
            current_date: self.current_date.clone(),
            current_date_is_utc: self.current_date_is_utc,
            timezone: self.timezone.clone(),
            network: self.rendered_network(),
            filesystem: self.filesystem.as_ref().map(FileSystemContext::render),
            subagents: self.subagents.clone(),
        };
        // 无上一快照时使用默认空快照
        let empty = EnvironmentsSnapshot::default();
        let previous = match previous {
            PreviousSectionState::Known(previous) => previous,
            PreviousSectionState::Absent | PreviousSectionState::Unknown => &empty,
        };
        // 判断 shell 版本是否新增
        let shell_version_added =
            current.shell_version.is_some() && previous.shell_version.is_none();
        // 判断按环境分组格式是否变化
        let format_changed = current.per_environment != previous.per_environment;
        // 判断轮次上下文级值是否变化
        let turn_context_values_changed = format_changed
            || current.shell_version != previous.shell_version
            || current.current_date != previous.current_date
            || current.current_date_is_utc != previous.current_date_is_utc
            || current.timezone != previous.timezone
            || current.network != previous.network
            || current.filesystem != previous.filesystem;
        // 判断当前与上一快照是否存在多环境
        let multiple_environments = self.environments.len() > 1;
        let previous_multiple_environments = previous.environments.len() > 1;
        // 过滤出需要更新的环境
        let mut updates = self
            .environments
            .iter()
            .filter(|(id, _)| {
                let environment = &current.environments[*id];
                previous.environments.get(*id).is_none_or(|previous| {
                    format_changed
                        || multiple_environments != previous_multiple_environments
                        || (shell_version_added && previous.shell.is_none())
                        || !environment.has_same_diff_value(previous)
                })
            })
            .map(|(id, environment)| (id.clone(), EnvironmentUpdate::Current(environment.clone())))
            .collect::<BTreeMap<_, _>>();
        // 之前存在而当前缺失的环境标记为不可用
        updates.extend(
            previous
                .environments
                .keys()
                .filter(|id| !self.environments.contains_key(*id))
                .map(|id| (id.clone(), EnvironmentUpdate::Unavailable)),
        );
        // 判断是否可采用旧版单环境简写形式
        let legacy_single = !self.per_environment
            && is_legacy_single(&self.environments)
            && updates
                .values()
                .all(|update| matches!(update, EnvironmentUpdate::Current(_)));
        // 有更新或上下文值变化时构造可合并片段
        let fragment = (!updates.is_empty() || turn_context_values_changed).then(|| {
            let environment = Box::new(RenderedEnvironments {
                updates,
                legacy_single,
                include_primary: multiple_environments || previous_multiple_environments,
                shell_version: self.shell_version.clone(),
                shell_version_removed: self.shell_version.is_none()
                    && previous.shell_version.is_some(),
                current_date: self.current_date.clone(),
                current_date_removed: self.current_date.is_none()
                    && previous.current_date.is_some(),
                current_date_is_utc: if self.current_date.is_some() {
                    self.current_date_is_utc
                } else {
                    previous.current_date_is_utc
                },
                timezone: self.timezone.clone(),
                network: self.rendered_network(),
                filesystem: self.filesystem.clone(),
                subagents: self.subagents.clone(),
            });
            WorldStateUpdate {
                placement: Placement::Mergeable,
                content: WorldStateUpdateContent::Environment(environment),
            }
        });
        (Some(current), fragment.into_iter().collect())
    }
}

// 为环境状态实现带上下文用户片段 trait
impl ContextualUserFragment for EnvironmentsState {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("environments.environment_context".to_string())
    }

    // 返回角色为 user
    fn role(&self) -> &'static str {
        "user"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回环境上下文的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        environment_context_markers()
    }

    // 返回完整渲染的正文内容
    fn body(&self) -> ContentItem {
        self.rendered_full().body()
    }
}

// 渲染后的环境信息结构
pub(crate) struct RenderedEnvironments {
    // 环境 ID 到更新内容的映射
    updates: BTreeMap<String, EnvironmentUpdate>,
    // 是否使用旧版单环境简写
    legacy_single: bool,
    // 是否输出 primary 属性
    include_primary: bool,
    // 可选的 shell 版本
    shell_version: Option<String>,
    // shell 版本是否已被移除
    shell_version_removed: bool,
    // 可选的当前日期
    current_date: Option<String>,
    // 当前日期是否已被移除
    current_date_removed: bool,
    // 当前日期是否为 UTC
    current_date_is_utc: bool,
    // 可选时区
    timezone: Option<String>,
    // 可选渲染后的网络文本
    network: Option<String>,
    // 可选文件系统上下文
    filesystem: Option<FileSystemContext>,
    // 可选子代理信息
    pub(crate) subagents: Option<String>,
}

// 环境更新项枚举
enum EnvironmentUpdate {
    // 当前状态
    Current(EnvironmentState),
    // 不可用
    Unavailable,
}

// 为渲染后的环境信息实现带上下文用户片段 trait
impl ContextualUserFragment for RenderedEnvironments {
    // 返回内容条目种类
    fn content_kind(&self) -> ContentItemKind {
        ContentItemKind("environments.environment_context".to_string())
    }

    // 返回角色为 user
    fn role(&self) -> &'static str {
        "user"
    }

    // 返回本片段使用的标记
    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    // 返回环境上下文的类型标记
    fn type_markers() -> (&'static str, &'static str) {
        environment_context_markers()
    }

    // 生成环境上下文的 XML 正文
    fn body(&self) -> ContentItem {
        // 正文以换行开头
        let mut rendered = "\n".to_string();
        if self.legacy_single {
            // 旧版单环境时直接输出环境值
            if let Some(EnvironmentUpdate::Current(environment)) = self.updates.values().next() {
                push_environment_values(&mut rendered, environment, "  ");
            }
        } else if !self.updates.is_empty() {
            // 多环境时用 environments 节点包裹各环境
            rendered.push_str("  <environments>\n");
            for (id, update) in &self.updates {
                match update {
                    EnvironmentUpdate::Current(environment) => {
                        rendered.push_str("    <environment id=\"");
                        push_xml_escaped_text(&mut rendered, id);
                        rendered.push('"');
                        // 多环境时输出 primary 属性
                        if self.include_primary {
                            rendered.push_str(if environment.is_primary {
                                " primary=\"true\""
                            } else {
                                " primary=\"false\""
                            });
                        }
                        rendered.push_str(">\n");
                        push_environment_values(&mut rendered, environment, "      ");
                        rendered.push_str("    </environment>\n");
                    }
                    // 不可用环境输出自闭合标签
                    EnvironmentUpdate::Unavailable => {
                        rendered.push_str("    <environment id=\"");
                        push_xml_escaped_text(&mut rendered, id);
                        rendered.push_str("\" status=\"unavailable\" />\n");
                    }
                }
            }
            rendered.push_str("  </environments>\n");
        }
        // 输出 shell 版本或不可用标记
        if self.shell_version_removed {
            rendered.push_str("  <shell_version status=\"unavailable\" />\n");
        } else {
            let shell_version = self.shell_version.as_deref();
            push_optional_element(&mut rendered, "shell_version", shell_version);
        }
        // 按是否 UTC 选择日期元素名
        let date_element = if self.current_date_is_utc {
            "current_date_utc"
        } else {
            "current_date"
        };
        // 输出日期或不可用标记
        if self.current_date_removed {
            rendered.push_str(&format!("  <{date_element} status=\"unavailable\" />\n"));
        } else {
            push_optional_element(&mut rendered, date_element, self.current_date.as_deref());
        }
        // 输出时区元素
        push_optional_element(&mut rendered, "timezone", self.timezone.as_deref());
        // 输出网络上下文
        if let Some(network) = &self.network {
            rendered.push_str("  ");
            rendered.push_str(network);
            rendered.push('\n');
        }
        // 输出文件系统上下文
        if let Some(filesystem) = &self.filesystem {
            rendered.push_str("  ");
            rendered.push_str(&filesystem.render());
            rendered.push('\n');
        }
        // 输出子代理信息
        if let Some(subagents) = &self.subagents {
            rendered.push_str("  <subagents>\n");
            for line in subagents.lines() {
                rendered.push_str("    ");
                rendered.push_str(line);
                rendered.push('\n');
            }
            rendered.push_str("  </subagents>\n");
        }
        input_text(rendered)
    }
}

// 追加单个环境的各字段值
fn push_environment_values(rendered: &mut String, environment: &EnvironmentState, indent: &str) {
    rendered.push_str(indent);
    rendered.push_str("<cwd>");
    push_xml_escaped_text(rendered, &environment.cwd.inferred_native_path_string());
    rendered.push_str("</cwd>\n");
    // 环境启动中时输出状态
    if environment.status == EnvironmentStatus::Starting {
        rendered.push_str(indent);
        rendered.push_str("<status>starting</status>\n");
    }
    // 环境失败时输出状态
    if environment.status == EnvironmentStatus::Failed {
        rendered.push_str(indent);
        rendered.push_str("<status>failed</status>\n");
    }
    // 有错误时输出错误内容
    if let Some(error) = &environment.error {
        rendered.push_str(indent);
        rendered.push_str("<error>");
        push_xml_escaped_text(rendered, error);
        rendered.push_str("</error>\n");
    }
    // 有 shell 时输出 shell 名称
    if let Some(shell) = &environment.shell {
        rendered.push_str(indent);
        rendered.push_str("<shell>");
        push_xml_escaped_text(rendered, shell);
        rendered.push_str("</shell>\n");
    }
    // 有网络访问设置时输出 network 节点
    if let Some(access) = environment.network_access {
        rendered.push_str(indent);
        rendered.push_str(&format!("<network access=\"{access}\" />\n"));
    }
    // 有文件系统信息时输出
    if let Some(filesystem) = &environment.filesystem {
        rendered.push_str(indent);
        rendered.push_str(filesystem);
        rendered.push('\n');
    }
}

// 追加可选元素：有值时输出带 XML 转义的标签
fn push_optional_element(rendered: &mut String, name: &str, value: Option<&str>) {
    let Some(value) = value else {
        return;
    };
    rendered.push_str("  <");
    rendered.push_str(name);
    rendered.push('>');
    push_xml_escaped_text(rendered, value);
    rendered.push_str("</");
    rendered.push_str(name);
    rendered.push_str(">\n");
}

// 单个环境的状态
#[derive(Clone, Debug, PartialEq, Eq)]
struct EnvironmentState {
    // 当前工作目录
    cwd: PathUri,
    // 环境状态
    status: EnvironmentStatus,
    // 可选 shell 名称
    shell: Option<String>,
    // 可选错误信息
    error: Option<String>,
    // 是否为主环境
    is_primary: bool,
    // 可选渲染后的文件系统信息
    filesystem: Option<String>,
    // 可选网络访问设置
    network_access: Option<NetworkAccess>,
}

// 环境快照结构
#[derive(Default, Deserialize, Serialize)]
pub(crate) struct EnvironmentsSnapshot {
    // 环境 ID 到环境快照的映射
    environments: BTreeMap<String, EnvironmentSnapshot>,
    // 是否按环境分组
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    per_environment: bool,
    // 可选 shell 版本
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shell_version: Option<String>,
    // 可选当前日期
    current_date: Option<String>,
    // 时间基准变化时即使日期相同也需发出更新
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    current_date_is_utc: bool,
    // 可选时区
    timezone: Option<String>,
    // 可选网络文本
    network: Option<String>,
    // 可选文件系统文本
    filesystem: Option<String>,
    // 可选子代理信息
    subagents: Option<String>,
}

// 单个环境的快照
#[derive(Deserialize, Serialize)]
struct EnvironmentSnapshot {
    // 工作目录字符串
    cwd: String,
    // 环境状态
    status: EnvironmentStatus,
    // 可选 shell 名称
    shell: Option<String>,
    // 可选错误信息
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    // 是否为主环境
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_primary: bool,
    // 可选文件系统信息
    #[serde(default, skip_serializing_if = "Option::is_none")]
    filesystem: Option<String>,
    // 可选网络访问设置
    #[serde(default, skip_serializing_if = "Option::is_none")]
    network_access: Option<NetworkAccess>,
}

// 环境快照的差异比较实现
impl EnvironmentSnapshot {
    // 判断两个环境快照的差异相关值是否相同
    fn has_same_diff_value(&self, other: &Self) -> bool {
        self.cwd == other.cwd
            && self.status == other.status
            && self.error == other.error
            && self.is_primary == other.is_primary
            && self.filesystem == other.filesystem
            && self.network_access == other.network_access
            && self
                .shell
                .as_ref()
                .zip(other.shell.as_ref())
                .is_none_or(|(current, previous)| current == previous)
    }
}

// 环境状态枚举
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum EnvironmentStatus {
    // 启动中
    Starting,
    // 可用
    Available,
    // 失败
    Failed,
}

// 查询并缓存 PowerShell 主次版本号
async fn powershell_version(shell_path: &Path) -> Option<String> {
    // 命中缓存时直接返回
    if let Some(version) = {
        let versions = POWERSHELL_VERSIONS.lock().await;
        versions.get(shell_path).cloned()
    } {
        return version;
    }

    // 构造 PowerShell 版本查询命令
    let mut command = Command::new(shell_path);
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$PSVersionTable.PSVersion.ToString()",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    // Windows 下隐藏控制台窗口
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    // 带超时执行命令并解析主次版本号
    let version = tokio::time::timeout(Duration::from_secs(2), command.output())
        .await
        .ok()
        .and_then(Result::ok)
        .filter(|output| output.status.success() && output.stdout.len() <= 64)
        .and_then(|output| {
            let mut components = std::str::from_utf8(&output.stdout).ok()?.trim().split('.');
            let major = components.next()?.parse::<u16>().ok()?;
            let minor = components.next()?.parse::<u16>().ok()?;
            Some(format!("{major}.{minor}"))
        });
    // 缓存查询结果
    POWERSHELL_VERSIONS
        .lock()
        .await
        .insert(shell_path.to_owned(), version.clone());
    version
}

// 将轮次环境快照转换为环境状态映射
fn environment_states(
    snapshot: &TurnEnvironmentSnapshot,
    per_environment: bool,
    filesystem_format: FileSystemFormat,
) -> BTreeMap<String, EnvironmentState> {
    // 逐个转换可用环境，首项标记为主环境
    let mut environments = snapshot
        .turn_environments()
        .enumerate()
        .map(|(index, environment)| {
            (
                environment.selection.environment_id.clone(),
                EnvironmentState {
                    cwd: environment.cwd().clone(),
                    status: EnvironmentStatus::Available,
                    error: None,
                    shell: environment
                        .shell
                        .as_ref()
                        .map(|shell| shell.name().to_string()),
                    is_primary: index == 0,
                    // 这些是该捕获环境自身的规则，而非主环境的默认值
                    filesystem: per_environment.then(|| {
                        FileSystemContext::from_permission_profile(
                            environment.permission_profile(),
                            environment.workspace_roots(),
                            filesystem_format,
                        )
                        .render()
                    }),
                    // 按环境分组时根据网络沙箱策略生成网络访问设置
                    network_access: per_environment.then(|| {
                        if environment
                            .permission_profile()
                            .network_sandbox_policy()
                            .is_enabled()
                        {
                            NetworkAccess::Enabled
                        } else {
                            NetworkAccess::Restricted
                        }
                    }),
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    // 插入启动中的环境
    for environment in snapshot.starting() {
        environments
            .entry(environment.selection.environment_id.clone())
            .or_insert_with(|| EnvironmentState {
                cwd: environment.selection.cwd.clone(),
                status: EnvironmentStatus::Starting,
                error: None,
                shell: None,
                is_primary: false,
                filesystem: None,
                network_access: None,
            });
    }
    // 插入失败的环境，错误文本受预算限制
    let mut error_budget = ErrorContextBudget::default();
    for environment in &snapshot.environments {
        if let TurnEnvironmentState::Failed {
            selection, error, ..
        } = environment
        {
            let detail = error_budget.take(error);
            environments.insert(
                selection.environment_id.clone(),
                EnvironmentState {
                    cwd: selection.cwd.clone(),
                    status: EnvironmentStatus::Failed,
                    shell: None,
                    error: (!detail.is_empty()).then(|| detail.to_owned()),
                    is_primary: false,
                    filesystem: None,
                    network_access: None,
                },
            );
        }
    }
    environments
}

// 判断是否可用旧版单环境简写形式
fn is_legacy_single(environments: &BTreeMap<String, EnvironmentState>) -> bool {
    environments.len() == 1
        && environments
            .values()
            .all(|environment| environment.status == EnvironmentStatus::Available)
}

// 返回环境上下文的起止标记
fn environment_context_markers() -> (&'static str, &'static str) {
    (
        codex_protocol::protocol::ENVIRONMENT_CONTEXT_OPEN_TAG,
        codex_protocol::protocol::ENVIRONMENT_CONTEXT_CLOSE_TAG,
    )
}

// 从轮次上下文的需求配置构造网络上下文
fn network_from_turn_context(turn_context: &TurnContext) -> Option<NetworkContext> {
    // 无网络需求时返回 None
    let network = turn_context
        .config
        .config_layer_stack
        .requirements()
        .network
        .as_ref()?;

    // 用允许与拒绝域名列表构造网络上下文
    Some(NetworkContext::new(
        network
            .domains
            .as_ref()
            .and_then(codex_config::NetworkDomainPermissionsToml::allowed_domains)
            .unwrap_or_default(),
        network
            .domains
            .as_ref()
            .and_then(codex_config::NetworkDomainPermissionsToml::denied_domains)
            .unwrap_or_default(),
    ))
}

// 测试模块：环境测试
#[cfg(test)]
#[path = "environment_tests.rs"]
mod tests;

// 测试模块：环境渲染测试
#[cfg(test)]
#[path = "environment_render_tests.rs"]
mod render_tests;

// 格式化代理路径列表为 XML 片段，限制数量与字节数
pub(crate) fn format_agent_paths(paths: impl Iterator<Item = AgentPath>) -> String {
    // 代理数量上限
    const MAX_AGENTS: usize = 8;
    // 总字节数上限
    const MAX_BYTES: usize = 1_024;
    let mut lines = Vec::new();
    // 已渲染字节数，含外层标签
    let mut rendered_bytes = "  <subagents>\n  </subagents>\n".len();
    for path in paths {
        // 达到数量上限时停止
        if lines.len() == MAX_AGENTS {
            break;
        }
        // 为每个代理生成自闭合标签行
        let line = format!(r#"<agent name="{path}" />"#);
        let line_bytes = "    \n".len() + line.len();
        // 未超出字节预算时纳入结果
        if rendered_bytes + line_bytes <= MAX_BYTES {
            rendered_bytes += line_bytes;
            lines.push(line);
        }
    }
    lines.join("\n")
}