use anyhow::{Result, ensure};
use std::{
    fs::{OpenOptions, Permissions},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        process::{CommandExt, ExitStatusExt},
    },
    path::Path,
    process::Command,
};
/// Do not adopt a foreign-owned or world-writable replacement for a Goal wait.
pub fn check_controller_update(path: &Path) -> Result<()> {
    let m = path.symlink_metadata()?;
    ensure!(
        m.is_file()
            && (m.uid() == 0 || m.uid() == unsafe { libc::geteuid() })
            && m.mode() & 0o002 == 0,
        "unsafe replacement Codex executable"
    );
    Ok(())
}

/// File-instance stamp for bounded executable-digest caching.
pub fn file_identity(file: &std::fs::File) -> Result<super::FileIdentity> {
    let m = file.metadata()?;
    Ok(super::FileIdentity {
        stamp: format!(
            "{}:{}:{}:{}:{}:{}:{}",
            m.dev(),
            m.ino(),
            m.len(),
            m.ctime(),
            m.ctime_nsec(),
            m.mtime(),
            m.mtime_nsec()
        ),
        cacheable: super::file_timestamp_cacheable(m.ctime(), m.ctime_nsec())
            && super::file_timestamp_cacheable(m.mtime(), m.mtime_nsec()),
    })
}
pub fn supervised_helper(_: &mut std::process::Command) {}
pub fn available_space(path: &Path) -> Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut stat = unsafe { std::mem::zeroed::<libc::statvfs>() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok((u128::from(stat.f_bavail) * u128::from(stat.f_frsize))
        .try_into()
        .unwrap_or(u64::MAX))
}
pub fn initialize() {
    unsafe {
        libc::umask(0o077);
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    eprintln!(
        "AgentJobRelay macOS ARM64 is experimental and untested; supervision covers the workload process group, not descendants that leave it"
    );
}
pub fn secure_options(o: &mut OpenOptions) {
    o.mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
}
pub fn secure_dir(path: &Path) -> Result<()> {
    if !path.exists() {
        std::fs::create_dir_all(path)?;
        std::fs::set_permissions(path, Permissions::from_mode(0o700))?;
    }
    let m = std::fs::symlink_metadata(path)?;
    ensure!(
        m.is_dir() && !m.file_type().is_symlink(),
        "state path must be a real directory"
    );
    ensure!(
        m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o077 == 0,
        "state directory must be owned by you with mode 0700: {}",
        path.display()
    );
    Ok(())
}
pub fn detach(c: &mut Command) -> Result<()> {
    unsafe {
        c.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(())
}
pub fn workload(c: &mut Command) -> Result<()> {
    c.process_group(0);
    #[cfg(target_os = "linux")]
    unsafe {
        let parent = libc::getpid();
        c.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::getppid() != parent {
                return Err(std::io::Error::other(
                    "runner exited before workload launch",
                ));
            }
            Ok(())
        });
    }
    Ok(())
}
pub fn identity(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let fields = stat
            .rsplit_once(')')?
            .1
            .split_whitespace()
            .collect::<Vec<_>>();
        if fields.first() == Some(&"Z") {
            return None;
        }
        let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
        Some(format!("{}:{}:{}", boot.trim(), pid, fields.get(19)?))
    }
    #[cfg(target_os = "macos")]
    {
        super::macos::identity(pid)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}
pub fn signal_group(pid: u32, signal: i32) -> Result<()> {
    let pid = i32::try_from(pid)?;
    ensure!(pid > 1, "refusing invalid process group");
    let r = unsafe { libc::kill(-pid, signal) };
    if r < 0 {
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() != Some(libc::ESRCH) {
            return Err(e.into());
        }
    }
    Ok(())
}
pub fn process_image_path_available(pid: u32) -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .map(|p| p.is_file())
    }
    #[cfg(target_os = "macos")]
    {
        super::macos::process_image_path_available(pid)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}
pub fn exit_signal(s: &std::process::ExitStatus) -> Option<i32> {
    s.signal()
}

pub fn endpoint_identity(path: &Path) -> Result<String> {
    use std::os::unix::fs::FileTypeExt;
    let m = std::fs::symlink_metadata(path)?;
    ensure!(
        m.file_type().is_socket() && m.uid() == unsafe { libc::geteuid() },
        "Desktop endpoint must be an owned Unix socket"
    );
    Ok(format!(
        "{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.ctime(),
        m.ctime_nsec()
    ))
}
pub async fn connect_host(path: &Path) -> Result<tokio::net::UnixStream> {
    let stream = tokio::net::UnixStream::connect(path).await?;
    ensure!(
        stream.peer_cred()?.uid() == unsafe { libc::geteuid() },
        "Desktop endpoint peer owner mismatch"
    );
    Ok(stream)
}

pub fn runner_initialize() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        let result = unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) };
        if result != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(())
}
/// Called only after the supervised Tokio Child has been waited on.
pub fn reap_descendants() -> Result<bool> {
    loop {
        let result = unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) };
        if result > 0 {
            continue;
        }
        if result == 0 {
            return Ok(false);
        }
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ECHILD) {
            return Ok(true);
        }
        return Err(e.into());
    }
}

/// After the workload has been waited on, a runner subreaper owns any orphaned
/// descendants, including setsid children. Pin only its actual adopted children;
/// never enumerate or signal unrelated same-user processes.
pub fn terminate_adopted_descendants() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::{
            collections::BTreeSet,
            io::Read,
            os::fd::{AsRawFd, FromRawFd, OwnedFd},
        };
        let mut children = BTreeSet::new();
        for task in std::fs::read_dir("/proc/self/task")?.take(256) {
            let path = task?.path().join("children");
            let mut raw = String::new();
            match std::fs::File::open(path) {
                Ok(file) => {
                    file.take(65537).read_to_string(&mut raw)?;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            }
            ensure!(
                raw.len() <= 65536,
                "runner child inventory exceeds its bound"
            );
            for value in raw.split_whitespace() {
                children.insert(value.parse::<u32>()?);
            }
            ensure!(
                children.len() <= 4096,
                "runner child inventory exceeds its bound"
            );
        }
        for pid in children {
            let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
            if raw < 0 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() == Some(libc::ESRCH) {
                    continue;
                }
                return Err(error.into());
            }
            let process = unsafe { OwnedFd::from_raw_fd(raw as i32) };
            let stat = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                Ok(stat) => stat,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            let parent = stat
                .rsplit_once(')')
                .and_then(|(_, fields)| fields.split_whitespace().nth(1))
                .and_then(|v| v.parse::<u32>().ok());
            ensure!(
                parent == Some(std::process::id()),
                "adopted child ownership changed; no signal sent"
            );
            let sent = unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    process.as_raw_fd(),
                    libc::SIGKILL,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                )
            };
            if sent < 0 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    return Err(error.into());
                }
            }
        }
    }
    Ok(())
}

pub fn verify_peer(stream: &tokio::net::UnixStream) -> Result<()> {
    ensure!(
        stream.peer_cred()?.uid() == unsafe { libc::geteuid() },
        "IPC peer owner mismatch"
    );
    Ok(())
}

/// Migrate pre-shutdown daemons using their existing Ctrl-C handler. The pidfd
/// pins the original socket peer, so PID reuse cannot redirect the signal.
pub async fn stop_legacy_daemon(root: &Path, pid: u32, expected_identity: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        use std::time::Duration;
        ensure!(
            pid > 1 && pid != std::process::id(),
            "refusing invalid daemon PID"
        );
        let metadata = std::fs::symlink_metadata(root)?;
        ensure!(
            metadata.is_dir()
                && !metadata.file_type().is_symlink()
                && metadata.uid() == unsafe { libc::geteuid() }
                && metadata.mode() & 0o077 == 0,
            "legacy state must be an owned private directory"
        );
        endpoint_identity(&root.join("relay.sock"))?;
        let mut stream = tokio::time::timeout(
            Duration::from_secs(3),
            tokio::net::UnixStream::connect(root.join("relay.sock")),
        )
        .await??;
        verify_peer(&stream)?;
        ensure!(
            stream.peer_cred()?.pid() == Some(pid as i32),
            "daemon socket peer changed; no signal was sent"
        );
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        ensure!(
            raw >= 0,
            "cannot pin legacy daemon with pidfd_open: {}; no signal was sent",
            std::io::Error::last_os_error()
        );
        let process = unsafe { OwnedFd::from_raw_fd(raw as i32) };
        ensure!(
            identity(pid).as_deref() == Some(expected_identity),
            "daemon process identity changed; no signal was sent"
        );
        let image = std::fs::read_link(format!("/proc/{pid}/exe"))?;
        ensure!(
            image.file_name().is_some_and(
                |name| name == "agent-job-relay" || name == "agent-job-relay (deleted)"
            ),
            "socket peer is not a recognized AgentJobRelay executable; no signal was sent"
        );
        let arguments = std::fs::read(format!("/proc/{pid}/cmdline"))?;
        let mut arguments = arguments
            .split(|c| *c == 0)
            .filter(|s| !s.is_empty())
            .skip(1);
        let mut daemon = false;
        while let Some(argument) = arguments.next() {
            match argument {
                b"daemon" if !daemon => daemon = true,
                b"--state-dir" => {
                    ensure!(arguments.next().is_some(), "incomplete daemon arguments");
                }
                value if value.starts_with(b"--state-dir=") => {}
                _ => anyhow::bail!("socket peer is not in daemon mode; no signal was sent"),
            }
        }
        ensure!(
            daemon,
            "socket peer is not in daemon mode; no signal was sent"
        );
        let health = tokio::time::timeout(Duration::from_secs(3), async {
            crate::ipc::write_frame(
                &mut stream,
                &serde_json::json!({"protocol_version":1,"request":{"op":"doctor"}}),
            )
            .await?;
            crate::ipc::read_frame(&mut stream, 1048576).await
        })
        .await??;
        let result = &health["result"];
        ensure!(
            health["protocol_version"] == 1
                && health["ok"] == true
                && result["daemon"] == "reachable"
                && result["version"] == "0.1.0"
                && result["store"] == "ok"
                && result["runtime"] == "linux",
            "peer is not a healthy supported legacy daemon; no signal was sent"
        );
        let sent = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                process.as_raw_fd(),
                libc::SIGINT,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
        ensure!(
            sent == 0,
            "legacy graceful signal failed: {}",
            std::io::Error::last_os_error()
        );
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let mut poll = libc::pollfd {
                fd: process.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut poll, 1, 0) };
            ensure!(
                ready >= 0,
                "cannot check legacy process exit: {}",
                std::io::Error::last_os_error()
            );
            if ready > 0 {
                ensure!(
                    poll.revents & libc::POLLIN != 0,
                    "unexpected legacy pidfd status"
                );
                break;
            }
            ensure!(
                tokio::time::Instant::now() < deadline,
                "legacy daemon did not exit after SIGINT; no force kill was attempted"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (root, pid, expected_identity);
        anyhow::bail!("verified legacy daemon shutdown is only implemented on Linux")
    }
}
/// Retain pending SIGINT while the daemon is busy outside its select loop.
pub fn interrupt_signal() -> Result<tokio::signal::unix::Signal> {
    Ok(tokio::signal::unix::signal(
        tokio::signal::unix::SignalKind::interrupt(),
    )?)
}

pub type ClientStream = tokio::net::UnixStream;
pub type ServerStream = tokio::net::UnixStream;
pub struct Listener(tokio::net::UnixListener);
impl Listener {
    pub fn bind(path: &Path) -> Result<Self> {
        use std::os::unix::fs::FileTypeExt;
        super::validate_endpoint(path)?;
        if path.exists() {
            ensure!(
                std::fs::symlink_metadata(path)?.file_type().is_socket(),
                "refusing to replace a non-socket IPC path"
            );
            std::fs::remove_file(path)?;
        }
        let listener = tokio::net::UnixListener::bind(path)?;
        std::fs::set_permissions(path, Permissions::from_mode(0o600))?;
        Ok(Self(listener))
    }
    pub async fn accept(&mut self) -> Result<tokio::net::UnixStream> {
        Ok(self.0.accept().await?.0)
    }
}
pub fn cleanup_endpoint(path: &Path) -> Result<()> {
    std::fs::remove_file(path)?;
    Ok(())
}
pub fn peer_pid(stream: &ClientStream) -> Result<Option<u32>> {
    Ok(stream
        .peer_cred()?
        .pid()
        .filter(|p| *p > 1)
        .map(|p| p as u32))
}
pub fn local_endpoint(root: &Path) -> std::path::PathBuf {
    root.join("relay.sock")
}
pub fn connected_endpoint_identity(_: &ClientStream, path: &Path) -> Result<String> {
    endpoint_identity(path)
}

pub fn spawn_background(mut command: Command) -> Result<()> {
    detach(&mut command)?;
    let mut child = tokio::process::Command::from(command)
        .kill_on_drop(false)
        .spawn()?;
    tokio::spawn(async move {
        if let Err(error) = child.wait().await {
            tracing::error!(%error, "background process reap failed");
        }
    });
    Ok(())
}
pub fn verify_bridge_endpoint(stream: &ClientStream) -> Result<()> {
    verify_peer(stream)
}
