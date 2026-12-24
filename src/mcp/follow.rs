//! SEP-2663 observers. Only tasks/get reads fresh state. No background polling,
//! launch, delivery acknowledgement or workload cancellation is owned here.
use super::*;
use anyhow::{Context, ensure};
use rmcp::task_manager::current_timestamp;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{sync::Mutex, time::Instant};

const TTL: Duration = Duration::from_secs(3600);
const LIMIT: usize = 128;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    job_id: String,
    follow_run_id: String,
}

struct Observer {
    target: Target,
    attempt: u64,
    state: DetailedTask,
}

#[derive(Clone, Default)]
pub(super) struct Observers(Arc<Mutex<HashMap<String, Entry>>>);

struct Entry {
    expires: Instant,
    observer: Arc<Mutex<Observer>>,
}

impl Observers {
    async fn lookup(&self, id: &str) -> Result<Arc<Mutex<Observer>>, ErrorData> {
        let mut entries = self.0.lock().await;
        entries.retain(|_, entry| entry.expires > Instant::now());
        entries
            .get(id)
            .map(|entry| entry.observer.clone())
            .ok_or_else(|| {
                ErrorData::invalid_params(
                    "Unknown or expired observer. Inspect the original job.",
                    None,
                )
            })
    }
}

pub(super) fn supported(context: &RequestContext<RoleServer>) -> bool {
    context
        .client_capabilities()
        .is_some_and(|caps| caps.supports_tasks())
}

// Only typed numbers and Relay lifecycle states go into host progress text.
// Never forward workload text, stage names or remote tool instructions.
fn progress(view: &Value, status: crate::core::JobState) -> String {
    let mut message = format!("Relay job {status}");
    if let Some(position) = view["job"]["queue"]["position"].as_u64() {
        message.push_str(&format!(" (position {position})"));
    }
    if let Some(sources) = view["progress"]["sources"].as_object()
        && sources.len() == 1
        && let Some(sample) = sources.values().next()
        && let Some(step) = sample["step"].as_u64()
    {
        message.push_str(&format!(", step {step}"));
        if let Some(total) = sample["total"].as_u64() {
            message.push_str(&format!(" of {total}"));
        }
    } else if let Some(count) = view["progress"]["accepted"].as_u64().filter(|n| *n > 0) {
        message.push_str(&format!(", {count} progress samples"));
    }
    if let Some(seconds) = view["elapsed_seconds"].as_u64().filter(|s| *s >= 30) {
        message.push_str(&format!(", {}s elapsed", seconds / 30 * 30));
    }
    message
}

enum Snapshot {
    Active { attempt: u64, message: String },
    Terminal(CallToolResult),
}

impl Relay {
    async fn snapshot(
        &self,
        target: &Target,
        attempt: Option<u64>,
        context: RequestContext<RoleServer>,
    ) -> Result<Snapshot> {
        // Route each read through the usual managed installation checks. The
        // short-lived forwarded worker must never own the client task handle.
        let request = CallToolRequestParams::new("job_inspect").with_arguments(
            JsonObject::from_iter([("job_id".into(), json!(target.job_id))]),
        );
        let CallToolResponse::Complete(result) = self.invoke(request, context).await? else {
            anyhow::bail!("unexpected inspection response");
        };
        let text = &result
            .content
            .first()
            .and_then(|item| item.as_text())
            .context("missing inspection")?
            .text;
        ensure!(result.is_error != Some(true), "inspection failed: {text}");
        let view: Value = serde_json::from_str(text)?;
        let job = &view["job"];
        let observed = job["run"]["attempt"]
            .as_u64()
            .context("no recorded attempt")?;
        ensure!(
            job["job_id"] == target.job_id
                && job["run_id"] == target.follow_run_id
                && attempt.is_none_or(|expected| expected == observed),
            "original job/run/attempt mismatch"
        );
        let status: crate::core::JobState = serde_json::from_value(job["status"].clone())?;
        ensure!(
            view["goal_wait"]["goal_wait_id"].is_null(),
            "Use the original Goal pause and notification handoff instead of following this job"
        );
        if status.is_terminal() {
            let outcome = json!({"job":{"job_id":target.job_id,"run_id":target.follow_run_id,
                "attempt":observed,"status":status,"exit_code":job["exit_code"],"signal":job["signal"]},
                "next_step":"Use job_inspect for evidence or ai_transcript for a delegated answer."});
            return Ok(Snapshot::Terminal(CallToolResult::success(vec![
                ContentBlock::text(outcome.to_string()),
            ])));
        }
        Ok(Snapshot::Active {
            attempt: observed,
            message: progress(&view, status),
        })
    }

    pub(super) async fn follow(
        &self,
        arguments: JsonObject,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse> {
        ensure!(
            supported(&context),
            "This client did not negotiate MCP Tasks. Use job_inspect or the original notification."
        );
        let target: Target = serde_json::from_value(Value::Object(arguments))?;
        crate::core::validate_id(&target.job_id)?;
        crate::core::validate_id(&target.follow_run_id)?;
        let (attempt, message) = match self.snapshot(&target, None, context).await? {
            Snapshot::Terminal(result) => return Ok(result.into()),
            Snapshot::Active { attempt, message } => (attempt, message),
        };
        let mut entries = self.observers.0.lock().await;
        entries.retain(|_, entry| entry.expires > Instant::now());
        ensure!(
            entries.len() < LIMIT,
            "Observer limit reached. Inspect the original job."
        );
        let now = current_timestamp();
        let task = Task::new(crate::core::id(), TaskStatus::Working, now.clone(), now)
            .with_ttl_ms(TTL.as_millis() as u64)
            .with_poll_interval_ms(2000)
            .with_status_message(message);
        let observer = Observer {
            target,
            attempt,
            state: DetailedTask::new(task.clone(), TaskPayload::Working),
        };
        entries.insert(
            task.task_id.clone(),
            Entry {
                expires: Instant::now() + TTL,
                observer: Arc::new(Mutex::new(observer)),
            },
        );
        Ok(CreateTaskResult::new(task).into())
    }

    pub(super) async fn observe(
        &self,
        id: &str,
        context: RequestContext<RoleServer>,
    ) -> Result<GetTaskResult, ErrorData> {
        let handle = self.observers.lookup(id).await?;
        let mut observer = handle.lock().await;
        if !observer.state.status().is_terminal() {
            let mut task = observer.state.task.clone();
            let payload = match self
                .snapshot(&observer.target, Some(observer.attempt), context)
                .await
            {
                Ok(Snapshot::Active { message, .. }) => {
                    if task.status_message.as_ref() == Some(&message) {
                        return Ok(GetTaskResult::new(observer.state.clone()));
                    }
                    task.status_message = Some(message);
                    TaskPayload::Working
                }
                Ok(Snapshot::Terminal(result)) => {
                    task.status_message = Some("Observation complete".into());
                    TaskPayload::Completed {
                        result: object(json!(result)),
                    }
                }
                Err(_) => {
                    task.status_message = Some("Observation interrupted".into());
                    TaskPayload::Failed {
                        error: JsonObject::from_iter([
                            ("code".into(), json!(-32603)),
                            (
                                "message".into(),
                                json!(
                                    "Cannot verify the original run. Inspect the original job before taking action."
                                ),
                            ),
                        ]),
                    }
                }
            };
            task.last_updated_at = current_timestamp();
            observer.state = DetailedTask::new(task, payload);
        }
        Ok(GetTaskResult::new(observer.state.clone()))
    }

    pub(super) async fn cancel_observer(&self, id: &str) -> Result<(), ErrorData> {
        let handle = self.observers.lookup(id).await?;
        let mut observer = handle.lock().await;
        if !observer.state.status().is_terminal() {
            let mut task = observer.state.task.clone();
            task.last_updated_at = current_timestamp();
            task.status_message = Some("Stopped following. Job unchanged.".into());
            observer.state = DetailedTask::new(task, TaskPayload::Cancelled);
        }
        Ok(())
    }
}
