//! One token bucket per profile and GitHub host, shared by observer processes.
//! Callers defer through the observer loop so stop, rules and timeouts stay live.
use super::ActionsSpec;
use crate::{core::now, storage::Store};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::time::Duration;
use tokio::time::Instant;

const COST: i64 = 1000;
const BURST: i64 = 4 * COST;
const COOLDOWN_MS: i64 = 60_000;

#[derive(Debug)]
enum Permit {
    After(Duration),
    Granted { watchers: u64 },
}

fn take(db: &mut Connection, host: &str, detail: bool, at: i64) -> Result<Permit> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (balance, updated, resume): (i64, i64, i64) = tx
        .query_row(
            "SELECT balance_ms,updated,resume_at FROM github_pacing WHERE host=?",
            [host],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .unwrap_or((BURST, at, 0));
    let tokens = balance
        .saturating_add(at.saturating_sub(updated).max(0))
        .min(BURST);
    let watchers: u32 = tx.query_row(
        "SELECT count(*) FROM jobs WHERE status IN ('running','launching')
         AND budget_key='github_actions'
         AND lower(rtrim(coalesce(json_extract(spec,'$.command.workflow.hostname'),'github.com'),'.'))=?",
        [host],
        |r| r.get(0),
    )?;
    // When the host is busy keep the next token available for attempt status.
    let need = if detail && watchers > 2 {
        2 * COST
    } else {
        COST
    };
    let delay = (need - tokens).max(resume.saturating_sub(at));
    if delay > 0 {
        return Ok(Permit::After(Duration::from_millis(
            delay.min(COOLDOWN_MS) as u64
        )));
    }
    tx.execute(
        "DELETE FROM github_pacing WHERE updated<? AND resume_at<=?",
        params![at - COOLDOWN_MS, at],
    )?;
    tx.execute(
        "INSERT INTO github_pacing VALUES(?,?,?,0) ON CONFLICT(host)
         DO UPDATE SET balance_ms=excluded.balance_ms,updated=excluded.updated,resume_at=0",
        params![host, tokens - COST, at],
    )?;
    tx.commit()?;
    Ok(Permit::Granted {
        watchers: watchers.into(),
    })
}

async fn acquire(store: &Store, spec: &ActionsSpec, detail: bool) -> Result<Permit> {
    let host = spec.hostname.trim_end_matches('.').to_ascii_lowercase();
    store.call(move |db| take(db, &host, detail, now())).await
}

pub(super) async fn cooldown(store: &Store, spec: &ActionsSpec) -> Result<()> {
    let host = spec.hostname.trim_end_matches('.').to_ascii_lowercase();
    store
        .call(move |db| {
            db.execute(
                "UPDATE github_pacing SET resume_at=max(resume_at,?) WHERE host=?",
                params![now() + COOLDOWN_MS, host],
            )?;
            Ok(())
        })
        .await
}

pub(super) struct Clock {
    pub status_interval: Duration,
    pub next_detail: Instant,
}
impl Clock {
    pub fn new() -> Self {
        Self {
            status_interval: Duration::from_secs(5),
            next_detail: Instant::now(),
        }
    }
    pub async fn wait_for_status(
        &mut self,
        store: &Store,
        spec: &ActionsSpec,
    ) -> Result<Option<Duration>> {
        match acquire(store, spec, false).await? {
            Permit::After(delay) => Ok(Some(delay)),
            Permit::Granted { watchers } => {
                // At eight watches reserve 80% of calls for status and 20% for details.
                self.status_interval = Duration::from_millis(5000.max(watchers * 1250));
                Ok(None)
            }
        }
    }
    pub async fn detail_due(&mut self, store: &Store, spec: &ActionsSpec) -> Result<bool> {
        let now = Instant::now();
        if self.next_detail > now {
            return Ok(false);
        }
        match acquire(store, spec, true).await? {
            Permit::After(delay) => {
                self.next_detail = now + delay;
                Ok(false)
            }
            Permit::Granted { watchers } => {
                self.next_detail = now + Duration::from_secs(5 * watchers.max(1));
                Ok(true)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_tokens_refill_and_throttle_independently_across_connections() {
        let root =
            std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join(".tmp");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let path = dir.path().join("test.db");
        let mut db = Connection::open(&path).unwrap();
        db.execute_batch(include_str!("../schema.sql")).unwrap();
        crate::budgets::migrate(&mut db).unwrap();
        let mut other = Connection::open(path).unwrap();
        for i in 0..8 {
            db.execute("INSERT INTO jobs(id,run_id,spec,status,created,updated,budget_key) VALUES(?1,?1,'{}','running',1,1,'github_actions')",[i]).unwrap();
        }
        for _ in 0..3 {
            assert!(matches!(
                take(&mut other, "github.com", false, 10000).unwrap(),
                Permit::Granted { watchers: 8 }
            ));
        }
        assert!(matches!(
            take(&mut db, "github.com", true, 10000).unwrap(),
            Permit::After(_)
        ));
        assert!(matches!(
            take(&mut db, "github.com", false, 10000).unwrap(),
            Permit::Granted { watchers: 8 }
        ));
        for _ in 0..4 {
            assert!(matches!(
                take(&mut db, "a", false, 10000).unwrap(),
                Permit::Granted { .. }
            ))
        }
        assert!(matches!(
            take(&mut other, "a", true, 10999).unwrap(),
            Permit::After(_)
        ));
        assert!(matches!(
            take(&mut other, "b", false, 10999).unwrap(),
            Permit::Granted { .. }
        ));
        assert!(matches!(
            take(&mut other, "a", false, 11000).unwrap(),
            Permit::Granted { .. }
        ));
        db.execute(
            "UPDATE github_pacing SET resume_at=20000 WHERE host='a'",
            [],
        )
        .unwrap();
        assert!(matches!(
            take(&mut other, "a", false, 18000).unwrap(),
            Permit::After(_)
        ));
        assert!(matches!(
            take(&mut other, "a", false, 20000).unwrap(),
            Permit::Granted { .. }
        ));
    }
}
