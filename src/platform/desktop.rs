//! Interactive desktop helpers. Never pass workload or account text.
use anyhow::Result;

#[cfg(windows)]
fn powershell() -> Result<tokio::process::Command> {
    let system =
        std::env::var_os("SystemRoot").ok_or_else(|| anyhow::anyhow!("missing SystemRoot"))?;
    Ok(tokio::process::Command::new(
        std::path::PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    ))
}

// Browsers cannot supply the absolute path required by a local target. Only
// return the directory the user selects, without accepting any command arguments.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub(crate) async fn pick_directory() -> Result<Option<String>> {
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = tokio::process::Command::new("zenity");
        // GTK startup failures also exit with 1, Zenity's default Cancel code.
        c.args(["--file-selection", "--directory"])
            .env("ZENITY_CANCEL", "42")
            .env("ZENITY_ESC", "42");
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = tokio::process::Command::new("/usr/bin/osascript");
        c.args([
            "-e",
            "try",
            "-e",
            "return POSIX path of (choose folder)",
            "-e",
            "on error number -128",
            "-e",
            "return \"\"",
            "-e",
            "end try",
        ]);
        c
    };
    #[cfg(windows)]
    let mut cmd = {
        let mut c = powershell()?;
        c.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-STA",
            "-Command",
            r#"
            $ErrorActionPreference = 'Stop'
            [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
            Add-Type -AssemblyName System.Windows.Forms
            $dialog = [Windows.Forms.FolderBrowserDialog]::new()
            try {
                if ($dialog.ShowDialog() -eq [Windows.Forms.DialogResult]::OK) {
                    [Console]::WriteLine($dialog.SelectedPath)
                }
            } finally { $dialog.Dispose() }
        "#,
        ]);
        c
    };
    super::supervised_helper(cmd.as_std_mut());
    cmd.kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let output = tokio::time::timeout(std::time::Duration::from_secs(300), cmd.output()).await??;
    #[cfg(target_os = "linux")]
    if output.status.code() == Some(42) {
        return Ok(None);
    }
    anyhow::ensure!(output.status.success(), "folder picker failed");
    let text = std::str::from_utf8(&output.stdout)?;
    let path = text
        .strip_suffix(if cfg!(windows) { "\r\n" } else { "\n" })
        .unwrap_or(text);
    if path.is_empty() {
        return Ok(None);
    }
    anyhow::ensure!(
        !path.contains(['\r', '\n'])
            && std::path::Path::new(path).is_absolute()
            && tokio::fs::metadata(path).await?.is_dir(),
        "invalid folder selection"
    );
    Ok(Some(path.to_owned()))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub(crate) async fn pick_directory() -> Result<Option<String>> {
    anyhow::bail!("unsupported desktop")
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub(crate) async fn notify_quota(chinese: bool, message: &str) -> Result<()> {
    use std::{process::Stdio, time::Duration};
    #[cfg(not(windows))]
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
        let mut c = powershell()?;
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
