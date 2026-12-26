//! Bounded read-only search across hot records and validated cold snapshots.
use crate::{core::*, storage::Store};
use anyhow::{Result, ensure};
use rmcp::schemars;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, Serialize, Deserialize, rmcp::schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TaskQuery {
    pub text: String,
    /// Original binding.session_key. Later notification targets do not count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_key: Option<String>,
    /// Include other registrations of this key's agent, host and logical session.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub same_chat: bool,
    /// Exact origin from a previous result, as an alternative to session_key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::session::JobOrigin>,
    /// Use active for queued, launching and running jobs, or an exact job status.
    pub status: Option<String>,
    /// Match any of these exact states instead of status.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 8))]
    pub statuses: Option<Vec<JobState>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_type: Option<TaskType>,
    /// Match any of these categories instead of task_type.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 6))]
    pub task_types: Option<Vec<TaskType>>,
    /// Case-insensitive directory substring.
    pub cwd: Option<String>,
    /// Inclusive Unix timestamp in milliseconds.
    pub created_after: Option<i64>,
    /// Inclusive Unix timestamp in milliseconds.
    pub created_before: Option<i64>,
}
impl TaskQuery {
    fn validate(&self) -> Result<()> {
        if let Some(origin) = &self.origin {
            ensure!(self.session_key.is_none(), "choose origin or session_key");
            crate::session::validate_identity([
                &origin.agent_kind,
                &origin.session_id,
                &origin.host_id,
            ])?;
        }
        if let Some(key) = &self.session_key {
            validate_id(key)?;
        } else {
            ensure!(!self.same_chat, "same_chat requires a session_key");
        }
        ensure!(
            self.text.len() <= 1024 && !self.text.contains('\0'),
            "search text must be at most 1024 bytes without NUL"
        );
        ensure!(
            self.cwd
                .as_ref()
                .is_none_or(|s| s.len() <= 4096 && !s.contains('\0')),
            "invalid search cwd"
        );
        if let Some(status) = &self.status {
            ensure!(
                status == "active" || status.parse::<JobState>().is_ok(),
                "invalid search status"
            );
        }
        if let Some(statuses) = &self.statuses {
            ensure!(self.status.is_none(), "choose status or statuses");
            ensure!((1..=8).contains(&statuses.len()), "choose 1..8 statuses");
        }
        if let Some(types) = &self.task_types {
            ensure!(self.task_type.is_none(), "choose task_type or task_types");
            ensure!((1..=6).contains(&types.len()), "choose 1..6 task types");
        }
        ensure!(
            self.created_after.is_none_or(|t| t >= 0) && self.created_before.is_none_or(|t| t >= 0),
            "search timestamps must be nonnegative milliseconds"
        );
        ensure!(
            self.created_after
                .zip(self.created_before)
                .is_none_or(|(a, b)| a <= b),
            "search time range is reversed"
        );
        Ok(())
    }
    fn active_only(&self) -> bool {
        matches!(
            self.status.as_deref(),
            Some("active" | "queued" | "launching" | "running")
        ) || self
            .statuses
            .as_ref()
            .is_some_and(|states| states.iter().all(|state| !state.is_terminal()))
    }
    fn matches(&self, job: &Job, origin: Option<&crate::session::JobOrigin>) -> bool {
        if self.task_type.is_some_and(|kind| job.task_type() != kind)
            || self
                .task_types
                .as_ref()
                .is_some_and(|types| !types.contains(&job.task_type()))
            || self
                .statuses
                .as_ref()
                .is_some_and(|states| !states.contains(&job.status))
        {
            return false;
        }
        if self.same_chat || self.origin.is_some() {
            if job.origin.as_ref() != self.origin.as_ref().or(origin) {
                return false;
            }
        } else if self.session_key.is_some() && self.session_key != job.session {
            return false;
        }
        self.status.as_ref().is_none_or(|s| {
            if s == "active" {
                !job.status.is_terminal()
            } else {
                s == job.status.as_str()
            }
        }) && self.created_after.is_none_or(|t| job.created_at >= t)
            && self.created_before.is_none_or(|t| job.created_at <= t)
            && self.cwd.as_ref().is_none_or(|s| {
                job.cwd
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(&s.to_lowercase())
            })
            && (self.text.is_empty() || self.matches_text(job))
    }

    fn matches_text(&self, job: &Job) -> bool {
        let text = self.text.to_lowercase();
        if job.session.as_ref().is_some_and(|key| key.contains(&text))
            || job
                .origin
                .as_ref()
                .is_some_and(|origin| origin.session_id.to_lowercase().contains(&text))
        {
            return true;
        }
        let command = match &job.command {
            CommandSpec::Shell {
                interpreter,
                script,
            } => format!("{interpreter} {script}"),
            CommandSpec::Remote { remote } => match &remote.intent {
                crate::remote::Intent::Launch { spec } => {
                    let interpreter = match &spec.command {
                        CommandSpec::Shell { interpreter, .. } => interpreter.as_str(),
                        _ => "",
                    };
                    format!("{} {interpreter}", job.command.display_text())
                }
                _ => job.command.display_text(),
            },
            _ => job.command.display_text(),
        };
        format!(
            "{} {} {} {} {}",
            job.title.as_deref().unwrap_or(""),
            command,
            job.cwd.display(),
            job.job_id,
            job.run_id
        )
        .to_lowercase()
        .contains(&text)
    }
}
enum Page {
    List(i64),
    Search(Option<i64>),
}

impl Store {
    pub async fn search_tasks(
        &self,
        query: TaskQuery,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Value> {
        ensure!(before.is_none_or(|s| s > 0), "invalid search page");
        let mut value = self
            .history_page(query, Page::Search(before), limit)
            .await?;
        value["profile"] = json!(self.config.root);
        Ok(value)
    }

    pub(crate) async fn list_tasks(
        &self,
        after: i64,
        limit: u32,
        session_key: Option<String>,
        same_chat: bool,
    ) -> Result<Value> {
        if session_key.is_none() && !same_chat {
            let jobs = self.list(after, limit).await?;
            return Ok(json!({"next_cursor":jobs.last().map_or(after,|j|j.sequence),"jobs":jobs}));
        }
        ensure!(after >= 0, "cursor must be nonnegative");
        let query = TaskQuery {
            session_key,
            same_chat,
            ..Default::default()
        };
        self.history_page(query, Page::List(after), limit).await
    }

    // Archived specs live inside compressed snapshots. Bound work by records
    // scanned, advancing past nonmatches even when a whole page is empty.
    async fn history_page(&self, query: TaskQuery, page: Page, limit: u32) -> Result<Value> {
        query.validate()?;
        ensure!((1..=100).contains(&limit), "limit must be 1..100");
        self.read(move |db| {
            let tx = db.transaction()?;
            let origin = query.session_key.as_deref()
                .map(|key| crate::session::job_origin(&tx, key)).transpose()?;
            let (mut cursor, order) = match page {
                Page::List(after) => (Some(after), "sequence>?1 ORDER BY sequence"),
                Page::Search(before) => (before, "(?1 IS NULL OR sequence<?1) ORDER BY sequence DESC"),
            };
            // Active work cannot be archived. Skip terminal history entirely,
            // including when a long-running service predates many short jobs.
            let source = if query.active_only() {
                "SELECT id,rowid AS sequence FROM jobs WHERE status IN ('queued','launching','running')"
            } else {
                "SELECT id,rowid AS sequence FROM jobs UNION ALL SELECT id,sequence FROM archive_jobs"
            };
            let mut q = tx.prepare(&format!("SELECT id,sequence FROM ({source}) WHERE {order} LIMIT 129"))?;
            let rows = q.query_map(params![cursor], |r| Ok((r.get::<_,String>(0)?, r.get::<_,i64>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut jobs = Vec::new();
            let snapshot=crate::budgets::Snapshot::load(&tx)?;
            let mut scanned = 0;
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
            for (id, sequence) in rows.iter().take(128) {
                let job = crate::storage::read_scheduled(&tx,id,Some(&snapshot))?;
                scanned += 1;
                cursor = Some(*sequence);
                if query.matches(&job, origin.as_ref()) {
                    jobs.push(match page {
                        Page::List(_) => serde_json::to_value(job)?,
                        Page::Search(_) => crate::monitor::summary(job),
                    });
                }
                if jobs.len() >= limit as usize || std::time::Instant::now() >= deadline { break; }
            }
            let more = scanned < rows.len();
            if !more && matches!(page, Page::Search(_)) {
                cursor = None;
            }
            Ok(json!({"jobs":jobs,"next_cursor":cursor,"has_more":more,"scanned":scanned,"scope":"hot_and_archived","query":query,"sampled_at":now()}))
        }).await
    }
}

/// Search does not start a daemon. A stopped profile can be read offline.
pub async fn client(config: &crate::config::Config, request: crate::ipc::Request) -> Result<Value> {
    ensure!(
        matches!(
            &request,
            crate::ipc::Request::Search { .. } | crate::ipc::Request::SearchLogs { .. }
        ),
        "only search requests are supported"
    );
    // Request is JSON-roundtripped only to preserve the read-only request on an
    // unavailable connection; no mutating request is ever replayed here.
    let saved = serde_json::to_value(&request)?;
    match crate::ipc::call(config, request).await {
        Ok(value) => Ok(value),
        Err(error) if crate::client::unavailable(&error) => {
            ensure!(
                config.root.join("relay.sqlite3").exists(),
                "no recorded profile; search did not create state"
            );
            crate::ipc::dispatch(
                &Store::readonly(config.clone()),
                serde_json::from_value(saved)?,
            )
            .await
        }
        Err(error) => Err(error),
    }
}
