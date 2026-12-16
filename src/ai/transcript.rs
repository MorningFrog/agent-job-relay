//! Read only the submitted task and typed final answer. Do not project tool traffic
//! or reasoning into chat, or inflate the durable result event with the full text.
use super::{delegation::pinned, result::decode};
use crate::{core::CommandSpec, storage::Store};
use anyhow::{Result, ensure};
use rmcp::schemars;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TranscriptQuery {
    pub job_id: String,
    pub run_id: Option<String>,
    #[serde(default)]
    pub include_input: bool,
    /// UTF-8 byte offset returned by the previous response page.
    #[serde(default)]
    pub cursor: usize,
}

/// CLI and Web can request the entire retained response. MCP reads bounded pages.
pub async fn transcript(
    store: &Store,
    job_id: String,
    run_id: Option<String>,
    include_input: bool,
    cursor: Option<usize>,
) -> Result<Value> {
    let job = store.status(job_id).await?;
    ensure!(
        run_id.as_ref().is_none_or(|id| id == &job.run_id),
        "AI run mismatch"
    );
    let CommandSpec::Agent { task } = &job.command else {
        anyhow::bail!("expected an AI task")
    };
    let plan = pinned(&job)?;
    let mut data = json!({"job_id":job.job_id,"run_id":job.run_id,"status":job.status,
        "untrusted_output":true,"target":plan,"response":null,"next_cursor":null});
    if include_input {
        data["input"] = json!(task);
    }
    if !job.status.is_terminal() {
        return Ok(data);
    }
    let recorded = &job.ai.as_ref().unwrap()["result"];
    data["audit_error"] = recorded["audit_error"].clone();
    let bytes = crate::archive::ai_stdout(store.config.clone(), job.run_id).await?;
    let parsed = tokio::task::spawn_blocking(move || decode(&plan, &bytes)).await?;
    let (receipt, response) = match parsed {
        Ok(parsed) => parsed,
        Err(e) => {
            data["error"] = json!(e.to_string());
            return Ok(data);
        }
    };
    if recorded["summary"].is_string() {
        ensure!(
            ["session_id", "summary", "summary_truncated"]
                .iter()
                .all(|k| recorded[k] == receipt[k])
                && (recorded["response_sha256"].is_null()
                    || recorded["response_sha256"] == receipt["response_sha256"]),
            "retained output does not match the recorded AI result"
        );
    }
    for key in ["error", "permission_mode", "denied_actions"] {
        if let Some(value) = receipt.get(key) {
            data[key] = value.clone();
        }
    }
    let start = cursor.unwrap_or(0);
    ensure!(response.is_char_boundary(start), "invalid response cursor");
    let mut end = if cursor.is_some() {
        (start + 32768).min(response.len())
    } else {
        response.len()
    };
    while !response.is_char_boundary(end) {
        end -= 1;
    }
    data["response"] = json!(&response[start..end]);
    data["response_bytes"] = json!(response.len());
    if end < response.len() {
        data["next_cursor"] = json!(end);
    }
    Ok(data)
}
