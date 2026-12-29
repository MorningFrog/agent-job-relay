mod desktop;
use anyhow::{Result, bail};
pub(crate) use desktop::{notify_quota, pick_directory};
#[cfg(not(windows))]
use std::fs::OpenOptions;
use std::{fs::File, path::Path};

/// A short-lived lock whose lifetime ends with the operation, even if a
/// concurrently spawned child still holds the file open between fork and exec.
pub(crate) struct ExclusiveLock(File);
impl ExclusiveLock {
    pub(crate) fn acquire(file: File) -> std::result::Result<Self, std::fs::TryLockError> {
        file.try_lock()?;
        Ok(Self(file))
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn inherited_descriptor(&self) -> File {
        self.0.try_clone().unwrap()
    }
}
impl Drop for ExclusiveLock {
    fn drop(&mut self) {
        if let Err(error) = self.0.unlock() {
            tracing::error!(%error, "failed to release exclusive file lock");
        }
    }
}

pub struct FileIdentity {
    pub stamp: String,
    pub cacheable: bool,
}
// Filesystems can round several writes into the same timestamp tick. Only
// metadata older than the ambiguity window may authorize digest reuse.
#[cfg(any(unix, windows))]
fn file_timestamp_cacheable(seconds: i64, nanos: i64) -> bool {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    if seconds < 0 || !(0..1_000_000_000).contains(&nanos) {
        return false;
    }
    UNIX_EPOCH
        .checked_add(Duration::new(seconds as u64, nanos as u32))
        .and_then(|time| SystemTime::now().duration_since(time).ok())
        .is_some_and(|age| age >= Duration::from_secs(2))
}
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
#[cfg(not(any(unix, windows)))]
pub fn secure_options(_: &mut OpenOptions) {}
#[cfg(not(any(unix, windows)))]
pub fn secure_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    Ok(())
}
#[cfg(not(any(unix, windows)))]
pub fn initialize() {}
#[cfg(not(any(unix, windows)))]
pub fn available_space(_: &Path) -> Result<u64> {
    bail!("filesystem capacity is not available on this platform")
}
#[cfg(not(any(unix, windows)))]
pub fn detach(_: &mut std::process::Command) -> Result<()> {
    bail!("native background runtime is not implemented on this platform")
}
#[cfg(not(any(unix, windows)))]
pub fn workload(_: &mut std::process::Command) -> Result<()> {
    bail!("native process supervision is not implemented on this platform")
}
#[cfg(not(any(unix, windows)))]
pub fn identity(_: u32) -> Option<String> {
    None
}
#[cfg(not(any(unix, windows)))]
pub fn signal_group(_: u32, _: i32) -> Result<()> {
    bail!("process groups unavailable")
}
#[cfg(not(any(unix, windows)))]
pub fn exit_signal(_: &std::process::ExitStatus) -> Option<i32> {
    None
}
#[cfg(not(any(unix, windows)))]
pub fn file_identity(_: &File) -> Result<FileIdentity> {
    bail!("native file identity unavailable")
}
#[cfg(not(any(unix, windows)))]
pub fn supervised_helper(_: &mut std::process::Command) {}
pub fn private_file(path: &Path) -> Result<File> {
    #[cfg(windows)]
    return open_private_file(path, false, false);
    #[cfg(not(windows))]
    {
        let mut o = OpenOptions::new();
        o.read(true).write(true).create(true).truncate(false);
        secure_options(&mut o);
        Ok(o.open(path)?)
    }
}
pub fn create_new_file(path: &Path) -> Result<File> {
    #[cfg(windows)]
    return open_private_file(path, true, false);
    #[cfg(not(windows))]
    {
        let mut o = OpenOptions::new();
        o.write(true).create_new(true);
        secure_options(&mut o);
        Ok(o.open(path)?)
    }
}
/// Open existing data without following links or creating an empty substitute.
pub fn read_file(path: &Path) -> Result<File> {
    #[cfg(windows)]
    check_path(path)?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    secure_options(&mut options);
    let file = options.open(path)?;
    anyhow::ensure!(file.metadata()?.is_file(), "data must be a regular file");
    #[cfg(windows)]
    verify_private_file(&file)?;
    Ok(file)
}
pub fn sync_file(path: &Path) -> Result<()> {
    #[cfg(windows)]
    check_path(path)?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true);
    secure_options(&mut options);
    let file = options.open(path)?;
    anyhow::ensure!(file.metadata()?.is_file(), "data must be a regular file");
    #[cfg(windows)]
    verify_private_file(&file)?;
    Ok(file.sync_all()?)
}
pub fn normalized_path(path: std::path::PathBuf) -> std::path::PathBuf {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if let Some(Component::Prefix(prefix)) = path.components().next()
            && let Prefix::VerbatimDisk(letter) = prefix.kind()
        {
            let mut normal = std::path::PathBuf::from(format!("{}:\\", letter as char));
            normal.extend(path.components().skip(2));
            return normal;
        }
    }
    path
}
pub fn require_runtime() -> Result<()> {
    if !cfg!(any(
        target_os = "linux",
        windows,
        all(target_os = "macos", target_arch = "aarch64")
    )) {
        bail!(
            "background runtime requires Linux, Windows or experimental macOS ARM64; this OS/architecture has no native runtime adapter"
        );
    }
    Ok(())
}
/// Bundle compatibility is explicit; a plugin does not add native OS support.
pub fn runtime_target() -> String {
    let abi = if cfg!(target_env = "musl") {
        "musl"
    } else if cfg!(target_env = "gnu") {
        "gnu"
    } else {
        "native"
    };
    format!("{}-{}-{abi}", std::env::consts::ARCH, std::env::consts::OS)
}
/// Execute the mapped image even after a rebuild or cache refresh unlinks its path.
pub fn self_image() -> Result<std::path::PathBuf> {
    require_runtime()?;
    #[cfg(windows)]
    return Ok(std::env::current_exe()?);
    #[cfg(target_os = "macos")]
    return macos::self_image();
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let path = std::path::PathBuf::from("/proc/self/exe");
        anyhow::ensure!(
            path.is_file(),
            "loaded executable is unavailable through /proc/self/exe"
        );
        Ok(path)
    }
}
#[cfg(not(any(unix, windows)))]
pub fn endpoint_identity(_: &Path) -> Result<String> {
    bail!("native host endpoint identity is not implemented on this OS")
}
#[cfg(not(unix))]
pub async fn stop_legacy_daemon(_: &Path, _: u32, _: &str) -> Result<()> {
    bail!("verified legacy daemon shutdown is only implemented on Linux")
}

/// Ensures ordinary supervision errors terminate the entire owned process group.
#[cfg(not(windows))]
pub struct GroupGuard {
    pid: u32,
    armed: bool,
}
#[cfg(not(windows))]
impl GroupGuard {
    pub fn new(pid: u32) -> Self {
        Self { pid, armed: true }
    }
    pub fn disarm(&mut self) {
        self.armed = false;
    }
    pub fn signal(&self, signal: i32) -> Result<()> {
        signal_group(self.pid, signal)
    }
    #[cfg(target_os = "macos")]
    pub fn is_empty(&self) -> Result<bool> {
        macos::group_is_empty(self.pid)
    }
}
#[cfg(not(windows))]
impl Drop for GroupGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = signal_group(self.pid, 9);
        }
    }
}
#[cfg(not(any(unix, windows)))]
pub fn runner_initialize() -> Result<()> {
    bail!("native runner initialization unavailable")
}
#[cfg(not(any(unix, windows)))]
pub fn reap_descendants() -> Result<bool> {
    bail!("native descendant reaping unavailable")
}
#[cfg(not(any(unix, windows)))]
pub fn terminate_adopted_descendants() -> Result<()> {
    bail!("native descendant termination unavailable")
}

pub fn is_link(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}
pub fn validate_endpoint(path: &Path) -> Result<()> {
    #[cfg(windows)]
    return validate_pipe_path(path);
    #[cfg(not(windows))]
    {
        anyhow::ensure!(
            path.is_absolute() && path.as_os_str().len() < 104,
            "host endpoint must be an absolute Unix socket path shorter than 104 bytes"
        );
        Ok(())
    }
}
pub fn validate_local_endpoint(path: &Path) -> Result<()> {
    validate_endpoint(path)
}
pub fn sync_directory(path: &Path) -> Result<()> {
    #[cfg(not(any(windows, target_os = "macos")))]
    std::fs::File::open(path)?.sync_all()?;
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        let file = std::fs::File::open(path)?;
        // Darwin File::sync_all uses F_FULLFSYNC, which is for regular files.
        // Directory entries use fsync; do not silently ignore an error.
        if unsafe { libc::fsync(file.as_raw_fd()) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    // Windows has no directory fsync. File publication uses write-through rename.
    #[cfg(windows)]
    let _ = path;
    Ok(())
}
pub fn publish_file(source: &Path, destination: &Path) -> Result<()> {
    #[cfg(windows)]
    return rename_write_through(source, destination, true);
    #[cfg(not(windows))]
    {
        std::fs::rename(source, destination)?;
        Ok(())
    }
}
pub fn rename_directory(source: &Path, destination: &Path) -> Result<()> {
    #[cfg(windows)]
    return rename_write_through(source, destination, false);
    #[cfg(not(windows))]
    {
        std::fs::rename(source, destination)?;
        Ok(())
    }
}
/// Publish a new restore point/profile without replacing a concurrently created
/// destination, including an empty directory belonging to somebody else.
pub fn publish_new_directory(source: &Path, destination: &Path) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        let source = std::ffi::CString::new(source.as_os_str().as_bytes())?;
        let destination = std::ffi::CString::new(destination.as_os_str().as_bytes())?;
        let result = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                source.as_ptr(),
                libc::AT_FDCWD,
                destination.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if result != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        rename_directory(source, destination)
    }
    #[cfg(target_os = "macos")]
    {
        macos::publish_new_directory(source, destination)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (source, destination);
        bail!("atomic new data-directory publication is supported only on Linux, Windows and macOS")
    }
}
pub const NATIVE_FILE: &str = if cfg!(windows) {
    "bin/agent-job-relay.exe"
} else {
    "bin/agent-job-relay"
};
pub const LAUNCHER_FILE: &str = if cfg!(windows) { "relay.cmd" } else { "relay" };

pub const DEFAULT_SHELL: &str = if cfg!(windows) {
    "powershell.exe"
} else {
    "/bin/sh"
};

/// Automatic daemon startup preserves the selected profile and caller environment.
pub async fn launch_daemon(
    command: std::process::Command,
    config: &crate::config::Config,
) -> Result<()> {
    #[cfg(windows)]
    return windows::launch_daemon(command, config).await;
    #[cfg(not(windows))]
    {
        let _ = config;
        let mut command = command;
        command.env("AJR_DAEMON_LAUNCH_METHOD", "unix_native");
        spawn_background(command)
    }
}

/// Open a trusted loopback access URL without a command shell.
pub fn open_browser(url: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    let mut command = std::process::Command::new("xdg-open");
    #[cfg(windows)]
    let mut command = std::process::Command::new("explorer.exe");
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("/usr/bin/open");
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = url;
        anyhow::bail!("browser opening is unsupported on this platform");
    }
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    {
        command
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        Ok(())
    }
}

/// Match the npm launcher's search order, including Windows npm shims.
pub(crate) fn executable_on_path(command: &str) -> Option<std::path::PathBuf> {
    let suffixes: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| !dir.as_os_str().is_empty())
        .flat_map(|dir| {
            suffixes
                .iter()
                .map(move |suffix| dir.join(format!("{command}{suffix}")))
        })
        .find(|path| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                path.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            }
            #[cfg(not(unix))]
            path.is_file()
        })
}
