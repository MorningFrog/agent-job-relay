//! Local writes wake workers immediately; bounded fallback checks observe runners
//! and other processes without coupling their lifetimes to the daemon.
use std::time::Duration;
use tokio::{sync::Notify, time::Instant};

pub(crate) const DEFAULT_QUEUE_TIMEOUT_SECONDS: u64 = 86400;

/// Persist resolved defaults separately from the immutable caller specification.
/// Legacy jobs without an option retain no deadline; explicit old deadlines survive.
pub(crate) fn migrate_defaults(db: &mut rusqlite::Connection) -> anyhow::Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let present: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('jobs') WHERE name='queue_timeout_seconds')",
        [],
        |r| r.get(0),
    )?;
    if !present {
        tx.execute_batch("ALTER TABLE jobs ADD COLUMN queue_timeout_seconds INTEGER CHECK(queue_timeout_seconds BETWEEN 1 AND 604800);
            UPDATE jobs SET queue_timeout_seconds=json_extract(spec,'$.queue_timeout_seconds') WHERE json_type(spec,'$.queue_timeout_seconds')='integer' AND json_extract(spec,'$.queue_timeout_seconds') BETWEEN 1 AND 604800;")?;
    }
    let column_type: String = tx.query_row(
        "SELECT type FROM pragma_table_info('jobs') WHERE name='queue_timeout_seconds'",
        [],
        |r| r.get(0),
    )?;
    anyhow::ensure!(
        column_type.eq_ignore_ascii_case("INTEGER"),
        "existing queue policy column has an incompatible type"
    );
    let invalid: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE queue_timeout_seconds IS NOT NULL AND (typeof(queue_timeout_seconds)<>'integer' OR queue_timeout_seconds NOT BETWEEN 1 AND 604800))", [], |r| r.get(0))?;
    anyhow::ensure!(!invalid, "existing queue policy values are invalid");
    tx.pragma_update(None, "user_version", 14)?;
    tx.commit()?;
    Ok(())
}

impl crate::storage::Store {
    /// Reserve a slot and launch nonce in one write transaction. Competing ticks,
    /// cancellation and deadline expiry cannot bypass FIFO or execute twice.
    pub(crate) async fn claim_queued(&self, job_id: String) -> anyhow::Result<Option<String>> {
        use crate::{
            core::*,
            storage::{finish_tx, read_job},
        };
        use rusqlite::params;
        self.call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let job = read_job(&tx, &job_id)?;
            if job.status != JobState::Queued { return Ok(None); }
            if job.scheduling.as_ref().is_some_and(|s| s.reason == crate::budgets::Reason::WaitingOnUpstream) {
                return Ok(None);
            }
            if job.run.started_at.is_none() && job.queue.as_ref().is_some_and(|q| q.expires_at <= now()) {
                finish_tx(&tx, &job_id, JobState::Timeout, None, None,
                    "queue deadline expired before first launch; workload/observation was not started; external outcomes remain unobserved")?;
                tx.commit()?;
                return Ok(None);
            }
            if job.command.is_retired() {
                finish_tx(&tx, &job_id, JobState::Orphaned, None, None, RETIRED_OBSERVATION)?;
                tx.commit()?;
                return Ok(None);
            }
            if !job.scheduling.is_some_and(|s|matches!(s.reason,crate::budgets::Reason::Dispatching|crate::budgets::Reason::Reconnecting)) {return Ok(None);}
            tx.execute("UPDATE jobs SET status='launching',updated=? WHERE id=? AND status='queued'", params![now(),job_id])?;
            tx.execute("UPDATE runs SET status='launching' WHERE job_id=?", [&job_id])?;
            let nonce = tx.query_row("SELECT nonce FROM runs WHERE job_id=?", [&job_id], |r| r.get(0))?;
            tx.commit()?;
            Ok(Some(nonce))
        }).await
    }
}

pub(crate) struct IdleBackoff {
    delay: Duration,
}
impl IdleBackoff {
    pub(crate) fn new() -> Self {
        Self {
            delay: Duration::from_millis(100),
        }
    }
    pub(crate) fn next(&mut self, active: bool) -> Duration {
        let delay = if active {
            Duration::from_millis(100)
        } else {
            self.delay
        };
        self.delay = if active {
            delay
        } else {
            (delay * 2).min(Duration::from_secs(1))
        };
        delay
    }
}

pub(crate) async fn wait_for_work(changes: &Notify, deadline: Instant) {
    tokio::select! {
        _ = changes.notified() => {},
        _ = tokio::time::sleep_until(deadline) => {},
    }
}

#[cfg(test)]
mod tests {
    use crate::{config::Config, core::*, storage::Store};

    async fn fixture() -> (tempfile::TempDir, Store, StartSpec) {
        crate::platform::initialize();
        let root = std::path::Path::new(
            &std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo test workspace"),
        )
        .join(".tmp");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let config = Config::new(Some(dir.path().join("state"))).unwrap();
        config.prepare().unwrap();
        let store = Store::new(config);
        store.init().await.unwrap();
        let spec = StartSpec {
            command: CommandSpec::Exec {
                program: "never-execute".into(),
                args: vec![],
            },
            cwd: dir.path().into(),
            env: Default::default(),
            timeout_seconds: None,
            queue_timeout_seconds: None,
            session: None,
            idempotency_key: None,
            monitor_rules: vec![],
            background_server: false,
            after: vec![],
            after_join: Default::default(),
            notify_terminal: true,
            title: None,
        };
        (dir, store, spec)
    }

    #[tokio::test]
    async fn concurrent_admission_is_bounded_and_retries_keep_deadlines_at_capacity() {
        let (_dir, store, spec) = fixture().await;
        let mut requests = tokio::task::JoinSet::new();
        for index in 0..80 {
            let mut spec = spec.clone();
            spec.idempotency_key = Some(format!("queue-{index}"));
            let store = store.clone();
            requests.spawn(async move { (spec.clone(), store.start(spec).await) });
        }
        let mut accepted = Vec::new();
        let mut rejected = 0;
        while let Some(result) = requests.join_next().await {
            match result.unwrap() {
                (spec, Ok(job)) => accepted.push((spec, job)),
                (_, Err(error)) => {
                    assert!(error.to_string().contains("waiting job quota"));
                    rejected += 1;
                }
            }
        }
        assert_eq!((accepted.len(), rejected), (72, 8));
        let (spec, first) = &accepted[0];
        let retried = store.start(spec.clone()).await.unwrap();
        assert_eq!(retried.job_id, first.job_id);
        assert_eq!(retried.run_id, first.run_id);
        assert_eq!(
            retried.queue.as_ref().unwrap().expires_at,
            first.queue.as_ref().unwrap().expires_at
        );
        let mut changed = spec.clone();
        changed.queue_timeout_seconds = Some(120);
        assert!(
            store
                .start(changed)
                .await
                .unwrap_err()
                .to_string()
                .contains("different specification")
        );
        let mut legacy = spec.clone();
        legacy.idempotency_key = None;
        legacy.queue_timeout_seconds = Some(0);
        assert!(
            store
                .start(legacy)
                .await
                .unwrap_err()
                .to_string()
                .contains("active job quota")
        );
        for seconds in [604801, u64::MAX] {
            let mut invalid = spec.clone();
            invalid.queue_timeout_seconds = Some(seconds);
            assert!(
                store
                    .start(invalid)
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("queue timeout")
            );
        }
    }

    #[tokio::test]
    async fn slot_claims_fence_fifo_duplicate_claims_cancellation_and_expiry() {
        let (_dir, store, mut spec) = fixture().await;
        spec.queue_timeout_seconds = Some(60);
        let mut jobs = Vec::new();
        for _ in 0..10 {
            jobs.push(store.start(spec.clone()).await.unwrap());
        }
        assert!(
            store
                .claim_queued(jobs[1].job_id.clone())
                .await
                .unwrap()
                .is_none()
        );
        let mut claims = tokio::task::JoinSet::new();
        for _ in 0..16 {
            let store = store.clone();
            let job = jobs[0].job_id.clone();
            claims.spawn(async move { store.claim_queued(job).await.unwrap() });
        }
        let mut claimed = 0;
        while let Some(result) = claims.join_next().await {
            claimed += usize::from(result.unwrap().is_some());
        }
        assert_eq!(claimed, 1);
        for job in &jobs[1..8] {
            assert!(
                store
                    .claim_queued(job.job_id.clone())
                    .await
                    .unwrap()
                    .is_some()
            );
        }
        assert!(
            store
                .claim_queued(jobs[8].job_id.clone())
                .await
                .unwrap()
                .is_none()
        );
        store.stop(jobs[8].job_id.clone()).await.unwrap();
        assert!(
            store
                .claim_queued(jobs[8].job_id.clone())
                .await
                .unwrap()
                .is_none()
        );
        let expired = jobs[9].job_id.clone();
        store
            .call(move |db| {
                db.execute(
                    "UPDATE jobs SET created=created-61000 WHERE id=?",
                    [expired],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        // Expiration does not need a free execution slot.
        assert!(
            store
                .claim_queued(jobs[9].job_id.clone())
                .await
                .unwrap()
                .is_none()
        );
        let expired = store.status(jobs[9].job_id.clone()).await.unwrap();
        assert_eq!(expired.status, JobState::Timeout);
        assert!(expired.run.started_at.is_none());
        assert!(expired.detail.unwrap().contains("queue deadline"));
        assert_eq!(
            store
                .events(expired.job_id.clone(), 0, 20)
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(
            store
                .claim_queued(expired.job_id.clone())
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(store.events(expired.job_id, 0, 20).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn queued_remote_cancel_is_local_and_observer_recovery_keeps_its_run() {
        let (_dir, store, mut spec) = fixture().await;
        spec.queue_timeout_seconds = Some(60);
        spec.command = CommandSpec::Remote {
            remote: Box::new(crate::remote::RemoteSpec {
                target_id: id(),
                transport: crate::remote::Transport {
                    program: "never-contact".into(),
                    args: vec![],
                },
                intent: crate::remote::Intent::Attach {
                    run: crate::remote::RunRef {
                        job_id: id(),
                        run_id: id(),
                        attempt: 1,
                    },
                    allow_stop: true,
                },
            }),
        };
        let cancelled = store.start(spec.clone()).await.unwrap();
        assert_eq!(
            store.stop(cancelled.job_id.clone()).await.unwrap().status,
            JobState::Cancelled
        );
        assert!(
            store
                .claim_queued(cancelled.job_id)
                .await
                .unwrap()
                .is_none()
        );
        let recovery = store.start(spec.clone()).await.unwrap();
        let key = recovery.job_id.clone();
        store
            .call(move |db| {
                db.execute("UPDATE runs SET started=1 WHERE job_id=?", [&key])?;
                db.execute("UPDATE jobs SET created=created-61000 WHERE id=?", [&key])?;
                Ok(())
            })
            .await
            .unwrap();
        // A recovered observer has already started once; first-launch expiry
        // cannot replace its remote outcome or prevent exact-run reconnect.
        let live = set_limits(
            &store,
            serde_json::json!({"remote":{"parallel":1,"waiting":0}}),
        )
        .await;
        assert_eq!(live["groups"]["remote"]["occupied"], 1);
        assert_eq!(live["groups"]["remote"]["queued"], 0);
        assert!(store.start(spec).await.is_err());
        assert_eq!(
            store
                .status(recovery.job_id.clone())
                .await
                .unwrap()
                .scheduling
                .unwrap()
                .reason,
            crate::budgets::Reason::Reconnecting
        );
        assert!(
            store
                .claim_queued(recovery.job_id.clone())
                .await
                .unwrap()
                .is_some()
        );
        let claimed = store.status(recovery.job_id).await.unwrap();
        assert_eq!(claimed.status, JobState::Launching);
        assert_eq!(claimed.run_id, recovery.run_id);
        assert_eq!(claimed.run.attempt, 1);
    }

    async fn set_limits(store: &Store, changes: serde_json::Value) -> serde_json::Value {
        let revision = store.budgets(None).await.unwrap()["revision"].clone();
        let edit = serde_json::from_value(
            serde_json::json!({"expected_revision":revision,"changes":changes}),
        )
        .unwrap();
        store.budgets(Some(edit)).await.unwrap()
    }

    #[tokio::test]
    async fn admission_and_dispatch_are_isolated_and_edits_preserve_waiters() {
        use serde_json::json;
        let (_dir, store, mut spec) = fixture().await;
        set_limits(&store, json!({"local":{"parallel":1,"waiting":1}})).await;
        let first = store.start(spec.clone()).await.unwrap();
        let next = store.start(spec.clone()).await.unwrap();
        let deadline = next.queue.unwrap().expires_at;
        assert!(store.start(spec.clone()).await.is_err());
        let stale =
            serde_json::from_value(json!({"expected_revision":0,"reset_all":true})).unwrap();
        assert!(store.budgets(Some(stale)).await.is_err());
        spec.background_server = true;
        spec.queue_timeout_seconds = Some(0);
        let server = store.start(spec.clone()).await.unwrap();
        assert!(server.queue.is_none());
        assert!(store.claim_queued(server.job_id).await.unwrap().is_some());
        assert!(
            store
                .claim_queued(first.job_id.clone())
                .await
                .unwrap()
                .is_some()
        );
        assert!(
            store
                .claim_queued(next.job_id.clone())
                .await
                .unwrap()
                .is_none()
        );
        let queued = store.status(next.job_id.clone()).await.unwrap();
        assert_eq!(queued.queue.unwrap().position, Some(1));
        assert_eq!(
            queued.scheduling.unwrap().reason,
            crate::budgets::Reason::PoolFull
        );
        spec.background_server = false;
        assert!(store.start(spec).await.is_err());
        let state = set_limits(&store, json!({"local":{"parallel":2,"waiting":0}})).await;
        assert_eq!(state["groups"]["local"]["available"], 0);
        assert!(
            store
                .claim_queued(next.job_id.clone())
                .await
                .unwrap()
                .is_some()
        );
        let lower = set_limits(&store, json!({"local":{"parallel":1,"waiting":0}})).await;
        assert_eq!(lower["groups"]["local"]["occupied"], 2);
        assert_eq!(
            store
                .status(next.job_id)
                .await
                .unwrap()
                .queue
                .unwrap()
                .expires_at,
            deadline
        );
        let exceeds = serde_json::from_value(
            json!({"expected_revision":3,"changes":{"remote":{"parallel":39,"waiting":0}}}),
        )
        .unwrap();
        assert!(
            store
                .budgets(Some(exceeds))
                .await
                .unwrap_err()
                .to_string()
                .contains("wait for accepted")
        );
        assert_eq!(store.budgets(None).await.unwrap()["revision"], 3);
    }

    #[tokio::test]
    async fn limits_cannot_reassign_unfinished_capacity_until_waiters_drain() {
        use serde_json::json;
        let (_dir, store, spec) = fixture().await;
        let _first = store.start(spec.clone()).await.unwrap();
        let second = store.start(spec).await.unwrap();
        set_limits(&store, json!({"local":{"parallel":1,"waiting":0}})).await;
        // Four non-remote groups now reserve 25 parallel and 32 waiting.
        let edit = |parallel: u32, waiting: u32| {
            serde_json::from_value(json!({
                "expected_revision":1,"changes":{"remote":{"parallel":parallel,"waiting":waiting}}
            }))
            .unwrap()
        };
        for (parallel, waiting) in [(40, 224), (39, 225)] {
            let error = store
                .budgets(Some(edit(parallel, waiting)))
                .await
                .unwrap_err();
            assert!(error.to_string().contains("combined limits"));
        }
        let error = store.budgets(Some(edit(39, 224))).await.unwrap_err();
        assert!(error.to_string().contains("accepted tasks in local"));
        store.stop(second.job_id).await.unwrap();
        let limits = store.budgets(Some(edit(39, 224))).await.unwrap();
        assert_eq!(limits["execution_limit"], 64);
        assert_eq!(limits["waiting_limit"], 256);
    }

    #[tokio::test]
    async fn upgrade_classifies_accepted_jobs_without_changing_ids_or_inputs() {
        let (_dir, store, mut spec) = fixture().await;
        let _local = store.start(spec.clone()).await.unwrap();
        spec.idempotency_key = Some("old-server".into());
        spec.background_server = true;
        let before = store.start(spec.clone()).await.unwrap();
        store.call(|db|{
            db.execute_batch("DROP INDEX jobs_unfinished; ALTER TABLE jobs DROP COLUMN budget_key; DROP TABLE queue_policy; DROP TABLE github_pacing; PRAGMA user_version=17")?;
            Ok(())
        }).await.unwrap();
        store.init().await.unwrap();
        let after = store.start(spec).await.unwrap();
        assert_eq!(after.job_id, before.job_id);
        assert_eq!(after.run_id, before.run_id);
        assert_eq!(
            after.queue.unwrap().expires_at,
            before.queue.unwrap().expires_at
        );
        let scheduled = after.scheduling.unwrap();
        assert_eq!(scheduled.scope, "background_server");
        assert_eq!(scheduled.position, 1);
        assert!(store.claim_queued(after.job_id).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn saturated_target_does_not_block_another_or_lose_its_order() {
        use serde_json::json;
        let (_dir, store, spec) = fixture().await;
        let (a, b, c) = (id(), id(), id());
        let make = |target: &str| StartSpec {
            command: CommandSpec::Remote {
                remote: Box::new(crate::remote::RemoteSpec {
                    target_id: target.into(),
                    transport: crate::remote::Transport {
                        program: "never-contact".into(),
                        args: vec![],
                    },
                    intent: crate::remote::Intent::Attach {
                        run: crate::remote::RunRef {
                            job_id: id(),
                            run_id: id(),
                            attempt: 1,
                        },
                        allow_stop: false,
                    },
                }),
            },
            ..spec.clone()
        };
        set_limits(&store,json!({"remote":{"parallel":2,"waiting":0},(format!("remote:{a}")):{"parallel":1,"waiting":1}})).await;
        let a1 = store.start(make(&a)).await.unwrap().job_id;
        let groups = &store.budgets(None).await.unwrap()["groups"];
        assert_eq!(groups[format!("remote:{a}")]["remaining"], 0);
        assert_eq!(groups["remote_default"]["available"], 1);
        assert!(store.start(make(&a)).await.is_err());
        set_limits(&store, json!({"remote":{"parallel":2,"waiting":2}})).await;
        let a2 = store.start(make(&a)).await.unwrap().job_id;
        assert!(store.start(make(&a)).await.is_err());
        let b1 = store
            .start(StartSpec {
                queue_timeout_seconds: Some(0),
                ..make(&b)
            })
            .await
            .unwrap()
            .job_id;
        let c1 = store.start(make(&c)).await.unwrap().job_id;
        assert!(store.start(make(&c)).await.is_err());
        assert!(store.claim_queued(b1.clone()).await.unwrap().is_none());
        assert!(store.claim_queued(a1.clone()).await.unwrap().is_some());
        assert!(store.claim_queued(b1).await.unwrap().is_some());
        assert_eq!(
            store
                .status(c1.clone())
                .await
                .unwrap()
                .scheduling
                .unwrap()
                .reason,
            crate::budgets::Reason::RemoteFull
        );
        store
            .finish(a1, "completed", Some(0), None, "observed".into())
            .await
            .unwrap();
        assert!(store.claim_queued(c1).await.unwrap().is_none());
        assert!(store.claim_queued(a2).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn restored_queue_is_orphaned_and_archived_retry_preserves_original_deadline() {
        let (dir, store, mut spec) = fixture().await;
        set_limits(
            &store,
            serde_json::json!({"github_actions":{"parallel":3,"waiting":4}}),
        )
        .await;
        spec.idempotency_key = Some("restore-queue".into());
        let job = store.start(spec.clone()).await.unwrap();
        let destination = dir.path().join("restored");
        // Backup and restore both require atomic new-directory publication.
        let restore = async {
            let backup = store.backup().await?;
            crate::maintenance::restore(
                std::path::PathBuf::from(backup["path"].as_str().unwrap()),
                destination.clone(),
            )
            .await
        }
        .await;
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        {
            restore.unwrap();
            let restored = Store::new(Config::new(Some(destination)).unwrap());
            restored.init().await.unwrap();
            assert_eq!(
                restored.budgets(None).await.unwrap()["groups"]["github_actions"]["parallel"],
                3
            );
            let result = restored.status(job.job_id.clone()).await.unwrap();
            assert_eq!(result.status, JobState::Orphaned);
            assert_eq!(result.run_id, job.run_id);
            assert!(
                restored
                    .claim_queued(job.job_id.clone())
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        {
            assert!(restore.unwrap_err().to_string().contains(
                "atomic new data-directory publication is supported only on Linux, Windows and macOS"
            ));
            assert!(!destination.exists());
            assert_eq!(
                store.status(job.job_id.clone()).await.unwrap().status,
                JobState::Queued
            );
        }
        store.stop(job.job_id.clone()).await.unwrap();
        store.archive_job(job.job_id.clone()).await.unwrap();
        let retry = store.start(spec).await.unwrap();
        assert_eq!(retry.job_id, job.job_id);
        assert_eq!(retry.status, JobState::Cancelled);
        assert_eq!(
            retry.queue.unwrap().expires_at,
            job.queue.unwrap().expires_at
        );
    }

    #[tokio::test]
    async fn default_queue_migration_preserves_legacy_hot_cold_and_retry_policies() {
        use std::io::Read;
        let (_dir, store, spec) = fixture().await;
        let mut originals = Vec::new();
        for (key, timeout) in [
            ("legacy-hot", None),
            ("explicit-hot", Some(60)),
            ("legacy-cold", None),
            ("explicit-cold", Some(120)),
        ] {
            let mut spec = spec.clone();
            spec.idempotency_key = Some(key.into());
            spec.queue_timeout_seconds = timeout;
            let job = store.start(spec.clone()).await.unwrap();
            if key.ends_with("cold") {
                store
                    .finish(
                        job.job_id.clone(),
                        "completed",
                        Some(0),
                        None,
                        "fixture".into(),
                    )
                    .await
                    .unwrap();
                store.archive_job(job.job_id.clone()).await.unwrap();
            }
            originals.push((spec, job));
        }
        store
            .call(|db| {
                let mut q = db.prepare("SELECT id,snapshot FROM archive_jobs")?;
                let rows = q
                    .query_map([], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                drop(q);
                for (id, packed) in rows {
                    let mut bytes = Vec::new();
                    flate2::read::GzDecoder::new(&packed[..]).read_to_end(&mut bytes)?;
                    let mut snapshot: serde_json::Value = serde_json::from_slice(&bytes)?;
                    snapshot["tables"]["jobs"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("queue_timeout_seconds");
                    if snapshot["spec"].as_str().unwrap().contains("legacy-cold") {
                        snapshot["job"].as_object_mut().unwrap().remove("queue");
                    }
                    db.execute(
                        "UPDATE archive_jobs SET snapshot=? WHERE id=?",
                        rusqlite::params![
                            crate::archive::pack(&serde_json::to_vec(&snapshot)?)?,
                            id
                        ],
                    )?;
                }
                db.execute_batch(
                    "ALTER TABLE jobs DROP COLUMN queue_timeout_seconds;
                     DROP TABLE codex_resume_attempts; DROP TABLE codex_resume_tasks;
                     DROP TABLE codex_quota; DROP TABLE codex_policy_history;
                     DROP TABLE codex_messages; DROP TABLE codex_session_settings; DROP TABLE codex_sessions;
                     PRAGMA user_version=13;",
                )?;
                Ok(())
            })
            .await
            .unwrap();
        store.init().await.unwrap();
        for (spec, job) in originals {
            let retried = store.start(spec.clone()).await.unwrap();
            assert_eq!(retried.job_id, job.job_id);
            assert_eq!(retried.run_id, job.run_id);
            assert_eq!(
                retried.queue.as_ref().map(|q| q.timeout_seconds),
                spec.queue_timeout_seconds
            );
            if let Some(queue) = retried.queue {
                assert_eq!(queue.expires_at, job.queue.unwrap().expires_at);
            }
        }
        let fresh = store.start(spec.clone()).await.unwrap();
        assert_eq!(fresh.queue.as_ref().unwrap().timeout_seconds, 86400);
        let fresh_id = fresh.job_id.clone();
        let raw: String = store
            .read(move |db| {
                Ok(
                    db.query_row("SELECT spec FROM jobs WHERE id=?", [fresh.job_id], |r| {
                        r.get(0)
                    })?,
                )
            })
            .await
            .unwrap();
        assert!(!raw.contains("queue_timeout_seconds"));
        // Explicit rejection is a distinct immutable request, rather than an
        // omitted field gaining a new meaning on the next retry.
        let mut disabled = spec;
        disabled.queue_timeout_seconds = Some(0);
        assert!(store.start(disabled).await.unwrap().queue.is_none());
        store.stop(fresh_id.clone()).await.unwrap();
        store.archive_job(fresh_id.clone()).await.unwrap();
        let key = fresh_id.clone();
        store
            .call(move |db| {
                let packed: Vec<u8> = db.query_row(
                    "SELECT snapshot FROM archive_jobs WHERE id=?",
                    [&key],
                    |r| r.get(0),
                )?;
                let mut bytes = Vec::new();
                flate2::read::GzDecoder::new(&packed[..]).read_to_end(&mut bytes)?;
                let mut snapshot: serde_json::Value = serde_json::from_slice(&bytes)?;
                snapshot["tables"]["jobs"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("queue_timeout_seconds");
                db.execute(
                    "UPDATE archive_jobs SET snapshot=? WHERE id=?",
                    rusqlite::params![crate::archive::pack(&serde_json::to_vec(&snapshot)?)?, key],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        assert!(
            store
                .status(fresh_id)
                .await
                .unwrap_err()
                .to_string()
                .contains("missing its resolved queue policy")
        );
        store.call(|db| {
            db.execute_batch("ALTER TABLE jobs DROP COLUMN queue_timeout_seconds; ALTER TABLE jobs ADD COLUMN queue_timeout_seconds TEXT; PRAGMA user_version=13;")?;
            Ok(())
        }).await.unwrap();
        assert!(
            store
                .init()
                .await
                .unwrap_err()
                .to_string()
                .contains("incompatible type")
        );
        assert_eq!(
            store
                .read(|db| Ok(db.pragma_query_value::<i64, _>(None, "user_version", |r| r.get(0))?))
                .await
                .unwrap(),
            13
        );
    }

    #[tokio::test]
    async fn waiting_chained_job_does_not_block_ready_fifo_or_expire_before_ready_at() {
        use crate::{
            budgets::Reason,
            workflow::{DepSpec, NodeState, Trigger},
        };
        let (_dir, store, mut spec) = fixture().await;
        spec.queue_timeout_seconds = Some(2);
        set_limits(
            &store,
            serde_json::json!({"local":{"parallel":1,"waiting":8}}),
        )
        .await;

        let mut upstream_spec = spec.clone();
        upstream_spec.background_server = true;
        upstream_spec.idempotency_key = Some("upstream-srv".into());
        let upstream = store.start(upstream_spec).await.unwrap();

        let mut no_queue = spec.clone();
        no_queue.idempotency_key = Some("chained-no-queue".into());
        no_queue.queue_timeout_seconds = Some(0);
        no_queue.after = vec![DepSpec::pinned_run(
            upstream.job_id.clone(),
            upstream.run_id.clone(),
            Trigger::Completed,
        )];
        assert!(
            store
                .start(no_queue)
                .await
                .unwrap_err()
                .to_string()
                .contains("queue_timeout_seconds=0")
        );

        let mut chained_spec = spec.clone();
        chained_spec.idempotency_key = Some("chained-local".into());
        chained_spec.after = vec![DepSpec::pinned_run(
            upstream.job_id.clone(),
            upstream.run_id.clone(),
            Trigger::Completed,
        )];
        let chained = store.start(chained_spec).await.unwrap();

        let mut ready_spec = spec.clone();
        ready_spec.idempotency_key = Some("ready-local".into());
        let ready = store.start(ready_spec).await.unwrap();

        let chained_status = store.status(chained.job_id.clone()).await.unwrap();
        assert_eq!(
            chained_status.scheduling.as_ref().unwrap().reason,
            Reason::WaitingOnUpstream
        );
        assert_eq!(chained_status.queue.as_ref().unwrap().position, None);

        let ready_status = store.status(ready.job_id.clone()).await.unwrap();
        assert_eq!(
            ready_status.scheduling.as_ref().unwrap().reason,
            Reason::Dispatching
        );
        assert_eq!(ready_status.queue.as_ref().unwrap().position, Some(1));

        // Backdate created past the 2s queue timeout: waiting on upstream must NOT expire.
        let cid = chained.job_id.clone();
        store
            .call(move |db| {
                db.execute(
                    "UPDATE jobs SET created=? WHERE id=?",
                    rusqlite::params![now() - 60_000, cid],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        assert!(
            store
                .claim_queued(chained.job_id.clone())
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            store.status(chained.job_id.clone()).await.unwrap().status,
            JobState::Queued
        );

        assert!(
            store
                .claim_queued(ready.job_id.clone())
                .await
                .unwrap()
                .is_some()
        );
        store
            .finish(ready.job_id, "completed", Some(0), None, "done".into())
            .await
            .unwrap();

        store
            .finish(upstream.job_id, "completed", Some(0), None, "done".into())
            .await
            .unwrap();
        let released = store.status(chained.job_id.clone()).await.unwrap();
        let ready_at = released.deps.as_ref().unwrap().ready_at.unwrap();
        assert_eq!(released.deps.as_ref().unwrap().state, NodeState::Satisfied);
        assert_eq!(released.queue.as_ref().unwrap().expires_at, ready_at + 2000);
        assert_eq!(
            released.scheduling.as_ref().unwrap().reason,
            Reason::Dispatching
        );
        assert!(store.claim_queued(chained.job_id).await.unwrap().is_some());
    }
}
