use crate::{config::Config, core::*, storage::Store};
#[cfg(any(unix, windows))]
use anyhow::Context;
use anyhow::Result;
use rusqlite::params;
use std::process::Stdio;
pub async fn tick(store: &Store) -> Result<()> {
    reconcile(store).await.map(|_| ())
}
async fn reconcile(store: &Store) -> Result<bool> {
    let active = store.active().await?;
    let has_active = !active.is_empty();
    for job in active {
        match job.status {
            JobState::Queued => {
                // Waiting chained jobs cannot launch or expire until upstream resolves.
                if job
                    .scheduling
                    .as_ref()
                    .is_some_and(|s| s.reason == crate::budgets::Reason::WaitingOnUpstream)
                {
                    continue;
                }
                // A full queue is read-only while waiting. The transactional
                // claim still rechecks capacity before every real launch.
                let expired = job.run.started_at.is_none()
                    && job.queue.as_ref().is_some_and(|q| q.expires_at <= now());
                if !expired
                    && !job.command.is_retired()
                    && job.scheduling.as_ref().is_some_and(|s| {
                        matches!(
                            s.reason,
                            crate::budgets::Reason::PoolFull | crate::budgets::Reason::RemoteFull
                        )
                    })
                {
                    continue;
                }
                let nonce = store.claim_queued(job.job_id.clone()).await?;
                if let Some(nonce) = nonce {
                    let mut c = std::process::Command::new(crate::platform::self_image()?);
                    c.arg("--state-dir")
                        .arg(&store.config.root)
                        .arg("runner")
                        .arg(&job.job_id)
                        .arg(nonce)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null());
                    match crate::platform::spawn_background(c) {
                        Ok(()) => {}
                        Err(e) => {
                            store
                                .finish(
                                    job.job_id,
                                    if job.command.is_external() {
                                        "orphaned"
                                    } else {
                                        "failed"
                                    },
                                    None,
                                    None,
                                    if job.command.is_external() {
                                        format!(
                                            "observer spawn failed; external outcome unknown: {e:#}"
                                        )
                                    } else {
                                        format!("runner spawn failed: {e:#}")
                                    },
                                )
                                .await?
                        }
                    }
                }
            }
            JobState::Launching | JobState::Running => {
                if job.status == JobState::Launching && now() - job.updated_at < 5000 {
                    continue;
                }
                let lock = store.config.run_lock(&job.run_id)?;
                match lock.try_lock() {
                    Ok(()) => {
                        if job.command.is_external() && !job.command.is_retired() {
                            // Resume observers only, reconnecting the original remote run.
                            let id = job.job_id;
                            store.call(move |db| {
                                let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                                let changed = tx.execute("UPDATE jobs SET status='queued',updated=? WHERE id=? AND status IN ('launching','running')", params![now(),id])?;
                                if changed != 0 {
                                    tx.execute("UPDATE runs SET status='queued' WHERE job_id=?", [&id])?;
                                }
                                tx.commit()?;
                                Ok(())
                            }).await?;
                            continue;
                        }
                        // Hold the lock through finalization: a delayed runner cannot claim.
                        let detail = if job.command.is_retired() {
                            RETIRED_OBSERVATION
                        } else {
                            "runner lock lost; execution outcome unknown; command was not replayed"
                        };
                        store
                            .finish(job.job_id, "orphaned", None, None, detail.into())
                            .await?;
                    }
                    Err(std::fs::TryLockError::WouldBlock) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            JobState::Completed
            | JobState::Failed
            | JobState::Cancelled
            | JobState::Timeout
            | JobState::Orphaned => {}
        }
    }
    Ok(has_active)
}
pub async fn serve(config: Config) -> Result<()> {
    crate::platform::require_runtime()?;
    config.prepare()?;
    let store = Store::new(config.clone());
    store.init().await?;
    let _lock = config.daemon_lock()?;
    crate::goal_wait::recover_handoffs(&store).await?;
    #[cfg(any(unix, windows))]
    {
        let path = config.socket();
        let mut listener =
            crate::platform::Listener::bind(&path).context("cannot bind private relay endpoint")?;
        // Keep the receiver alive while reconciliation awaits database work.
        // Recreating ctrl_c() inside select loses signals in that interval.
        let mut interrupt = crate::platform::interrupt_signal()?;
        let delivery_task = tokio::spawn(crate::delivery::worker(store.clone()));
        let goal_task = tokio::spawn(crate::goal_wait::worker(store.clone()));
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let web_task = match crate::web::start(store.clone(), stopped.clone()).await {
            Ok(task) => task,
            Err(error) => {
                *store
                    .web_info
                    .lock()
                    .map_err(|_| anyhow::anyhow!("UI state poisoned"))? =
                    serde_json::json!({"enabled":true,"error":format!("{error:#}")});
                tracing::error!(error=%error,"default Web UI unavailable");
                None
            }
        };
        let reconcile_task = tokio::spawn(reconciliation_worker(store.clone(), stopped.clone()));
        let mut codex_task = tokio::spawn(crate::codex_sessions::worker::run(
            store.clone(),
            stopped.clone(),
        ));
        let quota_task = tokio::spawn(crate::quota::run(store.clone()));
        let mut insights_task =
            tokio::spawn(crate::insights::worker::run(store.clone(), stopped.clone()));
        let maintenance_task = tokio::spawn(crate::maintenance::worker(store.clone(), stopped));
        let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(32));
        let mut tasks = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                _=interrupt.recv()=>break,
                r=listener.accept()=>{let s=r?;let permit=match slots.clone().try_acquire_owned(){Ok(p)=>p,Err(_)=>continue};
                    let service=store.clone();tasks.spawn(async move{let _permit=permit;match crate::ipc::handle(s,service).await {Ok(shutdown)=>shutdown,Err(e)=>{tracing::debug!(error=%e,"IPC request rejected");false}}});},
                Some(r)=tasks.join_next()=>{match r {Ok(true)=>break,Ok(false)=>{},Err(e)=>tracing::error!(error=%e,"IPC worker panicked")}}
            }
        }
        store
            .maintenance_stop
            .store(true, std::sync::atomic::Ordering::Release);
        let _ = stop.send(true);
        // Cancel queued IPC database work before joining internal workers; a
        // writer backlog must not keep reconciliation waiting during shutdown.
        tasks.shutdown().await;
        quota_task.abort();
        let _ = quota_task.await;
        delivery_task.abort();
        goal_task.abort();
        let _ = delivery_task.await;
        let _ = goal_task.await;
        reconcile_task.await?;
        maintenance_task.await?;
        // The CLI stop path waits five seconds for the daemon lock; aborting
        // this worker is safe because reconcile_boot fences uncertain resumes.
        if tokio::time::timeout(std::time::Duration::from_secs(2), &mut codex_task)
            .await
            .is_err()
        {
            codex_task.abort();
            let _ = codex_task.await;
        }
        if tokio::time::timeout(std::time::Duration::from_secs(2), &mut insights_task)
            .await
            .is_err()
        {
            insights_task.abort();
            let _ = insights_task.await;
        }
        if let Some(mut task) = web_task
            && tokio::time::timeout(std::time::Duration::from_secs(6), &mut task)
                .await
                .is_err()
        {
            task.abort();
            let _ = task.await;
        }
        crate::platform::cleanup_endpoint(&path)?;
    }
    Ok(())
}

async fn reconciliation_worker(store: Store, mut stopped: tokio::sync::watch::Receiver<bool>) {
    let mut backoff = crate::scheduling::IdleBackoff::new();
    let mut deadline = tokio::time::Instant::now();
    loop {
        tokio::select! {
            biased;
            _ = stopped.changed() => break,
            _ = crate::scheduling::wait_for_work(&store.job_changes, deadline) => {
                let active = match reconcile(&store).await {
                    Ok(active) => active,
                    Err(e) => { tracing::error!(error=%e, "reconciliation failed"); false }
                };
                deadline = tokio::time::Instant::now() + backoff.next(active);
            }
        }
    }
}
