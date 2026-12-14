//! Initialize only the physical package's native runtime on the helper worker.
//!
//! GStreamer registers process-global callbacks. Keep every opened library loaded
//! through process exit, including partial initialization failures. This private
//! bootstrap is not a media binding API and never opens an audio device.
//!
//! 仅在辅助 worker 上初始化物理包的原生运行时。
//! GStreamer 会注册进程级全局回调，因此所有已打开的库都要保持加载到进程退出，
//! 包括初始化部分失败的情况。这个私有引导逻辑不是媒体绑定 API，也绝不打开音频设备。

// 标准库：C 字符串、C 字符、c_void、IO、ManuallyDrop、路径、空指针
use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_void;
use std::io;
use std::mem::ManuallyDrop;
use std::path::Path;
use std::path::PathBuf;
use std::ptr;

// 运行时环境变量约束表
use codex_realtime_webrtc::RUNTIME_ENVIRONMENT;
// 动态库加载
use libloading::Library;

// 函数指针类型：GStreamer 初始化、插件加载、对象解引用
type Init = unsafe extern "C" fn(*mut i32, *mut *mut *mut c_char, *mut *mut c_void) -> i32;
type LoadPlugin = unsafe extern "C" fn(*const c_char, *mut *mut c_void) -> *mut c_void;
type Unref = unsafe extern "C" fn(*mut c_void);

/// 持有已加载的原生库，保证其存活到进程退出。
pub(super) struct Runtime {
    // 用 ManuallyDrop 包裹，避免 Library 析构时卸载库（保持加载到进程退出）
    _libraries: Vec<ManuallyDrop<Library>>,
}

impl Runtime {
    /// 初始化原生运行时（校验环境、目录结构、加载核心库与插件）。
    pub(super) fn initialize() -> io::Result<Self> {
        // 校验所有必需的环境变量都已按预期设置
        if RUNTIME_ENVIRONMENT.iter().any(|(key, value)| {
            std::env::var_os(key).as_deref() != Some(std::ffi::OsStr::new(value))
        }) {
            return Err(io::Error::other("private runtime environment is required"));
        }
        // 获取当前可执行文件路径，并校验其位于预期的目录结构下：
        // <root>/codex-resources/voice/bin/<executable>
        let executable = std::env::current_exe()?.canonicalize()?;
        let bin = executable.parent().ok_or_else(runtime_error)?;
        let root = bin.parent().ok_or_else(runtime_error)?;
        if bin.file_name().is_none_or(|name| name != "bin")
            || root.file_name().is_none_or(|name| name != "voice")
            || root
                .parent()
                .and_then(Path::file_name)
                .is_none_or(|name| name != "codex-resources")
        {
            return Err(runtime_error());
        }
        // 按平台确定核心库路径、插件目录、插件文件名前后缀
        let (core, directory, prefix, suffix) = if cfg!(target_os = "macos") {
            (
                "lib/libgstreamer-1.0.0.dylib",
                "plugins",
                "libgst",
                ".dylib",
            )
        } else if cfg!(all(target_os = "linux", target_env = "gnu")) {
            (
                "lib/libgstreamer-1.0.so.0",
                "lib/gstreamer-1.0",
                "libgst",
                ".so",
            )
        } else if cfg!(all(windows, target_env = "msvc")) {
            ("bin/gstreamer-1.0-0.dll", "bin", "gst", ".dll")
        } else {
            return Err(io::Error::other("unsupported native runtime platform"));
        };
        // 校验并解析核心库文件路径（必须是包内真实存在的文件）
        let core = private_file(root, core)?;
        // 校验并解析所需插件的文件路径
        let plugins = [
            "app",
            "audioconvert",
            "audioresample",
            "coreelements",
            "opus",
            "rtp",
            "rtpmanager",
        ]
        .map(|name| private_file(root, &format!("{directory}/{prefix}{name}{suffix}")))
        .into_iter()
        .collect::<io::Result<Vec<_>>>()?;
        // 加载核心库
        let library = load(&core)?;
        // SAFETY: These are stable GStreamer 1.x C signatures. The library stays
        // loaded through process exit, and all calls occur on this one worker.
        // 安全性：这些是稳定的 GStreamer 1.x C 函数签名。库会保持加载到进程退出，
        // 且所有调用都发生在这一个 worker 上。
        let (init, load_plugin, unref) = unsafe {
            (
                *library
                    .get::<Init>(b"gst_init_check\0")
                    .map_err(|_| runtime_error())?,
                *library
                    .get::<LoadPlugin>(b"gst_plugin_load_file\0")
                    .map_err(|_| runtime_error())?,
                *library
                    .get::<Unref>(b"gst_object_unref\0")
                    .map_err(|_| runtime_error())?,
            )
        };
        let mut libraries = vec![library];
        // SAFETY: GStreamer accepts null argc/argv and an omitted error output.
        // Fixed child settings disable registry reads, scans, writes and forking.
        // 安全性：GStreamer 接受空的 argc/argv 以及省略错误输出。
        // 固定的子进程配置会禁用注册表读取、扫描、写入与 fork。
        if unsafe { init(ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) } == 0 {
            return Err(runtime_error());
        }
        for plugin in plugins {
            // Preload with the restricted OS search policy before GStreamer
            // opens the same module, including its private dependencies on Windows.
            // 在 GStreamer 打开同一模块之前，先以受限的 OS 搜索策略预加载，
            // 包括 Windows 上的私有依赖。
            libraries.push(load(&plugin)?);
            #[cfg(unix)]
            let filename = {
                use std::os::unix::ffi::OsStrExt;
                CString::new(plugin.as_os_str().as_bytes())
            };
            #[cfg(windows)]
            let filename = CString::new(plugin.to_str().ok_or_else(runtime_error)?);
            let filename = filename.map_err(|_| runtime_error())?;
            // SAFETY: The NUL-terminated filename lives through the call. A
            // non-null result owns a plugin reference, released exactly once.
            // 安全性：以 NUL 结尾的文件名在调用期间存活。非空返回值持有一个插件引用，
            // 且恰好释放一次。
            unsafe {
                let plugin = load_plugin(filename.as_ptr(), ptr::null_mut());
                if plugin.is_null() {
                    return Err(runtime_error());
                }
                unref(plugin);
            }
        }
        Ok(Self {
            _libraries: libraries,
        })
    }
}

/// 校验并返回包内某个相对路径对应的真实文件（必须是规范化路径且为文件）。
fn private_file(root: &Path, relative: &str) -> io::Result<PathBuf> {
    let path = root.join(relative);
    // 规范化路径必须与拼接路径一致（防止符号链接/路径穿越），且必须是文件
    if path.canonicalize()? != path || !path.is_file() {
        return Err(runtime_error());
    }
    Ok(path)
}

/// 以受限的 OS 搜索策略加载动态库。
fn load(path: &Path) -> io::Result<ManuallyDrop<Library>> {
    // SAFETY: Callers supply only absolute, physical paths inside the installed
    // trusted package. Native code runs only in this expendable helper process.
    // 安全性：调用方只提供已安装受信包内的绝对物理路径。原生代码仅在这个可丢弃的
    // 辅助进程内运行。
    #[cfg(unix)]
    let library = unsafe {
        libloading::os::unix::Library::open(
            Some(path),
            // 立即绑定符号，且符号仅对本库可见
            libloading::os::unix::RTLD_NOW | libloading::os::unix::RTLD_LOCAL,
        )
        .map(Library::from)
    };
    #[cfg(windows)]
    let library = unsafe {
        libloading::os::windows::Library::load_with_flags(
            path,
            // 从 DLL 所在目录与 System32 搜索依赖
            libloading::os::windows::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
                | libloading::os::windows::LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
        .map(Library::from)
    };
    library.map(ManuallyDrop::new).map_err(|_| runtime_error())
}

/// 统一的运行时初始化失败错误。
fn runtime_error() -> io::Error {
    io::Error::other("private audio runtime initialization failed")
}