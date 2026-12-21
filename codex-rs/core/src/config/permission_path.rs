//! 权限配置文件路径语法模块。路径事实与解析由共享配置上下文负责，
//! 符号路径保留原生的拼写形式。

// 引入标准 IO 模块
use std::io;

// 引入配置路径上下文类型
use codex_config::ConfigPathContext;
// 引入 Windows 设备路径规范化函数
use codex_utils_absolute_path::normalize_windows_device_path;
// 引入旧版应用路径字符串类型
use codex_utils_path_uri::LegacyAppPathString;
// 引入路径约定类型
use codex_utils_path_uri::PathConvention;
// 引入路径 URI 类型
use codex_utils_path_uri::PathUri;

// 判断路径是否包含 glob 通配字符
pub(super) fn contains_glob(path: &str, context: &ConfigPathContext) -> io::Result<bool> {
    // 根据平台约定调用底层 glob 字符检测
    Ok(contains_glob_chars_for_platform(
        path,
        context.convention() == PathConvention::Windows,
    ))
}

// 将路径解析为绝对路径 URI
pub(super) fn absolute_path(path: &str, context: &ConfigPathContext) -> io::Result<PathUri> {
    // 获取当前路径约定
    let convention = context.convention();
    // 既非家目录相对路径，也非旧版应用路径时拒绝
    if convention.home_relative_suffix(path).is_none()
        && LegacyAppPathString::from_string(path)
            .to_path_uri(convention)
            .is_err()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("filesystem path `{path}` must be absolute, use `~/...`, or start with `:`"),
        ));
    }
    // 交由上下文解析路径并映射错误
    context
        .resolve_path(path)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))
}

// 校验并返回相对子路径字符串
pub(super) fn relative_subpath(subpath: &str, context: &ConfigPathContext) -> io::Result<String> {
    // 获取当前路径约定
    let convention = context.convention();
    // 按平台约定切分路径段
    let mut components = convention.path_segments(subpath);
    // 取首段用于校验
    let first = components.next();
    // 判断是否为 Windows 盘符前缀（如 `C:`）
    let has_drive_prefix = convention == PathConvention::Windows
        && subpath
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        && subpath.as_bytes().get(1) == Some(&b':');
    // 非空、首段不是空/./..、无盘符前缀且其余段不含 .. 时视为合法后代路径
    if !subpath.is_empty()
        && !matches!(first, Some("" | "." | ".."))
        && !has_drive_prefix
        && !components.any(|component| component == "..")
    {
        // 经过与原生组件相同的校验后保留原拼写：
        // 中间出现的 `.` 与重复分隔符在符号规则中保留
        return Ok(subpath.to_string());
    }
    // 其他情况返回非法输入错误
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "filesystem subpath `{subpath}` must be a descendant path without `.` or `..` components"
        ),
    ))
}

// 按平台检测路径是否含 glob 通配字符
pub(super) fn contains_glob_chars_for_platform(path: &str, is_windows: bool) -> bool {
    // Windows 平台先做设备路径规范化
    let normalized_windows_path = if is_windows {
        normalize_windows_device_path(path)
    } else {
        None
    };
    // 若规范化成功则使用规范化结果，否则使用原路径
    let path = normalized_windows_path.as_deref().unwrap_or(path);
    // 检测是否包含 * ? [ ] 之一
    path.chars().any(|ch| matches!(ch, '*' | '?' | '[' | ']'))
}

// 测试模块：权限路径测试
#[cfg(test)]
#[path = "permission_path_tests.rs"]
mod tests;