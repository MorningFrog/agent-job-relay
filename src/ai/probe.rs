use super::{catalog::Listing, *};
use anyhow::Context;
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command};

async fn output(mut cmd: Command, root: &Path, tool: &str) -> Result<String> {
    super::execution::environment(cmd.as_std_mut(), tool);
    cmd.current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    crate::platform::supervised_helper(cmd.as_std_mut());
    let mut child = cmd.spawn()?;
    let mut bytes = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .await?;
    ensure!(bytes.len() <= 1024 * 1024, "probe output exceeds 1 MiB");
    ensure!(
        child.wait().await?.success(),
        "CLI probe failed; check installation and sign-in"
    );
    Ok(String::from_utf8(bytes)?)
}
fn strings(list: &Value, key: Option<&str>) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| key.map_or(v, |k| &v[k]).as_str())
        .map(String::from)
        .collect()
}
fn parse_lines(tool: &str, text: &str) -> Vec<Model> {
    text.lines()
        .filter_map(|line| {
            let (id, name) = if tool == "agy" {
                line.split_once(char::is_whitespace)?
            } else {
                if !line.contains('/') {
                    return None;
                }
                (line, line)
            };
            let efforts = id
                .rsplit_once('-')
                .filter(|(_, e)| {
                    tool == "agy"
                        && matches!(*e, "none" | "low" | "medium" | "high" | "xhigh" | "max")
                })
                .map(|(_, e)| vec![e.to_owned()])
                .unwrap_or_default();
            Some(Model {
                id: id.into(),
                name: name.trim().into(),
                provider: if tool == "agy" {
                    "antigravity"
                } else {
                    id.split('/').next()?
                }
                .into(),
                efforts,
            })
        })
        .collect()
}
async fn codex(binary: &Instance, root: &Path) -> Result<Vec<Model>> {
    let client = crate::codex_sessions::client::Client::model_probe(&binary.path, root).await?;
    let mut models = Vec::new();
    let mut cursor = Value::Null;
    for _ in 0..16 {
        let data = client
            .rpc(
                "model/list",
                json!({"cursor":cursor,"limit":100,"includeHidden":false}),
                Duration::from_secs(12),
            )
            .await?;
        for m in data["data"].as_array().context("missing model list")? {
            let id = m["model"].as_str().context("missing model identifier")?;
            models.push(Model {
                id: id.into(),
                name: m["displayName"].as_str().unwrap_or(id).into(),
                provider: m["modelProvider"]
                    .as_str()
                    .unwrap_or("codex-default")
                    .into(),
                efforts: strings(&m["supportedReasoningEfforts"], Some("reasoningEffort")),
            });
        }
        cursor = data["nextCursor"].clone();
        if cursor.is_null() {
            client.close().await;
            return Ok(models);
        }
    }
    anyhow::bail!("too many model pages")
}
async fn claude(binary: &Instance, root: &Path) -> Result<Vec<Model>> {
    // Keep SDK loading optional and resolve it from the private profile, never the task cwd.
    let mut cmd = Command::new("node");
    cmd.args([
        "--input-type=module",
        "-e",
        include_str!("claude-models.mjs"),
    ])
    .arg(&binary.path);
    let raw = output(cmd, root, &binary.tool)
        .await
        .context("Claude discovery needs Node and @anthropic-ai/claude-agent-sdk in the profile")?;
    let values: Vec<Value> = serde_json::from_str(&raw)?;
    values
        .iter()
        .map(|m| {
            Ok(Model {
                id: m["value"].as_str().context("missing model ID")?.into(),
                name: m["displayName"].as_str().unwrap_or_default().into(),
                provider: "claude".into(),
                efforts: strings(&m["supportedEffortLevels"], None),
            })
        })
        .collect()
}
pub(super) async fn list(binary: &Instance, root: &Path) -> Result<Listing> {
    let mut cmd = Command::new(&binary.path);
    cmd.arg("--version");
    let version = output(cmd, root, &binary.tool)
        .await?
        .trim()
        .chars()
        .take(128)
        .collect();
    let (models, source) = match binary.tool.as_str() {
        "codex" => (codex(binary, root).await?, "model/list"),
        "custom" => {
            let mut cmd = Command::new(&binary.path);
            cmd.args(["models", "--json"]);
            (
                serde_json::from_str(&output(cmd, root, "custom").await?)?,
                "models --json",
            )
        }
        "claude" => (claude(binary, root).await?, "supportedModels"),
        tool => {
            let mut cmd = Command::new(&binary.path);
            cmd.arg("models");
            (
                parse_lines(tool, &output(cmd, root, &binary.tool).await?),
                "models",
            )
        }
    };
    ensure!(
        !models.is_empty() && models.len() <= 4096,
        "empty or oversized model directory"
    );
    for m in &models {
        allowed_name(&m.id)?;
        ensure!(
            m.name.len() <= 256 && m.provider.len() <= 160 && m.efforts.len() <= 32,
            "oversized model fields"
        );
        for e in &m.efforts {
            allowed_name(e)?;
        }
    }
    Ok(Listing {
        binary: binary.clone(),
        version,
        checked_at: crate::core::now(),
        models,
        source: source.into(),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn specific_effort_never_selects_a_different_edition() {
        let models = parse_lines(
            "agy",
            "gemini-4-neon-high\tGemini 4 Neon (High)\ngemini-4-neon-xhigh\tGemini 4 Neon (XHigh)",
        );
        let found: Vec<_> = models
            .iter()
            .filter(|m| m.matches("Gemini 4 Neon Extra High", None))
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "gemini-4-neon-xhigh");
        assert!(!found[0].matches("gemini-4-neon-xhigh", Some("low")));
        assert!(found[0].matches("gemini-4-neon", Some("xhigh")));
    }
}
