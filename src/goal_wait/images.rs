//! A wait may outlive an in-place Desktop update. Keep the original bytes
//! separate from the installation and never change the recorded authority.
use super::*;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

fn image(root: &Path, digest: &str) -> Result<PathBuf> {
    ensure!(
        digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid controller digest"
    );
    Ok(root
        .join("goal-images")
        .join(format!("{digest}{}", std::env::consts::EXE_SUFFIX)))
}

fn save(root: &Path, original: &Controller) -> Result<()> {
    let path = image(root, &original.executable_sha256)?;
    let dir = root.join("goal-images");

    if path.try_exists()? {
        ensure!(
            crate::goal_control::executable_hash(&path)? == original.executable_sha256,
            "invalid saved controller"
        );
        return Ok(());
    }
    original.validate()?;
    let mut source = fs::File::open(&original.executable)?.take(1024 * 1024 * 1024 + 1);
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    std::io::copy(&mut source, &mut tmp)?;
    ensure!(
        crate::goal_control::executable_hash(tmp.path())? == original.executable_sha256,
        "Codex changed during controller snapshot"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tmp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o700))?;
    }
    tmp.persist_noclobber(path)?;
    Ok(())
}

// Serialize saves and retirement after admission commits. Only retire known,
// byte-verified versions with no remaining open wait or unsent notification.
pub(super) async fn retain(store: &Store, controller: Controller) -> Result<()> {
    let guard = hold_wait_lock(store, "images").await?;
    let stale = store
        .read(|db| {
            let mut q = db.prepare(&format!(
                "SELECT json_extract(controller, '$.executable_sha256')
                 FROM goal_waits GROUP BY 1
                 HAVING max(status IN ({OPEN}) OR (status='resumed' AND notified=0))=0"
            ))?;
            Ok(q.query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await?;
    let root = store.config.root.clone();
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        crate::platform::secure_dir(&root.join("goal-images"))?;
        for digest in stale {
            let path = image(&root, &digest)?;
            if path.symlink_metadata().is_ok_and(|m| m.is_file())
                && crate::goal_control::executable_hash(&path).is_ok_and(|hash| hash == digest)
            {
                let _ = fs::remove_file(path);
            }
        }
        save(&root, &controller)
    })
    .await?
}

pub(super) async fn resolve(store: &Store, original: &Controller) -> Result<Controller> {
    let mut controller = original.clone();
    let root = store.config.root.clone();
    tokio::task::spawn_blocking(move || {
        if let Err(error) = controller.validate() {
            let root = crate::platform::normalized_path(root.canonicalize()?);
            controller.executable = image(&root, &controller.executable_sha256)?;
            controller.validate().with_context(|| {
                format!("{error:#}; original controller snapshot unavailable or invalid")
            })?;
        }
        Ok(controller)
    })
    .await?
}
