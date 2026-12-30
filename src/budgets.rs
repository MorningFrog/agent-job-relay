//! Admission, reservation and operator views all use the same profile snapshot.
//! Only policy and the resolved scope are durable. Occupancy comes from the runs.
use crate::core::{CommandSpec, StartSpec, validate_id};
use anyhow::{Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

const GROUPS: [&str; 5] = [
    "local",
    "background_server",
    "ai",
    "github_actions",
    "remote",
];
const MAX_PARALLEL: u32 = 64;
const MAX_WAITING: u32 = 256;
const REMOTE_DEFAULT: &str = "remote_default";
const TARGET_PREFIX: &str = "remote:";

pub(crate) fn scope(spec: &StartSpec) -> String {
    match &spec.command {
        CommandSpec::Remote { remote } => return format!("{TARGET_PREFIX}{}", remote.target_id),
        CommandSpec::GithubActions { .. } => "github_actions",
        CommandSpec::Agent { .. } => "ai",
        CommandSpec::Exec { .. } | CommandSpec::Shell { .. } if spec.background_server => {
            "background_server"
        }
        CommandSpec::Exec { .. } | CommandSpec::Shell { .. } => "local",
        CommandSpec::RetiredObservation { .. } => "retired_observation",
    }
    .into()
}

pub(crate) fn migrate(db: &mut Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('jobs') WHERE name='budget_key')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        tx.execute_batch("ALTER TABLE jobs ADD COLUMN budget_key TEXT NOT NULL DEFAULT 'local'")?;
    }
    // Old native launches are fenced by the upgrade check. Only outstanding
    // work needs a scope. Do not reserialize historical or idempotent inputs.
    let rows = tx
        .prepare("SELECT id,spec FROM jobs WHERE status IN ('queued','launching','running')")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, raw) in rows {
        tx.execute(
            "UPDATE jobs SET budget_key=? WHERE id=?",
            params![scope(&serde_json::from_str(&raw)?), id],
        )?;
    }
    tx.execute_batch("CREATE INDEX IF NOT EXISTS jobs_unfinished ON jobs(status,budget_key) WHERE status IN ('queued','launching','running');
        CREATE TABLE IF NOT EXISTS queue_policy(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL, settings TEXT NOT NULL);
        INSERT OR IGNORE INTO queue_policy VALUES(1,0,'{}');
        CREATE TABLE IF NOT EXISTS github_pacing(host TEXT PRIMARY KEY, balance_ms INTEGER NOT NULL, updated INTEGER NOT NULL, resume_at INTEGER NOT NULL);
        PRAGMA user_version=18;")?;
    tx.commit()?;
    Ok(())
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub parallel: u32,
    pub waiting: u32,
}

impl Limits {
    fn total(self) -> u32 {
        self.parallel + self.waiting
    }
}
fn defaults(key: &str) -> Limits {
    match key {
        "local" => Limits {
            parallel: 8,
            waiting: 64,
        },
        "background_server" | "ai" => Limits {
            parallel: 8,
            waiting: 8,
        },
        "remote" => Limits {
            parallel: 16,
            waiting: 32,
        },
        _ => Limits {
            parallel: 8,
            waiting: 16,
        },
    }
}

#[derive(Default)]
struct Policy {
    revision: i64,
    overrides: BTreeMap<String, Limits>,
}
impl Policy {
    fn get(&self, key: &str) -> Limits {
        self.overrides.get(key).copied().unwrap_or_else(|| {
            if key.starts_with(TARGET_PREFIX) {
                self.get(REMOTE_DEFAULT)
            } else {
                defaults(key)
            }
        })
    }
    fn load(db: &Connection) -> Result<Self> {
        let (revision, raw) = db.query_row(
            "SELECT revision,settings FROM queue_policy WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get::<_, String>(1)?)),
        )?;
        let policy = Self {
            revision,
            overrides: serde_json::from_str(&raw)?,
        };
        policy.validate()?;
        Ok(policy)
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            self.overrides
                .keys()
                .filter(|k| k.starts_with(TARGET_PREFIX))
                .count()
                <= 256,
            "at most 256 remote overrides plus the six built-in settings"
        );
        for (key, limits) in &self.overrides {
            if let Some(id) = key.strip_prefix(TARGET_PREFIX) {
                validate_id(id)?
            } else {
                ensure!(
                    GROUPS.contains(&key.as_str()) || key == REMOTE_DEFAULT,
                    "unknown budget scope: {key}"
                );
            }
            ensure!(
                (1..=MAX_PARALLEL).contains(&limits.parallel) && limits.waiting <= MAX_WAITING,
                "{key}: parallel must be 1..64 and waiting must be 0..256"
            );
        }
        let (parallel, waiting) = self.totals();
        ensure!(
            parallel <= MAX_PARALLEL && waiting <= MAX_WAITING,
            "combined limits {parallel} parallel and {waiting} waiting exceed the profile maximum of 64 parallel and 256 waiting"
        );
        Ok(())
    }
    fn totals(&self) -> (u32, u32) {
        GROUPS
            .iter()
            .map(|key| self.get(key))
            .fold((0, 0), |(p, w), l| (p + l.parallel, w + l.waiting))
    }
}

#[derive(Default, Clone, Copy)]
struct Usage {
    occupied: u32,
    queued: u32,
    waiting_upstream: u32,
}
impl Usage {
    fn total(self) -> u32 {
        self.occupied + self.queued + self.waiting_upstream
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Placement {
    pub scope: String,
    pub position: u32,
    pub reason: Reason,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Dispatching,
    Reconnecting,
    WaitingOnUpstream,
    PoolFull,
    RemoteFull,
    Ahead,
}

#[derive(Default)]
pub(crate) struct Snapshot {
    policy: Policy,
    usage: BTreeMap<String, Usage>,
    pub queued: HashMap<String, Placement>,
    remote_ready: u32,
}

impl Snapshot {
    pub(crate) fn load(db: &Connection) -> Result<Self> {
        let policy = Policy::load(db)?;
        let mut state = Self {
            policy,
            usage: BTreeMap::new(),
            queued: HashMap::new(),
            remote_ready: 0,
        };
        let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let mut waiting = Vec::new();
        let sql = if version >= 21 {
            "SELECT j.id,j.budget_key,j.status='queued',r.started IS NOT NULL,
                    EXISTS(SELECT 1 FROM workflow_nodes n WHERE n.job_id=j.id AND n.state='waiting')
             FROM jobs j JOIN runs r ON r.id=j.run_id
             WHERE j.status IN ('queued','launching','running')
             ORDER BY coalesce((SELECT n.ready_at FROM workflow_nodes n WHERE n.job_id=j.id), j.created), j.rowid"
        } else {
            "SELECT j.id,j.budget_key,j.status='queued',r.started IS NOT NULL,0
             FROM jobs j JOIN runs r ON r.id=j.run_id
             WHERE j.status IN ('queued','launching','running') ORDER BY j.rowid"
        };
        let mut q = db.prepare(sql)?;
        let mut rows = q.query([])?;
        while let Some(row) = rows.next()? {
            let key: String = row.get(1)?;
            let queued: bool = row.get(2)?;
            let reconnect = queued && row.get::<_, bool>(3)?;
            let waiting_upstream = queued && !reconnect && row.get::<_, bool>(4)?;
            if !queued || reconnect {
                state.usage.entry(key.clone()).or_default().occupied += 1;
                if key.starts_with(TARGET_PREFIX) {
                    state.usage.entry("remote".into()).or_default().occupied += 1;
                }
            }
            if queued {
                waiting.push((row.get::<_, String>(0)?, key, reconnect, waiting_upstream));
            }
        }
        let remote_free = state.free("remote");
        let mut positions = HashMap::<String, u32>::new();
        for (id, key, reconnect, waiting_upstream) in waiting {
            if waiting_upstream {
                state.usage.entry(key.clone()).or_default().waiting_upstream += 1;
                if key.starts_with(TARGET_PREFIX) {
                    state
                        .usage
                        .entry("remote".into())
                        .or_default()
                        .waiting_upstream += 1;
                }
                state.queued.insert(
                    id,
                    Placement {
                        scope: key,
                        position: 0,
                        reason: Reason::WaitingOnUpstream,
                    },
                );
                continue;
            }
            let position = positions.entry(key.clone()).or_default();
            *position += 1;
            let reason = if reconnect {
                Reason::Reconnecting
            } else {
                let available = state.policy.get(&key).parallel;
                let usage = state.usage.entry(key.clone()).or_default();
                usage.queued += 1;
                let fits = usage.occupied + usage.queued <= available;
                let first = usage.queued == 1;
                let remote = key.starts_with(TARGET_PREFIX);
                if remote {
                    state.usage.entry("remote".into()).or_default().queued += 1;
                }
                if !fits {
                    Reason::PoolFull
                } else if remote && state.remote_ready >= remote_free {
                    Reason::RemoteFull
                } else {
                    // Only the oldest eligible remote may claim first. A full
                    // target never consumes another target's turn.
                    let next = first && (!remote || state.remote_ready == 0);
                    if remote {
                        state.remote_ready += 1;
                    }
                    if next {
                        Reason::Dispatching
                    } else {
                        Reason::Ahead
                    }
                }
            };
            state.queued.insert(
                id,
                Placement {
                    scope: key,
                    position: *position,
                    reason,
                },
            );
        }
        Ok(state)
    }
    fn count(&self, key: &str) -> Usage {
        self.usage.get(key).copied().unwrap_or_default()
    }
    fn free(&self, key: &str) -> u32 {
        self.policy
            .get(key)
            .parallel
            .saturating_sub(self.count(key).occupied)
    }

    // An idle aggregate slot cannot be used to queue another task for a
    // saturated target. Keep those slots available for other targets.
    fn capacity(&self, key: &str) -> (u32, u32) {
        let usage = self.count(key);
        let limits = self.policy.get(key);
        let remaining = limits.total().saturating_sub(usage.total());
        let mut available = self
            .free(key)
            .saturating_sub(if key == "remote" {
                self.remote_ready
            } else {
                usage.queued
            })
            .min(remaining);
        if key.starts_with(TARGET_PREFIX) || key == REMOTE_DEFAULT {
            let (free, total) = self.capacity("remote");
            available = available.min(free);
            let remote_usage = self.count("remote");
            let blocked = (remote_usage.queued + remote_usage.waiting_upstream)
                .saturating_sub(self.remote_ready);
            let extra = self.policy.get("remote").waiting.saturating_sub(blocked);
            let capacity = total.min(available + extra);
            return (available, remaining.min(capacity));
        }
        (available, remaining)
    }

    pub(crate) fn admit(&self, key: &str, wait: bool) -> Result<()> {
        let (available, remaining) = self.capacity(key);
        let remote = key.starts_with(TARGET_PREFIX);
        if !wait && available == 0 {
            let scope = if remote && self.capacity("remote").0 == 0 {
                "remote"
            } else {
                key
            };
            anyhow::bail!(
                "{scope}: active job quota ({}) reached; waiting was explicitly disabled",
                self.policy.get(scope).parallel
            );
        }
        if remaining == 0 {
            let scope = if remote && self.count(key).total() < self.policy.get(key).total() {
                "remote"
            } else {
                key
            };
            let limits = self.policy.get(scope);
            anyhow::bail!(
                "{scope}: waiting job quota reached ({} waiting beyond {} execution slots); wait or cancel a queued job",
                limits.waiting,
                limits.parallel
            );
        }
        Ok(())
    }
    pub(crate) fn report(&self) -> Value {
        let mut groups = serde_json::Map::new();
        for key in GROUPS.into_iter().chain([REMOTE_DEFAULT]).chain(
            self.usage
                .keys()
                .chain(self.policy.overrides.keys())
                .map(String::as_str)
                .filter(|k| k.starts_with(TARGET_PREFIX)),
        ) {
            let limits = self.policy.get(key);
            let usage = self.count(key);
            let (available, remaining) = self.capacity(key);
            groups.insert(
                key.into(),
                json!({
                    "parallel":limits.parallel,"waiting":limits.waiting,
                    "occupied":usage.occupied,"queued":usage.queued+usage.waiting_upstream,
                    "waiting_upstream":usage.waiting_upstream,
                    "available":available,"remaining":remaining,
                    "custom":self.policy.overrides.contains_key(key)
                }),
            );
        }
        let (parallel, waiting) = self.policy.totals();
        json!({"policy":"fifo_per_scope","revision":self.policy.revision,"groups":groups,"execution_limit":parallel,"waiting_limit":waiting,
            "max_parallel":MAX_PARALLEL,"max_waiting":MAX_WAITING,
            "defaults":GROUPS.into_iter().chain([REMOTE_DEFAULT]).map(|key|(key,defaults(key))).collect::<BTreeMap<_,_>>(),
            "enabled_by_default":true,"default_timeout_seconds":crate::scheduling::DEFAULT_QUEUE_TIMEOUT_SECONDS,
            "disable_waiting":"spec.queue_timeout_seconds=0","maximum_timeout_seconds":604800})
    }
    fn change(&mut self, edit: Edit) -> Result<()> {
        ensure!(
            edit.expected_revision == self.policy.revision,
            "budget settings changed; reload before saving"
        );
        let old = &self.policy;
        let mut policy = Policy {
            revision: old.revision + 1,
            overrides: old.overrides.clone(),
        };
        if edit.reset_all {
            ensure!(edit.changes.is_empty(), "reset_all does not accept changes");
            policy.overrides.clear();
        } else {
            ensure!(!edit.changes.is_empty(), "no budget changes");
            for (key, value) in edit.changes {
                if let Some(limits) = value {
                    policy.overrides.insert(key, limits);
                } else {
                    ensure!(
                        GROUPS.contains(&key.as_str())
                            || key == REMOTE_DEFAULT
                            || key
                                .strip_prefix(TARGET_PREFIX)
                                .is_some_and(|id| validate_id(id).is_ok()),
                        "unknown budget scope: {key}"
                    );
                    policy.overrides.remove(&key);
                }
            }
        }
        policy.validate()?;
        let mut reserved = 0;
        let mut unfinished = 0;
        let mut locked = Vec::new();
        for key in GROUPS {
            let usage = self.count(key);
            let limits = policy.get(key);
            reserved += limits.parallel.max(usage.occupied);
            unfinished += limits.total().max(usage.total());
            if usage.occupied > limits.parallel || usage.total() > limits.total() {
                locked.push(key);
            }
        }
        ensure!(
            reserved <= MAX_PARALLEL && unfinished <= MAX_PARALLEL + MAX_WAITING,
            "wait for accepted tasks in {} to finish before reallocating their capacity",
            locked.join(", ")
        );
        self.policy = policy;
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub expected_revision: i64,
    #[serde(default)]
    pub reset_all: bool,
    #[serde(default)]
    pub changes: BTreeMap<String, Option<Limits>>,
}

impl crate::storage::Store {
    pub async fn budgets(&self, edit: Option<Edit>) -> Result<Value> {
        let Some(edit) = edit else {
            return self
                .read(|db| {
                    let tx = db.transaction()?;
                    Ok(Snapshot::load(&tx)?.report())
                })
                .await;
        };
        self.call(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut state = Snapshot::load(&tx)?;
            state.change(edit)?;
            tx.execute(
                "UPDATE queue_policy SET revision=?,settings=? WHERE id=1",
                params![
                    state.policy.revision,
                    serde_json::to_string(&state.policy.overrides)?
                ],
            )?;
            let report = Snapshot::load(&tx)?.report();
            tx.commit()?;
            Ok(report)
        })
        .await
    }
}

pub(crate) async fn inspect(config: &crate::config::Config) -> Result<Value> {
    match crate::ipc::call(config, crate::ipc::Request::Budgets { edit: None }).await {
        Err(error) if crate::client::unavailable(&error) => offline(config).await,
        result => result,
    }
}

pub(crate) async fn offline(config: &crate::config::Config) -> Result<Value> {
    if !config.root.join("relay.sqlite3").try_exists()? {
        return Ok(Snapshot::default().report());
    }
    crate::storage::Store::readonly(config.clone())
        .budgets(None)
        .await
}
