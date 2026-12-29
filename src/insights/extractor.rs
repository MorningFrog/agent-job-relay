//! Deterministic Codex workflow extractor over the existing app-server RPC
//! client (`thread/turns/list` + cursor-watermarked `thread/items/list` with
//! `deferOutput:{}`), correlated with Relay job history and local doc health.
use super::*;
use crate::{codex_sessions::client::RpcHandle, core::now, storage::Store};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path, time::Duration};

const MAX_TURNS_PER_SCAN: usize = 8;
const MAX_ITEM_PAGES_PER_TURN: usize = 16;
const ITEMS_PER_PAGE: u32 = 25;
const MAX_TODO_SCAN_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FailureCluster {
    pub command_prefix: String,
    pub count: u32,
    pub last_exit_code: Option<i64>,
    pub sample_item_id: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExtractionDelta {
    pub watermark: InsightWatermark,
    pub new_turns: u32,
    pub new_items: u32,
    pub truncated: bool,
    pub compactions: u32,
    pub repeated_failures_max: u32,
    pub sleep_poll_events: u32,
    pub steering_matches: Vec<Value>,
    pub user_messages: Vec<Value>,
    pub agent_messages: Vec<Value>,
    pub failure_clusters: Vec<FailureCluster>,
    pub top_file_churn: Vec<(String, u32)>,
    pub mcp_counts: HashMap<String, u32>,
    pub relay_jobs_summary: Value,
    pub todo_bytes: u64,
    pub todo_checked: u32,
    pub todo_unchecked: u32,
    pub docs_file_count: u32,
    pub largest_doc_bytes: u64,
}

impl ExtractionDelta {
    pub fn metrics_json(&self) -> Value {
        json!({
            "new_turns": self.new_turns,
            "new_items": self.new_items,
            "truncated": self.truncated,
            "turns_since_digest": self.watermark.turns_since_digest,
            "items_since_digest": self.watermark.items_since_digest,
            "compactions": self.compactions,
            "compactions_since_digest": self.watermark.compactions_since_digest,
            "repeated_failures_max": self.repeated_failures_max,
            "repeated_failures_since_digest": self.watermark.repeated_failures_since_digest,
            "sleep_poll_events": self.sleep_poll_events,
            "sleep_poll_since_digest": self.watermark.sleep_poll_since_digest,
            "steering_matches": self.steering_matches.len(),
            "steering_matches_since_digest": self.watermark.steering_matches_since_digest,
            "todo_bytes": self.todo_bytes,
            "todo_checked": self.todo_checked,
            "todo_unchecked": self.todo_unchecked,
            "docs_file_count": self.docs_file_count,
            "largest_doc_bytes": self.largest_doc_bytes,
        })
    }

    pub fn digest_json(&self) -> Value {
        json!({
            "thread_id": self.watermark.thread_id,
            "cwd": self.watermark.cwd,
            "last_turn_id": self.watermark.last_turn_id,
            "last_item_id": self.watermark.last_item_id,
            "last_item_at_ms": self.watermark.last_item_at_ms,
            "steering_matches": self.steering_matches,
            "user_messages": self.user_messages,
            "agent_messages": self.agent_messages,
            "failure_clusters": self.failure_clusters,
            "top_file_churn": self.top_file_churn,
            "mcp_counts": self.mcp_counts,
            "relay_jobs": self.relay_jobs_summary,
            "doc_health": {
                "todo_bytes": self.todo_bytes,
                "todo_checked": self.todo_checked,
                "todo_unchecked": self.todo_unchecked,
                "docs_file_count": self.docs_file_count,
                "largest_doc_bytes": self.largest_doc_bytes,
            }
        })
    }
}

fn redact_excerpt(text: &str, max_chars: usize) -> String {
    let mut clean = String::new();
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("authorization:")
            || lower.contains("bearer ")
            || lower.contains("api_key=")
            || lower.contains("secret_key=")
            || lower.contains("token=")
        {
            clean.push_str("[redacted-secret-line]\n");
        } else {
            clean.push_str(line);
            clean.push('\n');
        }
        if clean.len() > max_chars * 4 {
            break;
        }
    }
    clean
        .trim()
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .take(max_chars)
        .collect()
}

fn extract_user_text(item: &Value) -> String {
    let mut out = String::new();
    if let Some(parts) = item["content"].as_array() {
        for part in parts {
            if let Some(text) = part["text"].as_str() {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(text);
            }
        }
    } else if let Some(text) = item["text"].as_str() {
        out.push_str(text);
    }
    out
}

fn match_steering(text: &str, patterns: &[String]) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let mut hits = Vec::new();
    for pat in patterns {
        let matched = pat
            .split('|')
            .map(str::trim)
            .filter(|p| p.len() >= 2)
            .any(|sub| lower.contains(&sub.to_ascii_lowercase()));
        if matched {
            hits.push(pat.clone());
        }
    }
    hits
}

fn normalize_command_prefix(cmd: &str) -> String {
    cmd.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect()
}

fn inspect_workspace_docs(cwd: &Path) -> (u64, u32, u32, u32, u64) {
    let mut todo_bytes = 0u64;
    let mut todo_checked = 0u32;
    let mut todo_unchecked = 0u32;
    let todo_path = cwd.join("TODO.md");
    if let Ok(meta) = std::fs::symlink_metadata(&todo_path)
        && meta.is_file()
        && !crate::platform::is_link(&meta)
    {
        todo_bytes = meta.len();
        if meta.len() <= MAX_TODO_SCAN_BYTES
            && let Ok(text) = std::fs::read_to_string(&todo_path)
        {
            for line in text.lines() {
                let t = line.trim_start();
                if t.starts_with("- [x]") || t.starts_with("- [X]") {
                    todo_checked = todo_checked.saturating_add(1);
                } else if t.starts_with("- [ ]") {
                    todo_unchecked = todo_unchecked.saturating_add(1);
                }
            }
        }
    }
    let mut docs_file_count = 0u32;
    let mut largest_doc_bytes = 0u64;
    let docs_dir = cwd.join("docs");
    if let Ok(meta) = std::fs::symlink_metadata(&docs_dir)
        && meta.is_dir()
        && !crate::platform::is_link(&meta)
    {
        let mut stack = vec![(docs_dir, 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            if docs_file_count >= 256 {
                break;
            }
            if depth > 3 {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                if docs_file_count >= 256 {
                    break;
                }
                let p = entry.path();
                let Ok(m) = std::fs::symlink_metadata(&p) else {
                    continue;
                };
                if crate::platform::is_link(&m) {
                    continue;
                }
                if m.is_dir() {
                    stack.push((p, depth + 1));
                } else if m.is_file() {
                    docs_file_count = docs_file_count.saturating_add(1);
                    largest_doc_bytes = largest_doc_bytes.max(m.len());
                }
            }
        }
    }
    (
        todo_bytes,
        todo_checked,
        todo_unchecked,
        docs_file_count,
        largest_doc_bytes,
    )
}

async fn summarize_relay_jobs(store: &Store, cwd: &str, since_ms: i64) -> Result<Value> {
    let cwd_owned = cwd.to_owned();
    store
        .read(move |db| {
            let mut stmt = db.prepare(
                "SELECT j.id, j.status, j.spec, r.exit_code, r.detail, j.updated FROM jobs j LEFT JOIN runs r ON r.id=j.run_id WHERE j.updated>=? ORDER BY j.updated DESC LIMIT 128",
            )?;
            let mut completed = 0u32;
            let mut failed = 0u32;
            let mut active = 0u32;
            let mut failed_samples = Vec::new();
            for row in stmt.query_map([since_ms], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<i32>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })? {
                let (job_id, status, spec_raw, exit_code, detail) = row?;
                let Ok(spec) = serde_json::from_str::<crate::core::StartSpec>(&spec_raw) else {
                    continue;
                };
                if !spec.cwd.starts_with(&cwd_owned) {
                    continue;
                }
                match status.as_str() {
                    "completed" => completed += 1,
                    "failed" | "timeout" | "orphaned" => {
                        failed += 1;
                        if failed_samples.len() < 8 {
                            failed_samples.push(json!({
                                "job_id": job_id,
                                "status": status,
                                "title": spec.title,
                                "exit_code": exit_code,
                                "detail": detail.as_deref().map(|d| redact_excerpt(d, 160)),
                            }));
                        }
                    }
                    "queued" | "launching" | "running" => active += 1,
                    _ => {}
                }
            }
            Ok(json!({
                "completed": completed,
                "failed": failed,
                "active": active,
                "failed_samples": failed_samples,
            }))
        })
        .await
}

pub async fn scan_thread(
    rpc: &RpcHandle,
    store: &Store,
    thread_id: &str,
    cwd: &str,
    prior: Option<&InsightWatermark>,
    steering_patterns: &[String],
) -> Result<ExtractionDelta> {
    let scan_at = now();
    let turns_page = rpc
        .rpc(
            "thread/turns/list",
            json!({
                "threadId": thread_id,
                "limit": MAX_TURNS_PER_SCAN,
                "sortDirection": "desc",
                "itemsView": "notLoaded",
            }),
            Duration::from_secs(12),
        )
        .await
        .context("failed to list Codex turns for extraction")?;

    let mut turns = turns_page["data"]
        .as_array()
        .context("invalid Codex turns response")?
        .clone();
    // Reverse to chronological order (oldest -> newest) so watermarks advance monotonically.
    turns.reverse();

    let prior_turn_id = prior.and_then(|w| w.last_turn_id.as_deref());
    let prior_item_id = prior.and_then(|w| w.last_item_id.as_deref());
    let prior_item_at = prior.map_or(0, |w| w.last_item_at_ms);

    let start_idx = prior_turn_id
        .and_then(|tid| turns.iter().position(|t| t["id"].as_str() == Some(tid)))
        .unwrap_or(0);
    let selected_turns = &turns[start_idx..];

    let mut delta = ExtractionDelta {
        watermark: prior.cloned().unwrap_or_else(|| InsightWatermark {
            thread_id: thread_id.to_owned(),
            cwd: cwd.to_owned(),
            ..Default::default()
        }),
        ..Default::default()
    };
    delta.truncated = turns_page["nextCursor"]
        .as_str()
        .is_some_and(|s| !s.is_empty())
        && !turns
            .iter()
            .any(|t| t["id"].as_str().is_some_and(|id| Some(id) == prior_turn_id));
    delta.watermark.cwd = cwd.to_owned();
    delta.watermark.last_scanned_at = scan_at;
    delta.watermark.updated_at = scan_at;

    let mut failures: HashMap<String, FailureCluster> = HashMap::new();
    let mut file_churn: HashMap<String, u32> = HashMap::new();
    let mut newest_turn_id = delta.watermark.last_turn_id.clone();
    let mut newest_item_id = delta.watermark.last_item_id.clone();
    let mut newest_item_at = delta.watermark.last_item_at_ms;

    for turn in selected_turns {
        let turn_id = turn["id"]
            .as_str()
            .context("missing Codex turn identifier")?;
        let is_new_turn = prior_turn_id != Some(turn_id);
        let mut cursor = Value::Null;
        let mut turn_entries = Vec::new();
        for page_index in 0..MAX_ITEM_PAGES_PER_TURN {
            let page = rpc
                .rpc(
                    "thread/items/list",
                    json!({
                        "threadId": thread_id,
                        "turnId": turn_id,
                        "sortDirection": "desc",
                        "limit": ITEMS_PER_PAGE,
                        "cursor": cursor,
                        "deferOutput": {},
                    }),
                    Duration::from_secs(12),
                )
                .await?;
            let entries = page["data"]
                .as_array()
                .context("invalid Codex activity response")?;
            if entries.is_empty() {
                break;
            }
            let mut hit_watermark = false;
            for entry in entries {
                let item = entry.get("item").unwrap_or(entry);
                let item_id = item["id"]
                    .as_str()
                    .or_else(|| entry["id"].as_str())
                    .unwrap_or("");
                let at = entry["completedAtMs"]
                    .as_i64()
                    .or_else(|| entry["startedAtMs"].as_i64())
                    .or_else(|| entry["createdAtMs"].as_i64())
                    .unwrap_or(0);
                if prior_item_at > 0 && prior_item_id.is_none() && at == 0 {
                    // Do not send undated history across an opt-in boundary.
                    continue;
                }
                if (!item_id.is_empty() && prior_item_id == Some(item_id))
                    || (prior_item_at > 0 && at > 0 && at < prior_item_at)
                {
                    hit_watermark = true;
                    break;
                }
                turn_entries.push((item_id.to_owned(), at, item.clone()));
            }
            if hit_watermark {
                break;
            }
            let next = page["nextCursor"].clone();
            if next.is_null() || next.as_str().is_some_and(str::is_empty) {
                break;
            }
            if page_index + 1 == MAX_ITEM_PAGES_PER_TURN {
                delta.truncated = true;
            }
            cursor = next;
        }
        if turn_entries.is_empty() {
            continue;
        }
        if is_new_turn {
            delta.new_turns = delta.new_turns.saturating_add(1);
        }
        turn_entries.reverse();
        newest_turn_id = Some(turn_id.to_owned());

        for (item_id, at, item) in turn_entries {
            delta.new_items = delta.new_items.saturating_add(1);
            if at >= newest_item_at {
                newest_item_at = at;
                if !item_id.is_empty() {
                    newest_item_id = Some(item_id.clone());
                }
            }
            match item["type"].as_str().unwrap_or("") {
                "userMessage" => {
                    let raw = extract_user_text(&item);
                    let excerpt = redact_excerpt(&raw, 500);
                    if !excerpt.is_empty() {
                        let hits = match_steering(&raw, steering_patterns);
                        if !hits.is_empty() {
                            if delta.steering_matches.len() == 12 {
                                delta.truncated = true;
                                delta.steering_matches.remove(0);
                            }
                            delta.steering_matches.push(json!({
                                "turn_id": turn_id,
                                "item_id": item_id,
                                "patterns": hits,
                                "excerpt": excerpt,
                                "at_ms": at,
                            }));
                        }
                        if delta.user_messages.len() == 12 {
                            delta.truncated = true;
                            delta.user_messages.remove(0);
                        }
                        delta.user_messages.push(json!({
                            "turn_id": turn_id,
                            "item_id": item_id,
                            "excerpt": excerpt,
                            "at_ms": at,
                        }));
                    }
                }
                "agentMessage" => {
                    let raw = item["text"].as_str().unwrap_or("");
                    let excerpt = redact_excerpt(raw, 400);
                    if !excerpt.is_empty() {
                        if delta.agent_messages.len() >= 12 {
                            delta.truncated = true;
                            delta.agent_messages.remove(0);
                        }
                        delta.agent_messages.push(json!({
                            "turn_id": turn_id,
                            "item_id": item_id,
                            "phase": item["phase"].as_str(),
                            "excerpt": excerpt,
                            "at_ms": at,
                        }));
                    }
                }
                "commandExecution" => {
                    let exit = item["exitCode"].as_i64();
                    let failed =
                        exit.is_some_and(|c| c != 0) || item["status"].as_str() == Some("failed");
                    if failed {
                        let cmd = item["command"].as_str().unwrap_or("");
                        let prefix = normalize_command_prefix(&redact_excerpt(cmd, 256));
                        let entry =
                            failures
                                .entry(prefix.clone())
                                .or_insert_with(|| FailureCluster {
                                    command_prefix: prefix,
                                    count: 0,
                                    last_exit_code: exit,
                                    sample_item_id: (!item_id.is_empty())
                                        .then_some(item_id.clone()),
                                });
                        entry.count = entry.count.saturating_add(1);
                        entry.last_exit_code = exit;
                    }
                }
                "mcpToolCall" => {
                    let server = item["server"].as_str().unwrap_or("unknown");
                    let tool = item["tool"].as_str().unwrap_or("unknown");
                    let key = format!("{server}/{tool}");
                    if delta.mcp_counts.len() < 64 || delta.mcp_counts.contains_key(&key) {
                        *delta.mcp_counts.entry(key).or_insert(0) += 1;
                    } else {
                        delta.truncated = true;
                    }
                    if matches!(
                        tool,
                        "job_list" | "job_search" | "job_status" | "job_inspect"
                    ) {
                        delta.sleep_poll_events = delta.sleep_poll_events.saturating_add(1);
                    }
                }
                "sleep" => {
                    delta.sleep_poll_events = delta.sleep_poll_events.saturating_add(1);
                }
                "contextCompaction" => {
                    delta.compactions = delta.compactions.saturating_add(1);
                }
                "fileChange" => {
                    if let Some(changes) = item["changes"].as_array() {
                        for ch in changes {
                            if let Some(path) = ch["path"].as_str() {
                                *file_churn.entry(path.to_owned()).or_insert(0) += 1;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let mut cluster_list: Vec<FailureCluster> = failures.into_values().collect();
    cluster_list.sort_by_key(|a| std::cmp::Reverse(a.count));
    delta.repeated_failures_max = cluster_list.first().map_or(0, |c| c.count);
    delta.truncated |= cluster_list.len() > 10;
    cluster_list.truncate(10);
    delta.failure_clusters = cluster_list;

    let mut churn_list: Vec<(String, u32)> = file_churn.into_iter().collect();
    churn_list.sort_by_key(|a| std::cmp::Reverse(a.1));
    delta.truncated |= churn_list.len() > 15;
    churn_list.truncate(15);
    delta.top_file_churn = churn_list;

    let cwd_path = Path::new(cwd).to_path_buf();
    let (todo_bytes, todo_checked, todo_unchecked, docs_file_count, largest_doc_bytes) =
        if cwd_path.is_absolute() {
            tokio::task::spawn_blocking(move || inspect_workspace_docs(&cwd_path)).await?
        } else {
            Default::default()
        };
    delta.todo_bytes = todo_bytes;
    delta.todo_checked = todo_checked;
    delta.todo_unchecked = todo_unchecked;
    delta.docs_file_count = docs_file_count;
    delta.largest_doc_bytes = largest_doc_bytes;

    let since = prior
        .map(|w| w.last_scanned_at)
        .filter(|t| *t > 0)
        .unwrap_or_else(|| scan_at.saturating_sub(86_400_000));
    if Path::new(cwd).is_absolute() {
        delta.relay_jobs_summary = summarize_relay_jobs(store, cwd, since).await?;
    }

    delta.watermark.last_turn_id = newest_turn_id;
    delta.watermark.last_item_id = newest_item_id;
    delta.watermark.last_item_at_ms = newest_item_at;
    delta.watermark.turns_since_digest = delta
        .watermark
        .turns_since_digest
        .saturating_add(delta.new_turns);
    delta.watermark.items_since_digest = delta
        .watermark
        .items_since_digest
        .saturating_add(delta.new_items);
    delta.watermark.compactions_since_digest = delta
        .watermark
        .compactions_since_digest
        .saturating_add(delta.compactions);
    delta.watermark.repeated_failures_since_digest = delta
        .watermark
        .repeated_failures_since_digest
        .max(delta.repeated_failures_max);
    delta.watermark.sleep_poll_since_digest = delta
        .watermark
        .sleep_poll_since_digest
        .saturating_add(delta.sleep_poll_events);
    delta.watermark.steering_matches_since_digest = delta
        .watermark
        .steering_matches_since_digest
        .saturating_add(delta.steering_matches.len() as u32);
    delta.watermark.todo_bytes = todo_bytes;
    delta.watermark.todo_checked = todo_checked;

    Ok(delta)
}

/// Evaluate whether a policy's trigger conditions fire for the current thread watermark/delta.
pub fn evaluate_policy(policy: &InsightPolicy, delta: &ExtractionDelta, at_ms: i64) -> Vec<String> {
    if !policy.enabled || !matches_policy_scope(policy, &delta.watermark.cwd) {
        return vec![];
    }
    let mut reasons = Vec::new();
    let tr = &policy.triggers;
    let wm = &delta.watermark;
    let has_activity = wm.items_since_digest > 0 || wm.turns_since_digest > 0;

    if let Some(interval_min) = tr.schedule_interval_min {
        let interval_ms = i64::from(interval_min) * 60_000;
        let elapsed = policy
            .last_triggered_at
            .map_or(i64::MAX, |last| at_ms.saturating_sub(last));
        let min_turns = tr.min_new_turns.unwrap_or(1);
        if elapsed >= interval_ms && wm.turns_since_digest >= min_turns {
            reasons.push(format!("schedule_interval_min>={interval_min}"));
        }
    }
    if let Some(idle_sec) = tr.min_idle_sec {
        let idle_ms = i64::from(idle_sec) * 1000;
        let min_turns = tr.min_new_turns.unwrap_or(1);
        if wm.last_item_at_ms > 0
            && at_ms.saturating_sub(wm.last_item_at_ms) >= idle_ms
            && wm.turns_since_digest >= min_turns
        {
            reasons.push(format!("idle_milestone>={idle_sec}s"));
        }
    } else if tr.schedule_interval_min.is_none()
        && let Some(min_turns) = tr.min_new_turns
        && wm.turns_since_digest >= min_turns
    {
        reasons.push(format!("turns_since_digest>={min_turns}"));
    }

    if let Some(comp) = tr.compaction_threshold
        && wm.compactions_since_digest >= comp
    {
        reasons.push(format!("compactions>={comp}"));
    }
    if !tr.steering_patterns.is_empty()
        && wm.steering_matches_since_digest >= tr.min_steering_matches.unwrap_or(1)
    {
        reasons.push(format!(
            "steering_matches={}",
            wm.steering_matches_since_digest
        ));
    }
    if let Some(rep) = tr.repeated_failure_threshold
        && wm.repeated_failures_since_digest >= rep
    {
        reasons.push(format!(
            "repeated_failures>={rep}(max={})",
            wm.repeated_failures_since_digest
        ));
    }
    if let Some(polls) = tr.sleep_poll_threshold
        && wm.sleep_poll_since_digest >= polls
    {
        reasons.push(format!(
            "sleep_poll>={polls}(seen={})",
            wm.sleep_poll_since_digest
        ));
    }
    if let Some(max_b) = tr.todo_max_bytes
        && wm.todo_bytes >= max_b
        && has_activity
    {
        reasons.push(format!("todo_bytes>={max_b}(actual={})", wm.todo_bytes));
    }
    if let Some(max_c) = tr.todo_max_checked
        && wm.todo_checked >= max_c
        && has_activity
    {
        reasons.push(format!("todo_checked>={max_c}(actual={})", wm.todo_checked));
    }
    reasons
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{codex_sessions::client::Client, config::Config};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    #[tokio::test]
    async fn extractor_scans_simulated_app_server_and_evaluates_triggers() {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().join("project");
        std::fs::create_dir_all(&ws).unwrap();
        let mut todo = String::new();
        for i in 0..45 {
            todo.push_str(&format!("- [x] completed task {i}\n"));
        }
        std::fs::write(ws.join("TODO.md"), &todo).unwrap();

        let cfg = Config::new(Some(dir.path().join("state"))).unwrap();
        cfg.prepare().unwrap();
        let store = Store::new(cfg);
        store.init().await.unwrap();

        let (a, b) = tokio::io::duplex(65536);
        let server = tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(b);
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let req: Value = serde_json::from_str(&line).unwrap();
                let id = req["id"].clone();
                if req["params"]["threadId"] == "unreadable" {
                    let reply = json!({"jsonrpc":"2.0","id":id,"error":{"code":-1,"message":"access denied"}});
                    write
                        .write_all(format!("{reply}\n").as_bytes())
                        .await
                        .unwrap();
                    continue;
                }
                let result = match req["method"].as_str().unwrap_or("") {
                    "thread/turns/list" => json!({"data":[{"id":"turn-1","status":"completed"}]}),
                    "thread/items/list" => json!({
                        "data": [
                            {"turnId":"turn-1","completedAtMs":500,"item":{"type":"commandExecution","id":"i-5","command":"bash -c broken","exitCode":1}},
                            {"turnId":"turn-1","completedAtMs":400,"item":{"type":"commandExecution","id":"i-4","command":"bash -c broken","exitCode":1}},
                            {"turnId":"turn-1","completedAtMs":300,"item":{"type":"commandExecution","id":"i-3","command":"bash -c broken","exitCode":1}},
                            {"turnId":"turn-1","completedAtMs":200,"item":{"type":"sleep","id":"i-2","durationMs":60000}},
                            {"turnId":"turn-1","completedAtMs":100,"item":{"type":"userMessage","id":"i-1","content":[{"type":"text","text":"Please record this rule in AGENTS.md"}]}}
                        ],
                        "nextCursor": null
                    }),
                    _ => json!({}),
                };
                let resp = json!({"jsonrpc":"2.0","id":id,"result":result});
                write
                    .write_all(format!("{resp}\n").as_bytes())
                    .await
                    .unwrap();
            }
        });

        let client = Client::simulated(a, dir.path().to_path_buf()).await;
        let handle = client.handle();
        let delta = scan_thread(
            &handle,
            &store,
            "th-1",
            &ws.to_string_lossy(),
            None,
            &["AGENTS.md".into()],
        )
        .await
        .unwrap();
        assert_eq!(delta.new_turns, 1);
        assert_eq!(delta.new_items, 5);
        assert_eq!(delta.repeated_failures_max, 3);
        assert_eq!(delta.steering_matches.len(), 1);
        assert_eq!(delta.todo_checked, 45);

        let mut policy = InsightPolicy {
            id: "p1".into(),
            name: "test".into(),
            enabled: true,
            scope_mode: PolicyScopeMode::Global,
            scope_paths: vec![],
            target_ids: vec![],
            triggers: TriggerConfig {
                repeated_failure_threshold: Some(3),
                steering_patterns: vec!["AGENTS.md".into()],
                todo_max_checked: Some(40),
                ..Default::default()
            },
            action_mode: PolicyActionMode::DigestOnly,
            distill_target: None,
            policy_authorized_at: None,
            cooldown_sec: 60,
            max_runs_per_day: 10,
            min_quota_pct: 20,
            last_triggered_at: None,
            created_at: 1,
            updated_at: 1,
        };
        let reasons = evaluate_policy(&policy, &delta, 1000);
        assert!(reasons.iter().any(|r| r.starts_with("repeated_failures")));
        assert!(reasons.iter().any(|r| r.starts_with("steering_matches")));
        assert!(reasons.iter().any(|r| r.starts_with("todo_checked")));

        policy.scope_mode = PolicyScopeMode::Denylist;
        policy.scope_paths = vec![ws.to_string_lossy().into_owned()];
        assert!(evaluate_policy(&policy, &delta, 1000).is_empty());

        // Use the public scan operation with the same Codex peer. The two
        // sessions have identical names and different projects.
        store.call({
            let ws = ws.clone();
            move |db| {
                for (id, cwd) in [("th-1", ws.clone()), ("unreadable", ws.join("other"))] {
                    db.execute(
                        "INSERT INTO codex_sessions(thread_id, name, cwd, mode, state, discovered_at) VALUES(?, 'Fix tests', ?, 'normal', 'idle', 1)",
                        rusqlite::params![id, cwd.to_string_lossy()],
                    )?;
                }
                Ok(())
            }
        }).await.unwrap();
        *store.codex_rpc.lock().unwrap() = Some(handle);
        let scan = |id: &str| {
            api::handle(
                &store,
                api::Operation::Scan {
                    thread_id: Some(id.to_owned()),
                    distill_target: None,
                },
            )
        };
        assert!(scan("missing").await.is_err());
        assert!(scan("unreadable").await.is_err());
        let first = scan("th-1").await.unwrap();
        assert_eq!(first["scanned"], 1);
        assert_eq!(first["digests"][0]["thread_id"], "th-1");
        let again = scan("th-1").await.unwrap();
        assert_eq!(again["scanned"], 0);
        assert_eq!(again["outcome"], "no_new_activity");
        assert_eq!(
            again["previous_digest_id"],
            first["digests"][0]["digest_id"]
        );
        let overview = api::handle(&store, api::Operation::Overview).await.unwrap();
        assert_eq!(overview["digests"].as_array().unwrap().len(), 1);
        assert_eq!(
            overview["digests"][0]["digest"]["user_messages"][0]["excerpt"],
            "Please record this rule in AGENTS.md"
        );
        assert_eq!(overview["targets"].as_array().unwrap().len(), 1);
        assert!(store.list(0, 10).await.unwrap().is_empty());
        client.close().await;
        server.abort();
    }
}
