//! Private local installation and shared, ownership-checked plugin artifacts.
use crate::config::Config;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Write,
    path::{Component, Path, PathBuf},
};

pub(crate) const RECEIPT: &str = ".agent-job-relay-install.json";
pub(crate) const PROFILE: &str = ".agent-job-relay-runtime.json";
const MAX_FILE: u64 = 128 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Receipt {
    pub(crate) format: u32,
    pub(crate) product: String,
    pub(crate) root: PathBuf,
    pub(crate) state_dir: PathBuf,
    pub(crate) files: BTreeMap<String, String>,
}
#[derive(Clone)]
pub(crate) struct Artifact {
    pub(crate) bytes: Vec<u8>,
    pub(crate) executable: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuntimeProfile {
    pub(crate) format: u32,
    pub(crate) install_root: PathBuf,
    pub(crate) state_dir: PathBuf,
    pub(crate) version: String,
    pub(crate) platform: String,
    pub(crate) files: BTreeMap<String, String>,
}
pub(crate) fn checked_path(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && path.parent().is_some(),
        "use an absolute, non-root install path"
    );
    let mut walked = PathBuf::new();
    for component in path.components() {
        ensure!(
            !matches!(component, Component::ParentDir | Component::CurDir),
            "path must not contain . or .."
        );
        walked.push(component.as_os_str());
        if let Ok(m) = std::fs::symlink_metadata(&walked) {
            ensure!(
                !crate::platform::is_link(&m),
                "refusing a symlink in install/state path: {}",
                walked.display()
            );
        }
    }
    Ok(())
}
pub(crate) fn read_file(path: &Path) -> Result<Vec<u8>> {
    let m = std::fs::symlink_metadata(path)?;
    ensure!(
        m.is_file() && !crate::platform::is_link(&m) && m.len() <= MAX_FILE,
        "refusing non-regular or oversized install file: {}",
        path.display()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            m.uid() == unsafe { libc::geteuid() },
            "install file belongs to another user"
        );
    }
    Ok(std::fs::read(path)?)
}
pub(crate) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub(crate) fn read_receipt(root: &Path) -> Result<Receipt> {
    let r: Receipt = serde_json::from_slice(&read_file(&root.join(RECEIPT))?)
        .context("invalid installation receipt; nothing was changed")?;
    ensure!(
        r.format == 1 && r.product == "agent-job-relay",
        "unknown installation receipt"
    );
    ensure!(
        r.root.is_absolute() && r.state_dir.is_absolute(),
        "invalid installation profile"
    );
    for name in r.files.keys() {
        ensure!(
            Path::new(name)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
                && name != RECEIPT,
            "unsafe path in installation receipt"
        );
    }
    ensure!(
        r.files.contains_key(crate::platform::NATIVE_FILE)
            && (r.files.contains_key("plugin.json")
                || r.files.contains_key(".codex-plugin/plugin.json")),
        "incomplete installation receipt"
    );
    Ok(r)
}
/// A cached plugin copy keeps its configured state, but never a host/thread ID.
pub fn runtime_state() -> Result<Option<PathBuf>> {
    let exe = std::env::current_exe()?;
    let Some(root) = exe.parent().and_then(Path::parent) else {
        return Ok(None);
    };
    if exe
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|p| p == "bin")
        && root.join(RECEIPT).exists()
    {
        return Ok(Some(read_receipt(root)?.state_dir));
    }
    Ok(None)
}
pub fn installed_root() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let root = exe
        .parent()
        .and_then(Path::parent)
        .context("cannot locate installed plugin")?;
    let r = read_receipt(root).context(
        "run install --apply first, then use the installed relay launcher for setup plugin",
    )?;
    ensure!(
        r.root.join(crate::platform::NATIVE_FILE).is_file(),
        "original installation is unavailable; reinstall before configuring the marketplace"
    );
    Ok(r.root)
}
pub fn default_root() -> Result<PathBuf> {
    #[cfg(windows)]
    return Ok(PathBuf::from(
        std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA unavailable; pass --root")?,
    )
    .join("AgentJobRelay")
    .join("plugin"));
    #[cfg(not(windows))]
    {
        Ok(std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .context("HOME/XDG_DATA_HOME unavailable; pass --root")?
            .join("agent-job-relay"))
    }
}
/// Management launched through a custom installation defaults to that install,
/// rather than asking users to repeat its path or selecting another profile.
pub fn plugin_root() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if let Some(root) = exe.parent().and_then(Path::parent)
        && root.join(RECEIPT).try_exists()?
    {
        return installed_root();
    }
    default_root()
}
/// An update without a state override must keep the installation's existing
/// history, rather than switch to the source executable's default directory.
pub fn installation_state(root: &Path) -> Result<Option<PathBuf>> {
    checked_path(root)?;
    crate::lifecycle::require_clear(root)?;
    if root.exists() {
        let receipt = read_receipt(root)?;
        ensure!(
            receipt.root == root,
            "installation root does not match its receipt"
        );
        Ok(Some(receipt.state_dir))
    } else {
        Ok(None)
    }
}
pub(crate) fn payload() -> Result<BTreeMap<String, Artifact>> {
    let mut files = BTreeMap::new();
    let entries: &[(&str, &[u8], bool)] = &[
        (
            ".codex-plugin/plugin.json",
            include_bytes!("../plugins/agent-job-relay/.codex-plugin/plugin.json"),
            false,
        ),
        (
            ".mcp.json",
            include_bytes!("../plugins/agent-job-relay/.mcp.json"),
            false,
        ),
        (
            crate::platform::LAUNCHER_FILE,
            if cfg!(windows) {
                include_bytes!("../plugins/agent-job-relay/relay.cmd")
            } else {
                include_bytes!("../plugins/agent-job-relay/relay")
            },
            true,
        ),
        (
            "skills/background-jobs/SKILL.md",
            include_bytes!("../plugins/agent-job-relay/skills/background-jobs/SKILL.md"),
            false,
        ),
        (
            "assets/icon.svg",
            include_bytes!("../assets/icons/agent-job-relay.svg"),
            false,
        ),
        ("LICENSE", include_bytes!("../LICENSE"), false),
    ];
    for (name, bytes, executable) in entries {
        files.insert(
            (*name).into(),
            Artifact {
                bytes: bytes.to_vec(),
                executable: *executable,
            },
        );
    }
    let mut identity: Value = serde_json::from_slice(&files[".codex-plugin/plugin.json"].bytes)?;
    identity["version"] = json!(env!("CARGO_PKG_VERSION"));
    files.get_mut(".codex-plugin/plugin.json").unwrap().bytes =
        serde_json::to_vec_pretty(&identity)?;
    files.insert(
        crate::platform::NATIVE_FILE.into(),
        Artifact {
            bytes: read_file(&std::env::current_exe()?)?,
            executable: true,
        },
    );
    Ok(files)
}
pub(crate) fn render(
    config: &Config,
    root: &Path,
    mut files: BTreeMap<String, Artifact>,
) -> Result<BTreeMap<String, Artifact>> {
    // The tested Codex loader needs the explicit compatibility manifest. Its
    // stdio transport does not expand PLUGIN_ROOT: configure the stable local
    // installation once, rather than depending on an unverified placeholder.
    let mut mcp: Value = serde_json::from_slice(&files[".mcp.json"].bytes)?;
    ensure!(
        mcp.is_object()
            && mcp["mcpServers"].is_object()
            && mcp["mcpServers"]["agent-job-relay"].is_object(),
        "invalid bundled MCP configuration"
    );
    mcp["mcpServers"]["agent-job-relay"]["command"] =
        json!(root.join(crate::platform::NATIVE_FILE));
    mcp["mcpServers"]["agent-job-relay"]["args"] =
        json!(["--state-dir", config.root, "mcp", "--shared-host"]);
    files.get_mut(".mcp.json").unwrap().bytes = serde_json::to_vec_pretty(&mcp)?;
    let launcher = std::str::from_utf8(&files[crate::platform::LAUNCHER_FILE].bytes)?;
    ensure!(
        launcher.contains("__AJR_INSTALLED_STATE__")
            && launcher.contains("__AJR_INSTALLED_EXECUTABLE__"),
        "bundled launcher lacks installation placeholders"
    );
    files.get_mut(crate::platform::LAUNCHER_FILE).unwrap().bytes = launcher
        .replace("__AJR_INSTALLED_STATE__", &shell_quote(&config.root)?)
        .replace(
            "__AJR_INSTALLED_EXECUTABLE__",
            &shell_quote(&root.join(crate::platform::NATIVE_FILE))?,
        )
        .into_bytes();
    let identity: Value = serde_json::from_slice(&files[".codex-plugin/plugin.json"].bytes)?;
    let profile = RuntimeProfile {
        format: 1,
        install_root: root.into(),
        state_dir: config.root.clone(),
        version: identity["version"]
            .as_str()
            .context("missing plugin version")?
            .into(),
        platform: crate::platform::runtime_target(),
        files: files
            .iter()
            .map(|(name, f)| (name.clone(), digest(&f.bytes)))
            .collect(),
    };
    files.insert(
        PROFILE.into(),
        Artifact {
            bytes: serde_json::to_vec_pretty(&profile)?,
            executable: false,
        },
    );
    Ok(files)
}
fn shell_quote(path: &Path) -> Result<String> {
    #[cfg(windows)]
    {
        let text = path.to_str().context("installed path must be UTF-8")?;
        ensure!(
            !text.contains(['\"', '\r', '\n', '\0']),
            "path cannot be represented in a Windows launcher"
        );
        Ok(text.replace('%', "%%"))
    }
    #[cfg(not(windows))]
    {
        Ok(format!(
            "'{}'",
            path.to_str()
                .context("installed path must be UTF-8")?
                .replace('\'', "'\"'\"'")
        ))
    }
}
pub(crate) fn relative_name(path: &Path) -> Result<String> {
    path.components()
        .map(|c| c.as_os_str().to_str().context("non-UTF-8 relative path"))
        .collect::<Result<Vec<_>>>()
        .map(|parts| parts.join("/"))
}
pub(crate) fn actual_files(root: &Path, dir: &Path, files: &mut BTreeSet<String>) -> Result<()> {
    for item in std::fs::read_dir(dir)? {
        let path = item?.path();
        let m = std::fs::symlink_metadata(&path)?;
        ensure!(
            !crate::platform::is_link(&m),
            "unmanaged symlink in install; preserve and review it"
        );
        if m.is_dir() {
            files.insert(format!("{}/", relative_name(path.strip_prefix(root)?)?));
            actual_files(root, &path, files)?;
        } else {
            ensure!(m.is_file(), "unmanaged special file in install");
            files.insert(relative_name(path.strip_prefix(root)?)?);
        }
    }
    Ok(())
}
pub(crate) fn verify_owned(root: &Path, receipt: &Receipt) -> Result<()> {
    ensure!(
        receipt.root == root,
        "installation was moved; use a fresh install root instead of replacing it"
    );
    let mut actual = BTreeSet::new();
    actual_files(root, root, &mut actual)?;
    let mut expected: BTreeSet<_> = receipt.files.keys().cloned().collect();
    expected.insert(RECEIPT.into());
    for name in receipt.files.keys() {
        let mut dir = Path::new(name).parent();
        while let Some(path) = dir.filter(|p| !p.as_os_str().is_empty()) {
            expected.insert(format!(
                "{}/",
                path.to_str().context("non-UTF-8 receipt directory")?
            ));
            dir = path.parent();
        }
    }
    ensure!(
        actual == expected,
        "install contains missing or unmanaged files; nothing was changed"
    );
    for (name, hash) in &receipt.files {
        ensure!(
            digest(&read_file(&root.join(name))?) == *hash,
            "installed file has user modifications: {name}; nothing was changed"
        );
    }
    Ok(())
}
/// Keep both locks until replacement/removal ends. No existing daemon is stopped.
pub(crate) fn idle_guards(state: &Path, install_root: &Path) -> Result<Vec<File>> {
    if !state.exists() {
        return Ok(Vec::new());
    }
    checked_path(state)?;
    let mut locks = Vec::new();
    for name in ["startup.lock", "daemon.lock"] {
        let path = state.join(name);
        if path.exists() {
            let f = File::open(&path)?;
            f.try_lock().with_context(|| format!(
                "daemon/startup is active for state {}; use the updated executable with daemon stop --install-root '{}' before replacing/removing binaries; task data is preserved",
                state.display(), install_root.display().to_string().replace('\'', "'\"'\"'")
            ))?;
            locks.push(f);
        }
    }
    require_idle_jobs(state)?;
    Ok(locks)
}
pub(crate) fn require_idle_jobs(state: &Path) -> Result<()> {
    ensure!(
        active_job_count(state)? == 0,
        "active jobs exist; wait for completion or explicitly cancel them before replacing/removing binaries"
    );
    Ok(())
}
pub(crate) fn active_job_count(state: &Path) -> Result<i64> {
    let db = state.join("relay.sqlite3");
    let metadata = match std::fs::symlink_metadata(&db) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };
    ensure!(
        metadata.is_file() && !crate::platform::is_link(&metadata),
        "database must be a regular file, not a symbolic link"
    );
    {
        let conn =
            rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let active: i64 = conn.query_row(
            "SELECT count(*) FROM jobs WHERE status IN ('queued','launching','running')",
            [],
            |r| r.get(0),
        )?;
        Ok(active)
    }
}
pub(crate) fn write_artifact(path: &Path, file: &Artifact) -> Result<()> {
    #[cfg(windows)]
    if file.executable {
        ensure!(
            path.extension().is_some_and(
                |ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("cmd")
            ),
            "Windows executable artifacts require .exe or .cmd"
        );
    }
    #[cfg(not(any(unix, windows)))]
    ensure!(
        !file.executable,
        "native executable installation is not implemented on this platform"
    );
    crate::platform::secure_dir(path.parent().context("install parent missing")?)?;
    let mut out = crate::platform::private_file(path)?;
    out.write_all(&file.bytes)?;
    out.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            path,
            std::fs::Permissions::from_mode(if file.executable { 0o700 } else { 0o600 }),
        )?;
    }
    Ok(())
}
pub async fn change(config: &Config, root: PathBuf, remove: bool, apply: bool) -> Result<Value> {
    let files = if remove {
        BTreeMap::new()
    } else {
        render(config, &root, payload()?)?
    };
    change_artifacts(config, root, remove, apply, files).await
}
pub(crate) async fn change_artifacts(
    config: &Config,
    root: PathBuf,
    remove: bool,
    apply: bool,
    files: BTreeMap<String, Artifact>,
) -> Result<Value> {
    crate::platform::require_runtime()?;
    checked_path(&root)?;
    crate::lifecycle::require_clear(&root)?;
    checked_path(&config.root)?;
    ensure!(
        !config.root.starts_with(&root) && !root.starts_with(&config.root),
        "install and state directories must be separate, not nested"
    );
    let parent = root.parent().context("install parent missing")?;
    let mode = if apply { "apply" } else { "dry_run" };
    let existing = if root.exists() {
        Some(
            read_receipt(&root)
                .context("destination is not an owned installation; choose an empty new path")?,
        )
    } else {
        None
    };
    if let Some(old) = &existing {
        verify_owned(&root, old)?;
        if !remove {
            crate::plugin::guard_downgrade(&root, &files)?;
            crate::tool_version::CODEX.check_path(false).await?;
        }
    }
    let desired = Receipt {
        format: 1,
        product: "agent-job-relay".into(),
        root: root.clone(),
        state_dir: config.root.clone(),
        files: files
            .iter()
            .map(|(p, f)| (p.clone(), digest(&f.bytes)))
            .collect(),
    };
    let changed = if remove {
        existing.is_some()
    } else {
        existing
            .as_ref()
            .is_none_or(|old| old.files != desired.files || old.state_dir != desired.state_dir)
    };
    let mut backup = None;
    let mut restarted = false;
    if apply && changed {
        std::fs::create_dir_all(parent)?;
        let lock = crate::platform::private_file(&parent.join(format!(
            ".{}.install.lock",
            root.file_name().unwrap().to_string_lossy()
        )))?;
        let _lock = crate::platform::ExclusiveLock::acquire(lock)
            .context("another installation/removal is in progress")?;
        crate::lifecycle::require_clear(&root)?;
        // A concurrent writer must not turn a preview into an unowned overwrite.
        ensure!(
            root.exists() == existing.is_some(),
            "installation changed while preparing; retry"
        );
        let mut guards = Vec::new();
        if let Some(old) = &existing {
            verify_owned(&root, old)?;
            if !remove {
                crate::plugin::guard_downgrade(&root, &files)?;
            }
            if remove {
                guards.extend(idle_guards(&old.state_dir, &root)?);
            } else {
                let old_config = Config {
                    root: old.state_dir.clone(),
                };
                if old.state_dir.exists() {
                    checked_path(&old.state_dir)?;
                    let startup =
                        crate::platform::private_file(&old.state_dir.join("startup.lock"))?;
                    startup
                        .try_lock()
                        .context("another daemon startup/update is in progress; retry")?;
                    guards.push(startup);
                    // Refuse active work before touching the old daemon or files.
                    require_idle_jobs(&old.state_dir)?;
                    match crate::ipc::doctor_peer(&old_config).await {
                        Ok((health, peer)) => {
                            let profile: RuntimeProfile =
                                serde_json::from_slice(&files[PROFILE].bytes)?;
                            let running_version = health["version"]
                                .as_str()
                                .context("daemon version is missing; update refused")?;
                            ensure!(
                                crate::plugin::version(running_version)?
                                    <= crate::plugin::version(&profile.version)?,
                                "running daemon is newer than the update; downgrade refused"
                            );
                            let peer =
                                peer.context("cannot pin the installed daemon; update refused")?;
                            crate::client::stop_daemon_peer(&old_config, Some(&peer)).await?;
                            restarted = true;
                        }
                        Err(error) if crate::client::unavailable(&error) => {}
                        Err(error) => return Err(error),
                    }
                    guards.push(old_config.daemon_lock()?);
                    require_idle_jobs(&old.state_dir).context("work was admitted during update; daemon stopped, files preserved; restart the installed runtime and finish its jobs before retrying")?;
                }
                // A changed explicit profile must also be idle before replacement.
                if old.state_dir != config.root {
                    guards.extend(idle_guards(&config.root, &root)?);
                }
            }
        }
        if remove {
            let old = existing.as_ref().unwrap();
            for name in old.files.keys() {
                std::fs::remove_file(root.join(name))?;
            }
            std::fs::remove_file(root.join(RECEIPT))?;
            remove_empty_dirs(&root)?;
        } else {
            let mut staged = files.clone();
            staged.insert(
                RECEIPT.into(),
                Artifact {
                    bytes: serde_json::to_vec_pretty(&desired)?,
                    executable: false,
                },
            );
            backup = crate::lifecycle::replace(
                &root,
                &root,
                &config.root,
                crate::lifecycle::Kind::Install,
                &staged,
            )?;
        }
        drop(guards);
        if restarted {
            let profile: RuntimeProfile = serde_json::from_slice(&files[PROFILE].bytes)?;
            crate::client::start_installed_daemon(config, &root.join(crate::platform::NATIVE_FILE), &profile.version)
                .await.context("runtime files were updated but the new daemon did not become ready; inspect this same profile and run its installed daemon start; no rollback was attempted")?;
        }
    }
    let state = if remove {
        existing
            .as_ref()
            .map(|r| &r.state_dir)
            .unwrap_or(&config.root)
    } else {
        &config.root
    };
    Ok(
        json!({"mode":mode,"changed":changed,"action":if remove{"remove owned local installation"}else{"install native executable and Desktop plugin"},"root":root,"executable":root.join(crate::platform::NATIVE_FILE),"launcher":root.join(crate::platform::LAUNCHER_FILE),"state_dir":state,"backup":backup,"daemon_restarted":restarted,"data":"preserved","configuration":"not changed; setup codex/plugin is a separate preview/apply operation","next_step":if remove{"Remove any owned MCP/marketplace entry before uninstall; plugin cache copies are managed by the host. State and installation backups are retained."}else{"For a first installation, preview setup plugin or setup codex and install the local marketplace entry. Existing installations keep their profile; managed MCP follows verified runtime updates. Read launcher instructions and refresh/reconnect for unloaded new tools or historical entries."}}),
    )
}
fn remove_empty_dirs(dir: &Path) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            remove_empty_dirs(&path)?;
        } else {
            bail!("unexpected file appeared during uninstall; preserved it");
        }
    }
    std::fs::remove_dir(dir)?;
    Ok(())
}
