//! Shared floor for Codex-facing maintenance and pinned delegation targets.
use anyhow::{Context, Result, ensure};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command};

const MINIMUM: &str = "0.180.0";

pub(crate) fn require(output: &str) -> Result<()> {
    let version = output.trim().strip_prefix("codex-cli ").unwrap_or_default();
    ensure!(
        crate::online_update::validate_version(version).is_ok(),
        "Cannot verify the stable Codex CLI version. Update Codex first with `codex update`, then verify `codex --version` reports codex-cli {MINIMUM} or later"
    );
    ensure!(
        crate::plugin::version(version)? >= crate::plugin::version(MINIMUM)?,
        "Codex CLI {version} is below the required {MINIMUM}. Update Codex first with `codex update`, verify `codex --version`, then retry AgentJobRelay"
    );
    Ok(())
}

async fn probe(path: &Path) -> Result<String> {
    let mut command = Command::new(path);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    crate::platform::supervised_helper(command.as_std_mut());
    let mut child = command.spawn()?;
    let mut bytes = Vec::new();
    child
        .stdout
        .take()
        .context("missing version output")?
        .take(257)
        .read_to_end(&mut bytes)
        .await?;
    ensure!(
        bytes.len() <= 256 && child.wait().await?.success(),
        "invalid version response"
    );
    Ok(std::str::from_utf8(&bytes)?.to_owned())
}

/// Match the npm launcher's PATH selection, including Windows npm shims.
/// Standalone profiles without a Codex installation can still update.
pub async fn check_update(required: bool) -> Result<()> {
    let Some(path) = crate::platform::codex_on_path() else {
        ensure!(
            !required,
            "Install Codex CLI {MINIMUM} or later on PATH first, then retry ajr update"
        );
        return Ok(());
    };
    let output = tokio::time::timeout(Duration::from_secs(10), probe(&path))
        .await
        .context("Codex version check timed out. Check `codex --version` and update Codex first")?
        .with_context(|| format!("Cannot verify {}. Update Codex first and check `codex --version` for {MINIMUM} or later", path.display()))?;
    require(&output)
}

#[cfg(test)]
mod tests {
    #[test]
    fn checks_the_stable_cli_version_numerically() {
        for value in [
            "0.179.99",
            "0.99.9",
            "0.180.0-alpha.1",
            "0.180",
            "0.180.00",
            "0.180.0\nextra",
        ] {
            assert!(super::require(&format!("codex-cli {value}")).is_err());
        }
        assert!(super::require("other 1.0.0").is_err());
        for value in ["0.180.0", "0.180.1", "0.200.0", "1.0.0"] {
            super::require(&format!("codex-cli {value}\r\n")).unwrap();
        }
    }
}
