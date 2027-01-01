//! External CLI compatibility. Requirements own the version policy, callers
//! choose whether an installation is required, optional, or already pinned.
use anyhow::{Context, Result, ensure};
use semver::Version;
use std::{process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command};

pub struct Requirement {
    pub command: &'static str,
    pub version_arg: &'static str,
    pub banner_prefix: &'static str,
    pub minimum: Version,
    pub upgrade: &'static str,
}

pub const CODEX: Requirement = Requirement {
    command: "codex",
    version_arg: "--version",
    banner_prefix: "codex-cli ",
    minimum: Version::new(0, 180, 0),
    upgrade: "Update Codex first with `codex update`",
};

impl Requirement {
    fn guidance(&self) -> String {
        format!(
            "{}. Verify `{} {}` reports {} or later, then retry AgentJobRelay",
            self.upgrade, self.command, self.version_arg, self.minimum
        )
    }

    /// Also applies to a pinned version banner from model discovery.
    pub fn check(&self, banner: &str) -> Result<Version> {
        let found = banner
            .trim()
            .strip_prefix(self.banner_prefix)
            .and_then(|raw| Version::parse(raw).ok())
            .with_context(|| {
                format!(
                    "Cannot verify the {} version. {}",
                    self.command,
                    self.guidance()
                )
            })?;
        // CLI compatibility depends only on the numeric version, even for prereleases.
        let core = |v: &Version| (v.major, v.minor, v.patch);
        ensure!(
            core(&found) >= core(&self.minimum),
            "Detected {} {found}. {}",
            self.command,
            self.guidance()
        );
        Ok(found)
    }

    /// Keep caller-selected executable, working directory and environment.
    pub(crate) async fn probe(&self, mut command: Command) -> Result<String> {
        command.arg(self.version_arg);
        let banner = tokio::time::timeout(Duration::from_secs(10), read_banner(command))
            .await
            .context("version check timed out")
            .and_then(|value| value)
            .with_context(|| {
                format!(
                    "Cannot run `{} {}`. {}",
                    self.command,
                    self.version_arg,
                    self.guidance()
                )
            })?;
        self.check(&banner)?;
        Ok(banner)
    }

    pub async fn check_path(&self, required: bool) -> Result<()> {
        if let Some(path) = crate::platform::executable_on_path(self.command) {
            self.probe(Command::new(&path))
                .await
                .with_context(|| format!("Checking {}", path.display()))?;
        } else {
            ensure!(
                !required,
                "Install {} {} or later on PATH first, then retry AgentJobRelay",
                self.command,
                self.minimum
            );
        }
        Ok(())
    }
}

async fn read_banner(mut command: Command) -> Result<String> {
    command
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
    Ok(std::str::from_utf8(&bytes)?.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verifies_identity_and_compares_only_numeric_version_components() {
        for value in [
            "0.179.99",
            "0.99.9",
            "0.179.99-rc.1",
            "0.180.0-alpha..1",
            "0.180",
            "0.180.00",
            "0.180.0\nextra",
        ] {
            assert!(CODEX.check(&format!("codex-cli {value}")).is_err());
        }
        assert!(CODEX.check("other 1.0.0").is_err());
        for value in [
            "0.180.0-alpha.1",
            "0.180.0-alpha.5.1",
            "0.180.0-rc.1+build.2",
            "0.180.0",
            "0.180.0+build.2",
            "0.180.1",
            "0.200.0",
            "1.0.0",
        ] {
            let found = CODEX.check(&format!("codex-cli {value}\r\n")).unwrap();
            assert_eq!(found.to_string(), value);
        }
    }
}
