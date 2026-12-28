//! Account observations only. This monitor has no authority to submit work.
mod alerts;
use crate::{codex_sessions::QuotaView, core::now, deployment::digest, storage::Store};
use alerts::{Ledger, Settings};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{sync::Mutex, time::Duration};
use tokio::sync::{Mutex as AsyncMutex, Notify};
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

#[derive(Clone, Serialize)]
pub(crate) struct Window {
    pub group: String,
    pub label: String,
    pub remaining: Option<f64>,
    minutes: Option<i64>,
    reset: Option<i64>,
    #[serde(skip)]
    pub raw_reset: Option<String>,
    #[serde(skip)]
    bucket: String,
}
fn short(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(80).collect()
}
pub(crate) fn agy_windows(data: &Value) -> Result<Vec<Window>> {
    ensure!(data["status"] == "SUCCESS", "usage unavailable");
    let mut windows = vec![];
    for group in data["command"]["data"]["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .take(16)
    {
        let Some(name) = group["name"].as_str() else {
            continue;
        };
        for bucket in group["buckets"].as_array().into_iter().flatten().take(8) {
            let label = bucket["name"].as_str().unwrap_or_default();
            let raw_reset = bucket["reset_time"]
                .as_str()
                .filter(|s| s.len() < 60)
                .map(String::from);
            let reset = raw_reset
                .as_deref()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.timestamp_millis());
            let minutes = match bucket["window"].as_str() {
                Some("weekly") => Some(10080),
                Some("5h") => Some(300),
                _ => None,
            };
            let remaining = bucket["remaining_fraction"]
                .as_f64()
                .filter(|n| (0.0..=1.0).contains(n))
                .map(|n| n * 100.);
            windows.push(Window {
                group: short(name),
                label: short(label),
                minutes,
                remaining,
                reset,
                raw_reset,
                bucket: digest(
                    format!("{name}\0{}", bucket["id"].as_str().unwrap_or(label)).as_bytes(),
                ),
            });
        }
    }
    ensure!(!windows.is_empty(), "no quota buckets");
    Ok(windows)
}

#[derive(Clone, Default, Serialize)]
struct Snapshot {
    status: &'static str,
    observed: Option<i64>,
    attempted: Option<i64>,
    scope: String,
    windows: Vec<Window>,
}
impl Snapshot {
    fn fresh(&self, at: i64, ttl: i64) -> bool {
        self.status == "ok"
            && self
                .observed
                .is_some_and(|time| (0..=ttl).contains(&at.saturating_sub(time)))
    }
    fn fail(&mut self) {
        self.status = "error";
        self.attempted = Some(now());
    }
}
#[derive(Default, Clone, Serialize)]
struct Sources {
    codex: Snapshot,
    agy: Snapshot,
}
#[derive(Default)]
pub(crate) struct Monitor {
    sources: Mutex<Sources>,
    ledger: AsyncMutex<Option<Ledger>>,
    changes: Notify,
    agy_refresh: Notify,
    policy_changed: Notify,
    codex_requested: Mutex<i64>,
}
impl Monitor {
    pub fn codex(&self, view: &QuotaView, status: &'static str, at: i64) {
        let scope = view
            .account_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| digest(s.as_bytes())[..16].to_owned())
            .unwrap_or_default();
        let windows = view
            .windows
            .iter()
            .take(128)
            .map(|w| Window {
                group: short(&w.limit_id),
                label: w.label.clone(),
                minutes: w.window_duration_mins,
                reset: w.resets_at,
                remaining: w.used_percent.map(|v| (100 - v) as f64),
                raw_reset: None,
                bucket: digest(w.limit_id.as_bytes()),
            })
            .collect();
        self.sources.lock().unwrap().codex = Snapshot {
            status,
            scope,
            windows,
            observed: Some(at),
            attempted: Some(at),
        };
        self.changes.notify_one();
    }
    pub fn codex_error(&self) {
        self.sources.lock().unwrap().codex.fail();
    }
    fn current(&self, at: i64) -> Sources {
        let mut sources = self.sources.lock().unwrap().clone();
        for (s, ttl) in [
            (&mut sources.codex, 6 * MINUTE),
            (&mut sources.agy, 16 * MINUTE),
        ] {
            if s.status == "ok" && !s.fresh(at, ttl) {
                s.status = "stale";
            }
        }
        sources
    }
    pub(crate) fn min_remaining_pct(&self, tool: &str, at: i64) -> Option<f64> {
        let sources = self.current(at);
        let snap = match tool {
            "codex" => &sources.codex,
            "agy" => &sources.agy,
            _ => return None,
        };
        if snap.status != "ok" {
            return None;
        }
        snap.windows
            .iter()
            .filter_map(|w| w.remaining)
            .reduce(f64::min)
    }
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Operation {
    Read,
    AgySnapshot,
    Summary,
    Refresh { provider: Provider },
    Save { settings: Settings },
    Dismiss { id: String },
    Snooze { id: String },
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Provider {
    Codex,
    Agy,
    All,
}

pub(crate) async fn handle(store: &Store, op: Operation) -> Result<Value> {
    let m = &store.quota;
    let mut guard = m.ledger.lock().await;
    let ledger = guard
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("unavailable"))?;
    let at = now();
    match op {
        Operation::AgySnapshot => return Ok(json!(m.current(at).agy)),
        Operation::Summary => return Ok(json!({"active":ledger.active(&m.current(at),at)})),
        Operation::Read => {}
        Operation::Refresh { provider } => {
            if matches!(provider, Provider::Codex | Provider::All) {
                let mut last = m.codex_requested.lock().unwrap();
                if at - *last >= 5000 {
                    *last = at;
                    store.codex_refresh.notify_one();
                }
            }
            if matches!(provider, Provider::Agy | Provider::All) {
                let mut sources = m.sources.lock().unwrap();
                if sources.agy.status != "refreshing"
                    && sources.agy.attempted.is_none_or(|v| at - v >= 5000)
                {
                    sources.agy.status = "refreshing";
                    m.agy_refresh.notify_one();
                }
            }
        }
        mutation => {
            let mut next = ledger.clone();
            match mutation {
                Operation::Save { mut settings } => {
                    settings.validate()?;
                    next.settings = settings;
                }
                Operation::Dismiss { id } => next.defer(&id, at, true)?,
                Operation::Snooze { id } => next.defer(&id, at, false)?,
                _ => unreachable!(),
            }
            next.save(store).await?;
            if next.settings.monitor_agy != ledger.settings.monitor_agy {
                m.policy_changed.notify_one();
            }
            *ledger = next;
            m.changes.notify_one();
        }
    }
    let sources = m.current(at);
    Ok(
        json!({"sources":sources,"settings":ledger.settings,"history":ledger.history,"active":ledger.active(&sources,at)}),
    )
}

async fn monitor_agy(store: &Store) {
    let m = &store.quota;
    let mut due = 0;
    let mut retry = MINUTE;
    let mut manual = false;
    loop {
        let enabled = m
            .ledger
            .lock()
            .await
            .as_ref()
            .is_some_and(|l| l.settings.monitor_agy);
        let at = now();
        if manual || (enabled && at >= due) {
            manual = false;
            m.sources.lock().unwrap().agy.status = "refreshing";
            let result =
                tokio::time::timeout(Duration::from_secs(32), crate::ai::agy_quota(&store.config))
                    .await;
            let mut sources = m.sources.lock().unwrap();
            if let Ok(Ok((scope, windows))) = result {
                retry = MINUTE;
                let near = windows.iter().any(|w| {
                    w.minutes == Some(10080)
                        && w.reset.is_some_and(|t| (1..=24 * HOUR).contains(&(t - at)))
                });
                let completed = now();
                due = completed + if near { 5 * MINUTE } else { 15 * MINUTE };
                sources.agy = Snapshot {
                    scope,
                    windows,
                    observed: Some(completed),
                    attempted: Some(completed),
                    status: "ok",
                };
            } else {
                sources.agy.fail();
                due = at + retry;
                retry = (retry * 2).min(15 * MINUTE);
            }
            m.changes.notify_one();
        }
        tokio::select! {
            _=m.agy_refresh.notified()=>{
                manual=m.sources.lock().unwrap().agy.attempted.is_none_or(|v|now()-v>=5000);
            },
            _=m.policy_changed.notified()=>due=0,
            _=tokio::time::sleep(Duration::from_millis((due-now()).clamp(1000,60000) as u64)),if enabled=>{}
        }
    }
}

async fn reminders(store: &Store) {
    let m = &store.quota;
    loop {
        if let Err(e) = alerts::check(store).await {
            tracing::warn!(error=%e,"quota reminder unavailable");
        }
        tokio::select! {
            _=m.changes.notified()=>{},
            _=tokio::time::sleep(Duration::from_secs(30))=>{}
        }
    }
}
pub(crate) async fn run(store: Store) {
    loop {
        match Ledger::load(&store).await {
            Ok(l) => {
                *store.quota.ledger.lock().await = Some(l);
                break;
            }
            Err(e) => tracing::warn!(error=%e,"quota settings unavailable"),
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
    tokio::join!(monitor_agy(&store), reminders(&store));
}
