use super::*;
use rusqlite::{Connection, OptionalExtension};
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    pub(super) monitor_agy: bool,
    codex: bool,
    agy: bool,
    desktop: bool,
    chinese: bool,
    stages: [Stage; 3],
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stage {
    hours: u8,
    percent: u8,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            monitor_agy: false,
            codex: true,
            agy: true,
            desktop: false,
            chinese: false,
            stages: [
                Stage {
                    hours: 24,
                    percent: 50,
                },
                Stage {
                    hours: 12,
                    percent: 30,
                },
                Stage {
                    hours: 3,
                    percent: 15,
                },
            ],
        }
    }
}
impl Settings {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            self.stages
                .iter()
                .all(|v| (1..=168).contains(&v.hours) && (1..=100).contains(&v.percent))
                && self.stages.windows(2).all(|w| w[0].hours > w[1].hours),
            "invalid reminder stages"
        );
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
struct Cycle {
    reset: i64,
    stage: usize,
    muted: bool,
    snooze: Option<i64>,
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Alert {
    id: String,
    provider: String,
    group: String,
    at: i64,
    reset: i64,
    remaining: f64,
    hours: u8,
    desktop: String,
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub(super) struct Ledger {
    pub settings: Settings,
    cycles: BTreeMap<String, Cycle>,
    pub history: Vec<Alert>,
}
fn open(path: std::path::PathBuf) -> Result<Connection> {
    let _file = crate::platform::private_file(&path)?;
    let db = Connection::open(path)?;
    crate::storage::configure_connection(&db)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS ledger(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL)",
    )?;
    Ok(db)
}
impl Ledger {
    pub async fn load(store: &Store) -> Result<Self> {
        let path = store.config.root.join("quota.sqlite3");
        tokio::task::spawn_blocking(move || {
            let data = open(path)?
                .query_row("SELECT data FROM ledger WHERE id=1", [], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?;
            let ledger: Self = match data {
                Some(s) => serde_json::from_str(&s)?,
                None => Self::default(),
            };
            ledger.settings.validate()?;
            Ok(ledger)
        })
        .await?
    }
    pub async fn save(&self, store: &Store) -> Result<()> {
        let path = store.config.root.join("quota.sqlite3");
        let data = serde_json::to_string(self)?;
        tokio::task::spawn_blocking(move || {
            open(path)?.execute(
                "INSERT INTO ledger VALUES(1,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data",
                [data],
            )?;
            Ok(())
        })
        .await?
    }
    pub fn defer(&mut self, id: &str, at: i64, mute: bool) -> Result<()> {
        let c = self
            .cycles
            .get_mut(id)
            .filter(|c| !c.muted && c.reset > at)
            .ok_or_else(|| anyhow::anyhow!("expired reminder"))?;
        c.muted = mute;
        c.snooze = (!mute).then_some(at + HOUR);
        Ok(())
    }
    // Never propose a reminder based on a pending, stale or anonymous reading.
    fn eligible(&self, sources: &Sources, at: i64) -> Vec<(usize, Alert)> {
        let mut rows = vec![];
        for (provider, s, enabled, ttl) in [
            ("codex", &sources.codex, self.settings.codex, 6 * MINUTE),
            ("agy", &sources.agy, self.settings.agy, 16 * MINUTE),
        ] {
            if !enabled || s.scope.is_empty() || !s.fresh(at, ttl) {
                continue;
            }
            for w in &s.windows {
                let (Some(10080), Some(reset), Some(remaining)) = (w.minutes, w.reset, w.remaining)
                else {
                    continue;
                };
                let left = reset.saturating_sub(at);
                let Some((stage, rule)) =
                    self.settings
                        .stages
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, r)| {
                            left > 0
                                && left <= i64::from(r.hours) * HOUR
                                && remaining >= f64::from(r.percent)
                        })
                else {
                    continue;
                };
                let id = digest(format!("{provider}:{}:{}:{reset}", s.scope, w.bucket).as_bytes());
                rows.push((
                    stage,
                    Alert {
                        id,
                        provider: provider.into(),
                        group: w.group.clone(),
                        at,
                        reset,
                        remaining,
                        hours: rule.hours,
                        desktop: if self.settings.desktop {
                            "unconfirmed"
                        } else {
                            "off"
                        }
                        .into(),
                    },
                ));
            }
        }
        rows
    }
    pub fn active(&self, sources: &Sources, at: i64) -> Vec<Alert> {
        self.eligible(sources, at)
            .into_iter()
            .filter_map(|(_, a)| {
                let c = self.cycles.get(&a.id)?;
                (!c.muted && c.snooze.is_none()).then_some(a)
            })
            .collect()
    }
    fn record(&mut self, sources: &Sources, at: i64) -> usize {
        self.cycles.retain(|_, c| c.reset > at);
        let mut count = 0;
        for (stage, alert) in self.eligible(sources, at) {
            if let Some(c) = self.cycles.get(&alert.id) {
                if c.muted || c.snooze.map_or(stage <= c.stage, |until| at < until) {
                    continue;
                }
            } else if self.cycles.len() >= 1024 {
                continue;
            }
            self.cycles.insert(
                alert.id.clone(),
                Cycle {
                    reset: alert.reset,
                    stage,
                    muted: false,
                    snooze: None,
                },
            );
            self.history.insert(0, alert);
            count += 1;
        }
        self.history.truncate(256);
        count
    }
}
pub(super) async fn check(store: &Store) -> Result<()> {
    let m = &store.quota;
    let mut guard = m.ledger.lock().await;
    let ledger = guard.as_mut().unwrap();
    let at = now();
    let mut next = ledger.clone();
    let count = next.record(&m.current(at), at);
    if count == 0 && next.cycles.len() == ledger.cycles.len() {
        return Ok(());
    }
    // Commit before invoking native UI. No replay of an uncertain submission.
    next.save(store).await?;
    *ledger = next;
    if !ledger.settings.desktop || count == 0 {
        return Ok(());
    }
    let chinese = ledger.settings.chinese;
    let message = ledger.history[..count]
        .iter()
        .take(4)
        .map(|a| {
            let name = if a.provider == "codex" {
                "Codex"
            } else {
                "Antigravity"
            };
            let percent = a.remaining.floor();
            let minutes = (a.reset - at + MINUTE - 1) / MINUTE;
            if chinese {
                format!(
                    "{name} 剩余 {percent}%，{} 小时 {} 分钟后重置",
                    minutes / 60,
                    minutes % 60
                )
            } else {
                format!(
                    "{name} {percent}% left, resets in {}h {}m",
                    minutes / 60,
                    minutes % 60
                )
            }
        })
        .collect::<Vec<_>>()
        .join(" · ");
    drop(guard);
    let result = crate::platform::notify_quota(chinese, &message).await;
    let mut guard = m.ledger.lock().await;
    let ledger = guard.as_mut().unwrap();
    for alert in &mut ledger.history[..count] {
        alert.desktop = if result.is_ok() {
            "submitted"
        } else {
            "failed"
        }
        .into();
    }
    ledger.save(store).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{codex_sessions::parse_quota, config::Config};

    fn sample(m: &Monitor, at: i64, reset: i64, used: Value) {
        let view = parse_quota(&json!({"accountId":"private","ordinaryUsageAllowed":true,
          "rateLimits":{"limitId":"codex","primary":{"windowDurationMins":300,"usedPercent":0,"resetsAt":reset},
              "secondary":{"windowDurationMins":10080,"usedPercent":used,"resetsAt":reset}}}));
        if used.is_null() {
            assert!(!view.available);
        }
        m.codex(&view, "ok", at);
    }
    #[test]
    fn only_fresh_explicit_weeks_qualify() {
        let m = Monitor::default();
        let mut l = Ledger::default();
        let at = now();
        let reset = at + 12 * HOUR;
        for used in [Value::Null, json!(-1), json!(71)] {
            sample(&m, at, reset, used);
            assert_eq!(l.record(&m.current(at), at), 0);
        }
        sample(&m, at, reset, json!(70));
        assert_eq!(l.record(&m.current(at + 7 * MINUTE), at + 7 * MINUTE), 0);
        m.codex_error();
        assert_eq!(l.record(&m.current(at), at), 0);
        sample(&m, at, reset, json!(70));
        assert_eq!(l.record(&m.current(at), at), 1);
        assert_eq!(l.history[0].hours, 12);
        assert!(!json!(m.current(at)).to_string().contains("private"));
        sample(&m, reset, reset, json!(0));
        assert_eq!(l.record(&m.current(reset), reset), 0);
    }

    #[test]
    fn agy_groups_and_incomplete_windows_are_independent() {
        let at = chrono::DateTime::parse_from_rfc3339("2026-12-17T10:00:00Z")
            .unwrap()
            .timestamp_millis();
        let reset = "2026-12-17T14:00:00+02:00";
        let windows=agy_windows(&json!({"status":"SUCCESS","command":{"data":{"groups":[
            {"name":"A","buckets":[{"window":"weekly","remaining_fraction":0.85,"reset_time":reset},
             {"window":"5h","name":"Weekly","remaining_fraction":1,"reset_time":reset},
             {"window":"weekly","remaining_fraction":0.99},
             {"window":"monthly","name":"Weekly","remaining_fraction":1,"reset_time":reset}]},
            {"name":"B","buckets":[{"window":"weekly","remaining_fraction":0.15,"reset_time":reset}]}]}}})).unwrap();
        let mut sources = Sources::default();
        sources.agy = Snapshot {
            status: "ok",
            scope: "installation".into(),
            observed: Some(at),
            windows,
            ..Default::default()
        };
        let mut l = Ledger::default();
        assert_eq!(l.record(&sources, at), 2);
        assert_eq!(l.history[0].reset, at + 2 * HOUR);
        assert_eq!(l.history[0].hours, 3);
        assert_eq!(l.record(&sources, at), 0);
        sources.agy.fail();
        assert!(l.active(&sources, at).is_empty());
    }
    #[tokio::test]
    async fn persisted_stages_snooze_and_mute_end_at_new_cycle() -> Result<()> {
        let dir = tempfile::tempdir_in(
            std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
                .join("target"),
        )?;
        let store = Store::new(Config::new(Some(dir.path().to_owned()))?);
        let m = &store.quota;
        let at = now();
        let reset = at + 20 * HOUR;
        sample(m, at, reset, json!(10));
        let mut l = Ledger::load(&store).await?;
        assert_eq!(l.record(&m.current(at), at), 1);
        l.save(&store).await?;
        let mut l = Ledger::load(&store).await?;
        assert_eq!(l.record(&m.current(at), at), 0);
        let id = l.history[0].id.clone();
        l.defer(&id, at, false)?;
        assert!(l.active(&m.current(at), at).is_empty());
        for hours in [1, 10] {
            let later = at + hours * HOUR;
            sample(m, later, reset, json!(10));
            assert_eq!(l.record(&m.current(later), later), 1);
        }
        l.defer(&id, at + 10 * HOUR, true)?;
        l.save(&store).await?;
        let mut l = Ledger::load(&store).await?;
        let later = reset - HOUR;
        sample(m, later, reset, json!(10));
        assert_eq!(l.record(&m.current(later), later), 0);
        sample(m, later, reset + HOUR, json!(10));
        assert_eq!(l.record(&m.current(later), later), 1);
        assert_eq!(l.history.len(), 4);
        Ok(())
    }
}
