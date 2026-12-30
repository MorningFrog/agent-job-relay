use crate::{config::Config, core::*};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::{Notify, Semaphore};
pub(crate) const SCHEMA_VERSION: i64 = 21;
const DB_WORKERS: usize = 4;
pub(crate) fn configure_connection(db: &Connection) -> Result<()> {
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    // FULL alone uses fsync on Darwin. SQLite's fullfsync requests F_FULLFSYNC
    // there (including WAL checkpoints); other OSes ignore the stronger flag.
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL; PRAGMA fullfsync=ON;")?;
    Ok(())
}
struct CachedConnection {
    path: PathBuf,
    db: Connection,
}
#[derive(Clone)]
pub struct Store {
    pub config: Config,
    connections: Arc<Mutex<Vec<CachedConnection>>>,
    readonly_min_schema: Option<i64>,
    pub(crate) web_info: Arc<Mutex<serde_json::Value>>,
    pub(crate) job_changes: Arc<Notify>,
    pub(crate) delivery_changes: Arc<Notify>,
    pub(crate) quota: Arc<crate::quota::Monitor>,
    pub(crate) codex_refresh: Arc<Notify>,
    pub(crate) codex_rpc: Arc<Mutex<Option<crate::codex_sessions::client::RpcHandle>>>,
    pub(crate) insights_wake: Arc<Notify>,
    pub(crate) maintenance_stop: Arc<std::sync::atomic::AtomicBool>,
}
impl Store {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            readonly_min_schema: None,
            web_info: Arc::new(Mutex::new(serde_json::json!({"enabled":false}))),
            connections: Arc::new(Mutex::new(Vec::new())),
            job_changes: Arc::new(Notify::new()),
            delivery_changes: Arc::new(Notify::new()),
            quota: Arc::default(),
            codex_refresh: Arc::new(Notify::new()),
            codex_rpc: Arc::new(Mutex::new(None)),
            insights_wake: Arc::new(Notify::new()),
            maintenance_stop: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
    pub fn readonly(config: Config) -> Self {
        let mut store = Self::new(config);
        store.readonly_min_schema = Some(SCHEMA_VERSION);
        store
    }
    /// Receipt preview reads only the Goal/outbox tables shared by 0.1.29 and
    /// the current schema. All other offline inspection keeps its exact schema gate.
    pub(crate) fn readonly_goal_receipt(config: Config) -> Self {
        let mut store = Self::readonly(config);
        store.readonly_min_schema = Some(15);
        store
    }
    pub async fn call<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        self.operation(f, false).await
    }
    /// Read-only work has reserved capacity even when writers wait on SQLite.
    pub async fn read<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        self.operation(f, true).await
    }
    async fn operation<T, F>(&self, f: F, read: bool) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        static READERS: OnceLock<Arc<Semaphore>> = OnceLock::new();
        static SLOTS: OnceLock<Arc<Semaphore>> = OnceLock::new();
        let slots = if read { &READERS } else { &SLOTS };
        let permit = slots
            .get_or_init(|| Arc::new(Semaphore::new(if read { 2 } else { DB_WORKERS })))
            .clone()
            .acquire_owned()
            .await?;
        ensure!(
            self.readonly_min_schema.is_none() || read,
            "offline inspection is read-only"
        );
        let readonly_min_schema = self.readonly_min_schema;
        let path = self.config.root.join("relay.sqlite3");
        let connections = self.connections.clone();
        let job_changes = self.job_changes.clone();
        let delivery_changes = self.delivery_changes.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let metadata = std::fs::symlink_metadata(&path).ok();
            if let Some(m) = &metadata {
                ensure!(
                    m.is_file() && !crate::platform::is_link(m),
                    "database must be a regular file, not a symbolic link"
                );
            }
            let cached = connections
                .lock()
                .map_err(|_| anyhow::anyhow!("database pool poisoned"))?
                .pop()
                .filter(|cached| cached.path == path && metadata.is_some());
            let mut db = match cached {
                Some(cached) => cached.db,
                None => {
                    let db = if readonly_min_schema.is_some() {
                        Connection::open_with_flags(
                            &path,
                            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                        )?
                    } else {
                        Connection::open(&path)?
                    };
                    if let Some(min_schema) = readonly_min_schema {
                        let version =
                            db.pragma_query_value::<i64, _>(None, "user_version", |r| r.get(0))?;
                        ensure!(
                            (min_schema..=SCHEMA_VERSION).contains(&version),
                            "database schema {version} does not match runtime {} (requires schema {SCHEMA_VERSION}); use the matching AgentJobRelay runtime",
                            env!("CARGO_PKG_VERSION")
                        );
                    }
                    configure_connection(&db)?;
                    db
                }
            };
            let before = db.total_changes();
            let mut result = f(&mut db);
            let changed = db.total_changes() != before;
            // Never hand an unfinished transaction to another operation. Failed
            // connections are dropped, preserving rollback-on-close semantics.
            if !db.is_autocommit() && result.is_ok() {
                result = Err(anyhow::anyhow!(
                    "database operation left an unfinished transaction"
                ));
            }
            if result.is_ok() {
                let mut pool = connections
                    .lock()
                    .map_err(|_| anyhow::anyhow!("database pool poisoned"))?;
                if pool.len() < DB_WORKERS {
                    pool.push(CachedConnection { path, db });
                }
            } else {
                drop(db);
            }
            if changed {
                job_changes.notify_one();
                delivery_changes.notify_one();
            }
            result
        })
        .await?
    }
    pub async fn init(&self) -> Result<()> {
        let version = self
            .read(|db| Ok(db.pragma_query_value::<i64, _>(None, "user_version", |r| r.get(0))?))
            .await?;
        // Older daemons allocate rowids independently of the archive high-water
        // marks. Never migrate underneath one or an older in-flight runner.
        let _migration_lock = if version < SCHEMA_VERSION {
            Some(
                self.config
                    .migration_lock()
                    .context("stop the selected daemon before upgrading the data schema")?,
            )
        } else {
            None
        };
        self.call(|db| {
            let v: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
            ensure!(
                v <= SCHEMA_VERSION,
                "database schema is newer than this executable; downgrade refused"
            );
            if v > 0 && v < SCHEMA_VERSION {
                let running:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE status IN ('launching','running'))",[],|r|r.get(0))?;
                ensure!(!running,"finish active runs with the previous runtime before upgrading the data schema");
            }
            db.pragma_update(None, "journal_mode", "WAL")?;
            if v == 0 {
                db.execute_batch(include_str!("schema.sql"))?;
            }
            if v < 2 {
                db.execute_batch(include_str!("delivery.sql"))?;
            }
            if v < 3 {
                db.execute_batch("BEGIN IMMEDIATE; ALTER TABLE sessions ADD COLUMN endpoint_identity TEXT; PRAGMA user_version=3; COMMIT;")?;
            }
            if v < 4 {
                db.execute_batch(
                    "BEGIN IMMEDIATE;
                     ALTER TABLE runs ADD COLUMN status TEXT NOT NULL DEFAULT 'queued';
                     ALTER TABLE runs ADD COLUMN started INTEGER;
                     UPDATE runs SET status=(SELECT status FROM jobs WHERE jobs.id=runs.job_id),
                         started=(SELECT at FROM events WHERE events.run_id=runs.id AND kind='started');
                     PRAGMA user_version=4;
                     COMMIT;",
                )?;
            }
            if v < 5 {
                db.execute_batch("BEGIN IMMEDIATE; ALTER TABLE deliveries ADD COLUMN failure_kind TEXT; PRAGMA user_version=5; COMMIT;")?;
            }
            if v < 6 {
                db.execute_batch("BEGIN IMMEDIATE;
                    CREATE TABLE target_recoveries(id TEXT PRIMARY KEY, at INTEGER NOT NULL,
                        from_target TEXT NOT NULL REFERENCES targets(id),
                        to_target TEXT NOT NULL REFERENCES targets(id),
                        session_key TEXT NOT NULL REFERENCES sessions(key), details TEXT NOT NULL);
                    PRAGMA user_version=6; COMMIT;")?;
            }
            if v < 7 {
                db.execute_batch("BEGIN IMMEDIATE;
                    CREATE INDEX IF NOT EXISTS jobs_status ON jobs(status);
                    CREATE INDEX IF NOT EXISTS sessions_lease ON sessions(connected,expires);
                    CREATE INDEX IF NOT EXISTS targets_session ON targets(session_key);
                    CREATE INDEX IF NOT EXISTS deliveries_target ON deliveries(target_id);
                    CREATE INDEX IF NOT EXISTS deliveries_lease ON deliveries(status,lease_until);
                    PRAGMA user_version=7; COMMIT;")?;
            }
            if v < 8 { db.execute_batch(include_str!("maintenance.sql"))?; }
            if v < 9 {
                db.pragma_update(None, "foreign_keys", false)?;
                db.execute_batch(include_str!("monitor.sql"))?;
                db.pragma_update(None, "foreign_keys", true)?;
                ensure!(!db.prepare("PRAGMA foreign_key_check")?.exists([])?, "migration foreign-key check failed");
            }
            if v < 10 { db.execute_batch(include_str!("goal_wait.sql"))?; }
            if v < 11 { db.execute_batch(include_str!("goal_consent.sql"))?; }
            if v < 12 { db.execute_batch(include_str!("goal_feedback.sql"))?; }
            // Contract fence: older daemons must never launch the expanded queue without slot limits.
            if v < 13 { db.execute_batch("BEGIN IMMEDIATE; PRAGMA user_version=13; COMMIT;")?; }
            if v < 14 { crate::scheduling::migrate_defaults(db)?; }
            if v < 15 { db.execute_batch(include_str!("codex_sessions.sql"))?; }
            if v < 16 { db.execute_batch(include_str!("codex_sessions_v16.sql"))?; }
            if v < 17 { db.execute_batch(include_str!("ai/schema.sql"))?; }
            if v < 18 { crate::budgets::migrate(db)?; }
            if v < 19 { crate::insights::store::migrate(db)?; }
            if v < 20 { db.execute_batch(include_str!("insights/review.sql"))?; }
            if v < 21 { db.execute_batch(include_str!("workflow.sql"))?; }
            Ok(())
        })
        .await
    }
    pub async fn start(&self, spec: StartSpec) -> Result<Job> {
        self.start_for_goal(spec, None).await
    }
    pub(crate) async fn start_for_goal(
        &self,
        spec: StartSpec,
        goal_wait: Option<String>,
    ) -> Result<Job> {
        self.start_recorded(spec, goal_wait, |_, _| Ok(())).await
    }
    /// Link an accepted job to its owning record before exposing the queued
    /// job to the scheduler. Duplicate admissions never repeat this write.
    pub(crate) async fn start_recorded(
        &self,
        mut spec: StartSpec,
        goal_wait: Option<String>,
        record: impl FnOnce(&Connection, &Job) -> Result<()> + Send + 'static,
    ) -> Result<Job> {
        spec.validate()?;
        let raw = serde_json::to_string(&spec)?;
        let plan = crate::ai::prepare(self, &spec).await;
        let disk_root = self.config.root.clone();
        self.call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let (result, created) = admit_job_tx(
                &tx,
                &disk_root,
                &spec,
                &raw,
                plan,
                goal_wait.as_deref(),
                None,
            )?;
            if created {
                record(&tx, &result)?;
            }
            tx.commit()?;
            Ok(result)
        })
        .await
    }
    /// Atomically admit a multi-step DAG workflow in one SQLite transaction.
    /// Every step either commits together or rolls back with zero launched runs.
    pub(crate) async fn start_workflow_batch(
        &self,
        mut specs: Vec<StartSpec>,
        workflow: crate::workflow::WorkflowSpec,
        goal_wait: Option<String>,
    ) -> Result<(String, Vec<Job>)> {
        workflow.validate()?;
        for spec in &mut specs {
            spec.validate_batch_item()?;
        }
        let mut plans = Vec::with_capacity(specs.len());
        for spec in &specs {
            plans.push(crate::ai::prepare(self, spec).await);
        }
        let disk_root = self.config.root.clone();
        self.call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let first_key = specs[0].idempotency_key.as_deref().unwrap_or_default();
            let existing_wf = crate::workflow::existing_workflow_tx(&tx, first_key, &workflow)?;
            let session_key = specs.iter().find_map(|s| s.session.as_deref());
            let wf_id = match existing_wf {
                Some(id) => id,
                None => crate::workflow::create_workflow_tx(&tx, &workflow, session_key, now())?,
            };
            let mut resolved: std::collections::HashMap<String, (String, String)> =
                std::collections::HashMap::with_capacity(specs.len());
            let mut jobs = Vec::with_capacity(specs.len());
            for (mut spec, plan) in specs.into_iter().zip(plans) {
                let key = spec.idempotency_key.clone().unwrap_or_default();
                for dep in &mut spec.after {
                    if let Some(ref_key) = dep.key.take() {
                        let (up_job, up_run) = resolved.get(&ref_key).with_context(|| {
                            format!("after.key '{ref_key}' must reference an earlier item's idempotency_key in this batch")
                        })?;
                        dep.job_id = Some(up_job.clone());
                        dep.run_id = Some(up_run.clone());
                    }
                }
                spec.validate_options()?;
                let raw = serde_json::to_string(&spec)?;
                let (job, _) = admit_job_tx(
                    &tx,
                    &disk_root,
                    &spec,
                    &raw,
                    plan,
                    goal_wait.as_deref(),
                    Some(crate::workflow::NodeContext {
                        workflow_id: wf_id.clone(),
                        key: Some(key.clone()),
                    }),
                )?;
                ensure!(
                    job.workflow_id.as_deref() == Some(wf_id.as_str()),
                    "idempotency key '{key}' already belongs to a different workflow or standalone job"
                );
                resolved.insert(key, (job.job_id.clone(), job.run_id.clone()));
                jobs.push(job);
            }
            tx.commit()?;
            Ok((wf_id, jobs))
        })
        .await
    }
    pub async fn inspect_workflow(&self, workflow_id: String) -> Result<serde_json::Value> {
        let mut value = self
            .read(move |db| crate::workflow::inspect_tx(db, &workflow_id))
            .await?;
        value["profile"] = serde_json::json!(self.config.root);
        Ok(value)
    }
    pub async fn stop_workflow(
        &self,
        workflow_id: String,
        grace_seconds: u32,
        notify: bool,
    ) -> Result<serde_json::Value> {
        self.call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let result = crate::workflow::stop_tx(&tx, &workflow_id, grace_seconds, notify)?;
            tx.commit()?;
            Ok(result)
        })
        .await
    }
    pub async fn status(&self, j: String) -> Result<Job> {
        validate_id(&j)?;
        self.read(move |db| read_job(db, &j)).await
    }
    pub async fn list(&self, after: i64, limit: u32) -> Result<Vec<Job>> {
        ensure!(
            (1..=100).contains(&limit) && after >= 0,
            "limit must be 1..100 and cursor nonnegative"
        );
        self.read(move |db| {
            let tx=db.transaction()?;
            let db=&tx;
            let mut s = db.prepare("SELECT id FROM (SELECT rowid AS sequence,id FROM jobs UNION ALL SELECT sequence,id FROM archive_jobs) WHERE sequence>? ORDER BY sequence LIMIT ?")?;
            let ids = s
                .query_map(params![after, limit], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let snapshot = crate::budgets::Snapshot::load(db)?;
            ids.iter().map(|j| read_scheduled(db, j, Some(&snapshot))).collect()
        })
        .await
    }
    pub async fn active(&self) -> Result<Vec<Job>> {
        self.read(|db| {
            let tx=db.transaction()?;
            let snapshot=crate::budgets::Snapshot::load(&tx)?;
            let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
            let sql = if version >= 21 {
                "SELECT j.id FROM jobs j WHERE j.status IN ('queued','launching','running') ORDER BY coalesce((SELECT n.ready_at FROM workflow_nodes n WHERE n.job_id=j.id), j.created), j.rowid"
            } else {
                "SELECT id FROM jobs WHERE status IN ('queued','launching','running') ORDER BY rowid"
            };
            let mut q=tx.prepare(sql)?;
            let ids=q.query_map([],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            ids.iter().map(|j|read_scheduled(&tx,j,Some(&snapshot))).collect()
        }).await
    }
    pub async fn cancel_requested(&self, j: String) -> Result<bool> {
        self.read(move |db| {
            Ok(db.query_row("SELECT cancel FROM jobs WHERE id=?", [j], |r| r.get(0))?)
        })
        .await
    }
    pub async fn stop(&self, j: String) -> Result<Job> {
        self.stop_with(j, 5, "manual".into()).await
    }
    pub async fn stop_with(&self, j: String, grace: u32, reason: String) -> Result<Job> {
        self.stop_with_options(j, grace, reason, true).await
    }
    pub async fn stop_with_options(
        &self,
        j: String,
        grace: u32,
        reason: String,
        notify: bool,
    ) -> Result<Job> {
        validate_id(&j)?;
        ensure!(grace <= 300, "grace_seconds must be 0..300");
        self.call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            crate::monitor::stop_tx(&tx, &j, grace, &reason, notify)?;
            let job = read_job(&tx, &j)?;
            tx.commit()?;
            Ok(job)
        })
        .await
    }
    pub async fn events(&self, j: String, after: i64, limit: u32) -> Result<Vec<Event>> {
        validate_id(&j)?;
        ensure!(
            (1..=100).contains(&limit) && after >= 0,
            "invalid event limit/cursor"
        );
        self.read(move|db|{ let tx=db.transaction()?;let db=&tx; if let Some(snapshot)=crate::archive::load(db,&j)? { return crate::archive::events(&snapshot,after,limit); } read_job(db,&j)?; let mut q=db.prepare("SELECT seq,id,job_id,run_id,kind,at,payload FROM events WHERE job_id=? AND seq>? ORDER BY seq LIMIT ?")?;
            let rows=q.query_map(params![j,after,limit],|r|Ok(Event{seq:r.get(0)?,event_id:r.get(1)?,job_id:r.get(2)?,run_id:r.get(3)?,kind:r.get(4)?,at:r.get(5)?,payload:serde_json::from_str(&r.get::<_,String>(6)?).unwrap_or_default()}))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?) }).await
    }
    pub async fn finish(
        &self,
        j: String,
        state: &'static str,
        code: Option<i32>,
        signal: Option<i32>,
        detail: String,
    ) -> Result<()> {
        let state: JobState = state.parse()?;
        self.call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            finish_tx(&tx, &j, state, code, signal, &detail)?;
            tx.commit()?;
            Ok(())
        })
        .await
    }
}
pub fn read_job(db: &Connection, j: &str) -> Result<Job> {
    read_scheduled(db, j, None)
}
pub(crate) fn read_scheduled(
    db: &Connection,
    j: &str,
    snapshot: Option<&crate::budgets::Snapshot>,
) -> Result<Job> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let queue_column = if version >= 14 {
        "j.queue_timeout_seconds"
    } else {
        "json_extract(j.spec,'$.queue_timeout_seconds')"
    };
    let sql = format!(
        "SELECT j.id,j.run_id,j.status,j.spec,j.created,j.updated,j.cancel,r.runner_pid,r.runner_identity,r.workload_pid,r.workload_identity,r.exit_code,r.signal,r.detail,j.rowid,r.attempt,r.status,r.started,r.ended,{queue_column} FROM jobs j JOIN runs r ON r.id=j.run_id WHERE j.id=?"
    );
    let row = db
        .query_row(&sql, [j], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, bool>(6)?,
                r.get::<_, Option<u32>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<u32>>(9)?,
                r.get::<_, Option<String>>(10)?,
                r.get::<_, Option<i32>>(11)?,
                r.get::<_, Option<i32>>(12)?,
                r.get::<_, Option<String>>(13)?,
                r.get::<_, i64>(14)?,
                r.get::<_, u32>(15)?,
                r.get::<_, String>(16)?,
                r.get::<_, Option<i64>>(17)?,
                r.get::<_, Option<i64>>(18)?,
                r.get::<_, Option<u32>>(19)?,
            ))
        })
        .optional()?;
    let Some((
        job_id,
        run_id,
        status,
        spec,
        created_at,
        updated_at,
        cancel_requested,
        runner_pid,
        runner_identity,
        workload_pid,
        workload_identity,
        exit_code,
        signal,
        detail,
        sequence,
        attempt,
        run_status,
        started_at,
        ended_at,
        queue_timeout,
    )) = row
    else {
        return crate::archive::load(db, j)?
            .map(|s| s.job)
            .ok_or_else(|| anyhow::anyhow!("job not found"));
    };
    let spec: StartSpec = serde_json::from_str(&spec)?;
    let run = Run {
        run_id: run_id.clone(),
        job_id: job_id.clone(),
        attempt,
        status: run_status.parse()?,
        started_at,
        ended_at,
        runner_pid,
        runner_identity: runner_identity.clone(),
        workload_pid,
        workload_identity: workload_identity.clone(),
        exit_code,
        signal,
    };
    let scheduling = if status == "queued" && version >= 18 {
        let loaded;
        let state = match snapshot {
            Some(v) => v,
            None => {
                loaded = crate::budgets::Snapshot::load(db)?;
                &loaded
            }
        };
        state.queued.get(j).cloned()
    } else {
        None
    };
    let node = crate::workflow::read(db, &job_id)?;
    let workflow_id = node.as_ref().and_then(|n| n.workflow_id.clone());
    let queue_base = node.as_ref().and_then(|n| n.ready_at).unwrap_or(created_at);
    let deps = node.filter(|n| !n.edges.is_empty() || n.root_cause.is_some());
    let queue = queue_timeout
        .filter(|seconds| *seconds > 0)
        .map(|seconds| QueueInfo {
            timeout_seconds: u64::from(seconds),
            expires_at: queue_base.saturating_add(i64::from(seconds) * 1000),
            position: scheduling
                .as_ref()
                .filter(|s| s.position > 0)
                .map(|s| s.position),
        });
    let reconnecting = version >= 18 && status == "running" && spec.command.is_external()
        && db.query_row("SELECT EXISTS(SELECT 1 FROM runtime_observations WHERE job_id=? AND json_extract(data,'$.external.connection')='disconnected')", [j], |r|r.get::<_,bool>(0))?;
    Ok(Job {
        reconnecting,
        ai: if matches!(spec.command, CommandSpec::Agent { .. }) {
            Some(crate::ai::record(db, &run_id)?)
        } else {
            None
        },
        queue,
        scheduling,
        title: spec.title,
        background_server: spec.background_server,
        workflow_id,
        deps,
        notify_terminal: spec.notify_terminal,
        run,
        sequence,
        job_id,
        run_id,
        status: status.parse()?,
        command: spec.command,
        cwd: spec.cwd,
        origin: spec
            .session
            .as_deref()
            .map(|key| crate::session::job_origin(db, key))
            .transpose()?,
        session: spec.session,
        created_at,
        updated_at,
        cancel_requested,
        runner_pid,
        runner_identity,
        workload_pid,
        workload_identity,
        exit_code,
        signal,
        detail,
    })
}
fn admit_job_tx(
    tx: &Connection,
    disk_root: &std::path::Path,
    spec: &StartSpec,
    raw: &str,
    plan: Result<Option<crate::ai::Plan>>,
    goal_wait: Option<&str>,
    wf_ctx: Option<crate::workflow::NodeContext>,
) -> Result<(Job, bool)> {
    if let Some(key) = &spec.idempotency_key
        && let Some((id, old)) = tx
            .query_row("SELECT id,spec FROM jobs WHERE idem=?", [key], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .optional()?
    {
        ensure!(
            old == raw,
            "idempotency key already used with a different specification"
        );
        crate::goal_wait::check_retry(tx, &id, goal_wait)?;
        return Ok((read_job(tx, &id)?, false));
    }
    if let Some(key) = &spec.idempotency_key
        && let Some((id, hash)) = tx
            .query_row(
                "SELECT id,spec_hash FROM archive_jobs WHERE idem=?",
                [key],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
    {
        ensure!(
            hash == crate::archive::hash(raw.as_bytes()),
            "idempotency key already used with a different specification"
        );
        crate::goal_wait::check_retry(tx, &id, goal_wait)?;
        return Ok((read_job(tx, &id)?, false));
    }
    crate::maintenance::admit_disk(tx, disk_root)?;
    ensure!(
        tx.pragma_query_value::<i64, _>(None, "user_version", |r| r.get(0))? == SCHEMA_VERSION,
        "default queuing requires schema {SCHEMA_VERSION}; finish older runs and upgrade this profile first"
    );
    let queue_timeout = spec
        .queue_timeout_seconds
        .unwrap_or(crate::scheduling::DEFAULT_QUEUE_TIMEOUT_SECONDS);
    if goal_wait.is_none()
        && let Some(session) = &spec.session
    {
        for related in crate::session::related_restarted_desktop_keys(tx, session)? {
            ensure!(
                !tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM goal_consents WHERE session_key=? AND status IN ('pending','asking','approved') AND expires>? AND (job_limit=0 OR used<job_limit))",
                    params![related, now()],
                    |r| r.get::<_, bool>(0)
                )?,
                "this request needs its approved goal-wait binding; ordinary submission cannot bypass pause consent"
            );
            ensure!(
                !tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM goal_waits WHERE session_key=? AND (status IN ('prepared','sealed','pausing','waiting','resuming') OR (status='resumed' AND feedback_delivery IS NOT NULL)) AND expires>?)",
                    params![related, now()],
                    |r| r.get::<_, bool>(0)
                )?,
                "this chat has a required goal handoff; preserve its goal_wait_id binding instead of submitting ordinary work"
            );
        }
    }
    let scope_key = crate::budgets::scope(spec);
    let t = now();
    let graph = crate::workflow::plan_admit(tx, spec, queue_timeout, t, wf_ctx)?;
    crate::budgets::Snapshot::load(tx)?.admit(&scope_key, queue_timeout > 0)?;
    let total: i64 = tx.query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))?;
    ensure!(
        total < 10000,
        "job history quota (10000) reached; archive state before starting more jobs"
    );
    let j = id();
    let r = id();
    let nonce = id();
    let sequence = next_sequence(tx, "jobs")?;
    tx.execute(
        "INSERT INTO jobs(rowid,id,run_id,spec,idem,status,created,updated,queue_timeout_seconds,budget_key) VALUES(?,?,?,?,?,'queued',?,?,?,?)",
        params![
            sequence,
            j,
            r,
            raw,
            spec.idempotency_key,
            t,
            t,
            (queue_timeout > 0).then_some(queue_timeout as u32),
            scope_key
        ],
    )?;
    tx.execute(
        "INSERT INTO runs(id,job_id,attempt,nonce) VALUES(?,?,1,?)",
        params![r, j, nonce],
    )?;
    if let Some(plan) = graph {
        plan.record_tx(tx, &j, &r)?;
    }
    crate::ai::admit(tx, spec, plan?, &j, &r)?;
    if let Some(wait) = goal_wait {
        crate::goal_wait::attach(tx, wait, &j, &r, spec)?;
    }
    if let Some(key) = &spec.session {
        crate::session::add_target(tx, &j, key)?;
    }
    for rule in &spec.monitor_rules {
        crate::monitor::add_rule(tx, &j, rule)?;
    }
    Ok((read_job(tx, &j)?, true))
}

pub fn finish_tx(
    tx: &Connection,
    j: &str,
    state: JobState,
    code: Option<i32>,
    signal: Option<i32>,
    detail: &str,
) -> Result<()> {
    struct FinishItem {
        job_id: String,
        state: JobState,
        code: Option<i32>,
        signal: Option<i32>,
        detail: String,
        skip: Option<crate::workflow::SkipInfo>,
    }
    let mut worklist = std::collections::VecDeque::from([FinishItem {
        job_id: j.to_owned(),
        state,
        code,
        signal,
        detail: detail.to_owned(),
        skip: None,
    }]);
    let mut settled_workflows: std::collections::HashMap<String, (String, String, JobState)> =
        std::collections::HashMap::new();
    while let Some(item) = worklist.pop_front() {
        ensure!(item.state.is_terminal(), "invalid terminal state");
        let job = read_job(tx, &item.job_id)?;
        if job.status.is_terminal() {
            continue;
        }
        let t = now();
        tx.execute(
            "UPDATE jobs SET status=?,updated=? WHERE id=?",
            params![item.state, t, item.job_id],
        )?;
        tx.execute(
            "UPDATE runs SET exit_code=?,signal=?,detail=?,ended=?,status=? WHERE id=?",
            params![
                item.code,
                item.signal,
                item.detail,
                t,
                item.state,
                job.run_id
            ],
        )?;
        crate::workflow::on_finish_self_tx(tx, &item.job_id, item.skip.as_ref())?;
        crate::delivery::supersede_alerts(tx, Some(&item.job_id), t)?;
        let wf_meta = crate::workflow::job_workflow_tx(tx, &item.job_id)?;
        let enqueue_now = match wf_meta.as_ref().map(|m| m.notify.as_str()) {
            Some("workflow" | "none") => false,
            _ => job.notify_terminal,
        };
        let mut payload = serde_json::json!({
            "detail": item.detail,
            "exit_code": item.code,
            "signal": item.signal,
            "progress": crate::progress::final_summary(tx, &item.job_id)?
        });
        if let Some(skip) = &item.skip {
            payload["deps"] = serde_json::to_value(skip)?;
        }
        insert_event_with_notify(
            tx,
            &item.job_id,
            &job.run_id,
            item.state.as_str(),
            payload,
            enqueue_now,
        )?;
        let this_outcome = crate::workflow::FailureCause::from_outcome(
            &item.job_id,
            &job.run_id,
            item.state,
            item.code,
            item.signal,
            &item.detail,
        );
        let propagated_root = item
            .skip
            .as_ref()
            .map(|skip| skip.root_cause.clone())
            .unwrap_or_else(|| this_outcome.clone());
        for child in crate::workflow::resolve_outgoing_tx(
            tx,
            &item.job_id,
            &job.run_id,
            item.state,
            &this_outcome,
            &propagated_root,
            t,
        )? {
            worklist.push_back(FinishItem {
                job_id: child.job_id,
                state: JobState::Cancelled,
                code: None,
                signal: None,
                detail: child.detail,
                skip: Some(child.skip),
            });
        }
        if let Some(meta) = wf_meta {
            if meta.fail_fast
                && matches!(
                    item.state,
                    JobState::Failed | JobState::Timeout | JobState::Orphaned
                )
            {
                for sib in crate::workflow::fail_fast_siblings_tx(
                    tx,
                    &meta.workflow_id,
                    &item.job_id,
                    &this_outcome,
                )? {
                    worklist.push_back(FinishItem {
                        job_id: sib.job_id,
                        state: JobState::Cancelled,
                        code: None,
                        signal: None,
                        detail: sib.detail,
                        skip: Some(sib.skip),
                    });
                }
            }
            settled_workflows.insert(
                meta.workflow_id,
                (item.job_id.clone(), job.run_id.clone(), item.state),
            );
        }
    }
    let t = now();
    for (wf_id, (fin_job, fin_run, fin_state)) in settled_workflows {
        crate::workflow::settle_workflow_tx(tx, &wf_id, &fin_job, &fin_run, fin_state, t)?;
    }
    Ok(())
}
pub fn insert_event(
    tx: &Connection,
    j: &str,
    r: &str,
    kind: &str,
    payload: serde_json::Value,
) -> Result<()> {
    insert_event_with_notify(tx, j, r, kind, payload, true)
}
fn insert_event_with_notify(
    tx: &Connection,
    j: &str,
    r: &str,
    kind: &str,
    payload: serde_json::Value,
    notify_terminal: bool,
) -> Result<()> {
    let payload = serde_json::to_string(&payload)?;
    ensure!(payload.len() <= 8192, "event payload too large");
    tx.execute(
        "INSERT INTO events(id,job_id,run_id,kind,at,payload) VALUES(?,?,?,?,?,?)",
        params![id(), j, r, kind, now(), payload],
    )?;
    if terminal(kind) && notify_terminal {
        let event: String = tx.query_row(
            "SELECT id FROM events WHERE run_id=? AND kind=?",
            params![r, kind],
            |row| row.get(0),
        )?;
        let mut q = tx.prepare("SELECT id FROM targets WHERE job_id=? AND active=1")?;
        let targets = q
            .query_map([j], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(q);
        for target in targets {
            crate::session::enqueue(tx, &event, &target, now())?;
        }
    }
    Ok(())
}

/// Preserve cursors when the largest hot row is moved into cold storage.
pub(crate) fn next_sequence(db: &Connection, table: &str) -> Result<i64> {
    ensure!(
        ["jobs", "targets", "deliveries"].contains(&table),
        "unknown cursor sequence"
    );
    // max(rowid) also admits older fixtures/imports that used SQLite allocation.
    Ok(db.query_row(&format!("UPDATE sequence_highwater SET value=max(value,(SELECT coalesce(max(rowid),0) FROM {table}))+1 WHERE name=? RETURNING value"),[table],|r|r.get(0))?)
}
