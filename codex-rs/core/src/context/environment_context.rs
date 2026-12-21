// 引入托管文件系统权限类型
use codex_protocol::models::ManagedFileSystemPermissions;
// 引入权限配置文件类型
use codex_protocol::models::PermissionProfile;
// 引入文件系统访问模式类型
use codex_protocol::permissions::FileSystemAccessMode;
// 引入文件系统路径类型
use codex_protocol::permissions::FileSystemPath;
// 引入文件系统沙箱条目类型
use codex_protocol::permissions::FileSystemSandboxEntry;
// 引入文件系统特殊路径类型
use codex_protocol::permissions::FileSystemSpecialPath;
// 引入受保护元数据路径名常量
use codex_protocol::permissions::PROTECTED_METADATA_PATH_NAMES;
// 引入路径 URI 类型
use codex_utils_path_uri::PathUri;
// 引入哈希集合类型
use std::collections::HashSet;

// 文件系统渲染格式枚举
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileSystemFormat {
    // 完整格式
    Full,
    // 紧凑格式
    Compact,
}

// 文件系统上下文，持有格式、工作区根与权限配置
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileSystemContext {
    // 渲染格式
    format: FileSystemFormat,
    // 工作区根目录字符串列表
    workspace_roots: Vec<String>,
    // 文件系统权限配置上下文
    permission_profile: FileSystemPermissionProfileContext,
}

// 文件系统权限配置上下文枚举
#[derive(Debug, Clone, PartialEq, Eq)]
enum FileSystemPermissionProfileContext {
    // 托管权限
    Managed(ManagedFileSystemContext),
    // 禁用沙箱
    Disabled,
    // 外部沙箱
    External,
}

// 托管文件系统上下文枚举
#[derive(Debug, Clone, PartialEq, Eq)]
enum ManagedFileSystemContext {
    // 受限条目与可选的 glob 扫描深度
    Restricted {
        // 沙箱条目列表
        entries: Vec<FileSystemSandboxEntry>,
        // 可选的 glob 扫描最大深度
        glob_scan_max_depth: Option<usize>,
    },
    // 不受限
    Unrestricted,
}

// 文件系统上下文实现块
impl FileSystemContext {
    // 从权限配置文件、工作区根与渲染格式构造上下文
    pub(super) fn from_permission_profile(
        permission_profile: &PermissionProfile,
        workspace_roots: &[PathUri],
        format: FileSystemFormat,
    ) -> Self {
        // 先按工作区根实例化权限配置文件中的项目根符号
        let permission_profile = permission_profile
            .clone()
            .materialize_project_roots_with_path_uris(workspace_roots);
        // 将工作区根转为原生路径字符串
        let workspace_roots = workspace_roots
            .iter()
            .map(PathUri::inferred_native_path_string)
            .collect();
        // 按权限配置文件种类构造权限上下文
        let permission_profile = match permission_profile {
            PermissionProfile::Managed { file_system, .. } => {
                FileSystemPermissionProfileContext::Managed(ManagedFileSystemContext::from(
                    file_system,
                ))
            }
            PermissionProfile::Disabled => FileSystemPermissionProfileContext::Disabled,
            PermissionProfile::External { .. } => FileSystemPermissionProfileContext::External,
        };
        Self {
            format,
            workspace_roots,
            permission_profile,
        }
    }

    // 渲染文件系统上下文为 XML 文本
    pub(super) fn render(&self) -> String {
        // 紧凑格式且受限条目无 glob 扫描深度时尝试紧凑渲染
        if self.format == FileSystemFormat::Compact
            && let FileSystemPermissionProfileContext::Managed(
                ManagedFileSystemContext::Restricted {
                    entries,
                    glob_scan_max_depth: None,
                },
            ) = &self.permission_profile
            && let Some(compact) = render_compact_filesystem(&self.workspace_roots, entries)
        {
            return compact;
        }

        // 否则按完整格式渲染
        let mut rendered = "<filesystem>".to_string();
        // 有工作区根时输出其列表
        if !self.workspace_roots.is_empty() {
            rendered.push_str("<workspace_roots>");
            for root in &self.workspace_roots {
                push_text_element(&mut rendered, "root", root);
            }
            rendered.push_str("</workspace_roots>");
        }
        // 渲染权限配置部分
        self.permission_profile.render(&mut rendered);
        rendered.push_str("</filesystem>");
        rendered
    }
}

// 从托管文件系统权限构造托管文件系统上下文
impl From<ManagedFileSystemPermissions> for ManagedFileSystemContext {
    fn from(file_system: ManagedFileSystemPermissions) -> Self {
        match file_system {
            ManagedFileSystemPermissions::Restricted {
                mut entries,
                glob_scan_max_depth,
            } => {
                // 去重条目并转换扫描深度
                dedupe_file_system_entries(&mut entries);
                Self::Restricted {
                    entries,
                    glob_scan_max_depth: glob_scan_max_depth.map(usize::from),
                }
            }
            ManagedFileSystemPermissions::Unrestricted => Self::Unrestricted,
        }
    }
}

// 文件系统权限配置上下文渲染实现
impl FileSystemPermissionProfileContext {
    // 按权限种类追加对应的 permission_profile 元素
    fn render(&self, rendered: &mut String) {
        match self {
            Self::Managed(file_system) => {
                rendered.push_str("<permission_profile type=\"managed\">");
                file_system.render(rendered);
                rendered.push_str("</permission_profile>");
            }
            Self::Disabled => {
                rendered.push_str(
                    "<permission_profile type=\"disabled\"><file_system type=\"unrestricted\" /></permission_profile>",
                );
            }
            Self::External => {
                rendered.push_str(
                    "<permission_profile type=\"external\"><file_system type=\"external\" /></permission_profile>",
                );
            }
        }
    }
}

// 托管文件系统上下文渲染实现
impl ManagedFileSystemContext {
    // 按受限或不受限情况追加 file_system 元素
    fn render(&self, rendered: &mut String) {
        match self {
            Self::Restricted {
                entries,
                glob_scan_max_depth,
            } => {
                // 无条目且无扫描深度时输出自闭合标签
                if entries.is_empty() && glob_scan_max_depth.is_none() {
                    rendered.push_str("<file_system type=\"restricted\" />");
                    return;
                }

                rendered.push_str("<file_system type=\"restricted\"");
                // 有扫描深度时输出对应属性
                if let Some(glob_scan_max_depth) = glob_scan_max_depth {
                    rendered.push_str(&format!(" glob_scan_max_depth=\"{glob_scan_max_depth}\""));
                }
                rendered.push('>');
                // 逐条渲染沙箱条目
                for entry in entries {
                    render_file_system_entry(rendered, entry);
                }
                rendered.push_str("</file_system>");
            }
            Self::Unrestricted => {
                rendered.push_str("<file_system type=\"unrestricted\" />");
            }
        }
    }
}

/// 仅当每个字面可写路径都恰好拥有相同的生成只读子项时，
/// 才以紧凑形式描述工作区写配置文件；其他任何规则都需要完整列表。
fn render_compact_filesystem(
    workspace_roots: &[String],
    entries: &[FileSystemSandboxEntry],
) -> Option<String> {
    // 工作区根为空或条目数不足时无法紧凑渲染
    if workspace_roots.is_empty() || entries.len() < 2 * (1 + PROTECTED_METADATA_PATH_NAMES.len()) {
        return None;
    }

    let mut read_root = false;
    let mut temp_grants = Vec::new();
    let mut writes = Vec::new();
    let mut reads = HashSet::new();
    // 逐条归类条目，遇到无法紧凑表达的情况直接放弃
    for entry in entries {
        match (&entry.path, entry.access) {
            (
                FileSystemPath::Special {
                    value: FileSystemSpecialPath::Root,
                },
                FileSystemAccessMode::Read,
            ) => read_root = true,
            (FileSystemPath::Special { value }, FileSystemAccessMode::Write)
                if matches!(
                    value,
                    FileSystemSpecialPath::SlashTmp | FileSystemSpecialPath::Tmpdir
                ) =>
            {
                temp_grants.push(render_special_path(value));
            }
            (FileSystemPath::Path { path }, FileSystemAccessMode::Write) => writes.push(path),
            (FileSystemPath::Path { path }, FileSystemAccessMode::Read) => {
                if !entry.skips_missing_path() || !reads.insert(path) {
                    return None;
                }
            }
            (_, FileSystemAccessMode::Deny)
            | (FileSystemPath::Special { .. } | FileSystemPath::GlobPattern { .. }, _) => {
                return None;
            }
        }
    }
    // 校验根读取、可写路径数量与只读子项数量匹配
    if !read_root
        || writes.len() < 2
        || reads.len() != writes.len() * PROTECTED_METADATA_PATH_NAMES.len()
        || writes.iter().any(|path| reads.contains(path))
    {
        return None;
    }

    let mut remaining_roots: HashSet<_> = workspace_roots.iter().collect();
    let mut other_writes = Vec::new();
    // 校验每个可写路径都拥有受保护元数据子项的只读条目
    for path in writes {
        for name in PROTECTED_METADATA_PATH_NAMES {
            let child = path.join_descendant(name).ok()?;
            // PathUri 相等忽略 Windows 大小写，此处保留模型看到的拼写
            if reads.take(&child)?.encoded_path() != child.encoded_path() {
                return None;
            }
        }
        let path = path.inferred_native_path_string();
        if !remaining_roots.remove(&path) {
            other_writes.push(path);
        }
    }
    // 必须覆盖全部工作区根
    if !remaining_roots.is_empty() {
        return None;
    }

    // 组装紧凑描述文本
    let mut rendered = String::from("<filesystem>\nManaged, restricted. Read access to :root.");
    for (label, paths) in [
        ("Writable workspace roots", workspace_roots),
        ("Other writable paths", other_writes.as_slice()),
    ] {
        if !paths.is_empty() {
            // 以 JSON 字符串引用路径边界与控制字符，并转义 XML 特殊字符
            let paths = serde_json::to_string(paths)
                .ok()?
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            rendered.push_str(&format!("\n{label}: {paths}"));
        }
    }
    // 说明每个路径下受保护元数据子项为只读
    let (last, rest) = PROTECTED_METADATA_PATH_NAMES.split_last()?;
    rendered.push_str(&format!(
        "\nDirectly under each listed path, {} and {last} have read-only entries.",
        rest.join(", ")
    ));
    // 有临时目录写授权时追加说明
    if !temp_grants.is_empty() {
        rendered.push_str(&format!(
            "\nSeparate write grants: {}",
            temp_grants.join(", ")
        ));
    }
    rendered.push_str("\n</filesystem>");
    Some(rendered)
}

// 渲染单个文件系统沙箱条目
fn render_file_system_entry(rendered: &mut String, entry: &FileSystemSandboxEntry) {
    rendered.push_str("<entry access=\"");
    let access = entry.access.to_string();
    rendered.push_str(&access);
    // 拒绝访问标记为不可升级
    if entry.access == FileSystemAccessMode::Deny {
        rendered.push_str("\" escalatable=\"false");
    }
    rendered.push_str("\">");
    // 按路径种类渲染对应元素
    match &entry.path {
        FileSystemPath::Path { path } => {
            push_text_element(rendered, "path", &path.inferred_native_path_string());
        }
        FileSystemPath::GlobPattern { pattern } => {
            push_text_element(rendered, "glob", pattern);
        }
        FileSystemPath::Special { value } => {
            let value = render_special_path(value);
            push_text_element(rendered, "special", &value);
        }
    }
    rendered.push_str("</entry>");
}

// 将特殊路径渲染为字符串表示
fn render_special_path(value: &FileSystemSpecialPath) -> String {
    match value {
        FileSystemSpecialPath::Root => ":root".to_string(),
        FileSystemSpecialPath::Minimal => ":minimal".to_string(),
        FileSystemSpecialPath::ProjectRoots { subpath } => {
            render_special_path_with_subpath(":workspace_roots", subpath)
        }
        FileSystemSpecialPath::Tmpdir => ":tmpdir".to_string(),
        FileSystemSpecialPath::SlashTmp => ":slash_tmp".to_string(),
        FileSystemSpecialPath::Unknown { path, subpath } => {
            render_special_path_with_subpath(path, subpath)
        }
    }
}

// 将基路径与可选子路径拼接为字符串
fn render_special_path_with_subpath(base: &str, subpath: &Option<String>) -> String {
    match subpath {
        Some(subpath) => format!("{base}/{subpath}"),
        None => base.to_string(),
    }
}

// 去除重复的文件系统沙箱条目
fn dedupe_file_system_entries(entries: &mut Vec<FileSystemSandboxEntry>) {
    let mut seen = HashSet::new();
    entries.retain(|entry| seen.insert(entry.clone()));
}

// 追加带 XML 转义文本的简单元素
fn push_text_element(rendered: &mut String, name: &str, value: &str) {
    rendered.push_str(&format!("<{name}>"));
    push_xml_escaped_text(rendered, value);
    rendered.push_str(&format!("</{name}>"));
}

// 将文本中的 XML 特殊字符转义后追加
pub(crate) fn push_xml_escaped_text(rendered: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '&' => rendered.push_str("&amp;"),
            '<' => rendered.push_str("&lt;"),
            '>' => rendered.push_str("&gt;"),
            '"' => rendered.push_str("&quot;"),
            '\'' => rendered.push_str("&apos;"),
            _ => rendered.push(ch),
        }
    }
}

// 网络上下文，持有允许与拒绝的域名列表
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct NetworkContext {
    // 允许的域名列表
    allowed_domains: Vec<String>,
    // 拒绝的域名列表
    denied_domains: Vec<String>,
}

// 网络上下文实现块
impl NetworkContext {
    // 从允许与拒绝域名列表构造网络上下文
    pub(crate) fn new(allowed_domains: Vec<String>, denied_domains: Vec<String>) -> Self {
        Self {
            allowed_domains,
            denied_domains,
        }
    }

    // 渲染网络上下文为 XML 文本
    pub(super) fn render(&self) -> String {
        let mut rendered = "<network enabled=\"true\">".to_string();
        // 追加允许与拒绝域名元素
        Self::push_rendered_domain_element(&mut rendered, "allowed", &self.allowed_domains);
        Self::push_rendered_domain_element(&mut rendered, "denied", &self.denied_domains);
        rendered.push_str("</network>");
        rendered
    }

    // 追加逗号分隔的域名元素，列表为空时跳过
    fn push_rendered_domain_element(rendered_network: &mut String, name: &str, domains: &[String]) {
        if domains.is_empty() {
            return;
        }

        rendered_network.push_str(&format!("<{name}>"));
        rendered_network.push_str(&domains.join(","));
        rendered_network.push_str(&format!("</{name}>"));
    }
}