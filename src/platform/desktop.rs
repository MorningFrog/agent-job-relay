//! Best-effort submission to the interactive desktop. Never pass workload or account text.
use anyhow::Result;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub(crate) async fn notify_quota(chinese: bool, message: &str) -> Result<()> {
    use std::{process::Stdio, time::Duration};
    use tokio::process::Command;
    let title = if chinese {
        "AgentJobRelay · 周额度即将重置"
    } else {
        "AgentJobRelay · Weekly quota resets soon"
    };
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = Command::new("notify-send");
        c.args(["--app-name=AgentJobRelay", "--", title, message]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("/usr/bin/osascript");
        c.args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
            "-e",
            "end run",
            title,
            message,
        ]);
        c
    };
    #[cfg(windows)]
    let mut cmd = {
        let system =
            std::env::var_os("SystemRoot").ok_or_else(|| anyhow::anyhow!("missing SystemRoot"))?;
        let mut c = Command::new(
            std::path::PathBuf::from(system)
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        );
        c.env("AJR_QUOTA_TITLE", title)
            .env("AJR_QUOTA_MESSAGE", message);
        c.args(["-NoLogo","-NonInteractive","-NoProfile","-Command",r#"
            $ErrorActionPreference='Stop'
            Add-Type -AssemblyName System.Windows.Forms
            $icon=New-Object System.Windows.Forms.NotifyIcon
            try {
                $icon.Icon=[System.Drawing.SystemIcons]::Information
                $icon.Visible=$true
                $icon.ShowBalloonTip(5000,$env:AJR_QUOTA_TITLE,$env:AJR_QUOTA_MESSAGE,[System.Windows.Forms.ToolTipIcon]::Info)
                Start-Sleep -Seconds 6
            } finally { $icon.Dispose() }
        "#]);
        c
    };
    super::supervised_helper(cmd.as_std_mut());
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    anyhow::ensure!(
        tokio::time::timeout(Duration::from_secs(10), cmd.status())
            .await??
            .success(),
        "desktop notification unavailable"
    );
    Ok(())
}
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub(crate) async fn notify_quota(_: bool, _: &str) -> Result<()> {
    anyhow::bail!("unsupported desktop")
}
