//! Fenced resume submission and verification in the original thread.
use super::*;

fn unknown_outcome(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}");
    text.contains("outcome unknown") || text.contains("deadline exceeded")
}

async fn transition(
    store: &crate::storage::Store,
    task: &store::TaskRow,
    expected: &[&str],
    to: &str,
    detail: &str,
    resume_turn_id: Option<&str>,
) -> bool {
    let id = task.id.clone();
    let expected: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
    let to = to.to_owned();
    let detail = detail.chars().take(512).collect::<String>();
    let turn = resume_turn_id.map(str::to_owned);
    let now = crate::core::now();
    store
        .call(move |db| {
            let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
            store::transition(db, &id, &expected, &to, &detail, turn.as_deref(), now)
        })
        .await
        .unwrap_or(false)
}

async fn record(
    store: &crate::storage::Store,
    task: &store::TaskRow,
    action: &str,
    outcome: &str,
    evidence: &str,
) {
    let id = task.id.clone();
    let action = action.to_owned();
    let outcome = outcome.to_owned();
    let evidence = evidence.chars().take(512).collect::<String>();
    let now = crate::core::now();
    let _ = store
        .call(move |db| store::attempt(db, &id, &action, &outcome, &evidence, now))
        .await;
}

async fn back_to_waiting(
    store: &crate::storage::Store,
    task: &store::TaskRow,
    detail: &str,
    earliest: Option<i64>,
) {
    let id = task.id.clone();
    let bounded = detail.chars().take(512).collect::<String>();
    let evidence = bounded.clone();
    let now = crate::core::now();
    let _ = store
        .call(move |db| {
            store::transition(db, &id, &["submitting"], "waiting", &bounded, None, now)?;
            db.execute(
                "UPDATE codex_resume_tasks SET earliest_resume_at=?2 WHERE id=?1",
                rusqlite::params![id, earliest],
            )?;
            Ok(())
        })
        .await;
    record(store, task, "preflight", "deferred", &evidence).await;
}

pub(super) async fn execute(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    task: &store::TaskRow,
    quota: &QuotaView,
) {
    let now = crate::core::now();
    if !transition(store, task, &["waiting"], "submitting", "preflight", None).await {
        return;
    }
    let observed = match refresh_thread(store, client, rt, &task.thread_id).await {
        Ok(observed) => observed,
        Err(error) => {
            back_to_waiting(
                store,
                task,
                &format!("preflight read failed: {error:#}"),
                Some(now + 60_000),
            )
            .await;
            return;
        }
    };
    let (state, _, _) = crate::codex_sessions::classify(&observed);
    if state != SessionState::UsageLimited {
        transition(
            store,
            task,
            &["submitting"],
            "cancelled",
            "session left the usage-limited state before resume",
            None,
        )
        .await;
        return;
    }
    if crate::codex_sessions::interruption_id(&observed) != task.interruption_id {
        transition(
            store,
            task,
            &["submitting"],
            "cancelled",
            "interruption identity changed before resume",
            None,
        )
        .await;
        return;
    }
    let thread = task.thread_id.clone();
    let enabled = store
        .read(move |db| store::session_policy(db, &thread))
        .await
        .unwrap_or(None);
    if enabled != Some(true) {
        transition(
            store,
            task,
            &["submitting"],
            "cancelled",
            "auto resume disabled before submission",
            None,
        )
        .await;
        return;
    }
    if observed.cwd != task.cwd {
        transition(
            store,
            task,
            &["submitting"],
            "cancelled",
            "workspace changed before resume",
            None,
        )
        .await;
        return;
    }
    if task.account_id.is_some() && task.account_id != quota.account_id {
        back_to_waiting(
            store,
            task,
            "account changed; waiting for the recorded account",
            Some(now + 300_000),
        )
        .await;
        return;
    }
    // Version 15 could enqueue before its first quota read. Bind such rows
    // only after the native account-scoped registry confirms this exact chat.
    if task.account_id.is_none() {
        let result = client
            .rpc(
                "thread/list",
                json!({
                    "currentAccountOnly": true, "includedThreadIds": [&task.thread_id], "limit": 1
                }),
                Duration::from_secs(15),
            )
            .await;
        let visible = result.is_ok_and(|page| {
            page["data"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["id"] == task.thread_id))
        });
        if !visible {
            back_to_waiting(
                store,
                task,
                "cannot verify this legacy interruption belongs to the current account",
                Some(now + 300_000),
            )
            .await;
            return;
        }
    }
    if !crate::codex_sessions::resume_window_open(task.earliest_resume_at, quota, now) {
        back_to_waiting(
            store,
            task,
            "quota not yet verified available",
            quota.earliest_reset_at,
        )
        .await;
        return;
    }
    // Pin the before-turn evidence durably before any host mutation. A Goal
    // interruption identifies a goal revision, which is independent of turn IDs.
    let task_id = task.id.clone();
    let baseline = observed.last_turn_id().unwrap_or_default();
    let account = quota.account_id.clone();
    let pinned = store.call(move |db| Ok(db.execute(
        "UPDATE codex_resume_tasks SET previous_turn_id=?,account_id=COALESCE(account_id,?) WHERE id=? AND status='submitting' AND EXISTS
         (SELECT 1 FROM codex_sessions s WHERE s.thread_id=codex_resume_tasks.thread_id AND s.auto_resume=1)",
        rusqlite::params![baseline,account,task_id])? == 1)).await;
    if !matches!(pinned, Ok(true)) {
        back_to_waiting(
            store,
            task,
            "preflight fence changed",
            Some(now + TICK_INTERVAL),
        )
        .await;
        return;
    }
    record(
        store,
        task,
        "preflight",
        "passed",
        &format!("state={}", state.as_str()),
    )
    .await;
    if task.mode == "goal" {
        execute_goal(store, client, rt, task, &observed).await;
    } else {
        execute_normal(store, client, rt, task).await;
    }
}

/// Native goal lifecycle restore: status-only `thread/goal/set` through the
/// app-server write path. Objective, budget and usage are never sent. Success
/// additionally requires observed executor wake, verified in `reconcile`.
async fn execute_goal(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    task: &store::TaskRow,
    before: &Observed,
) {
    let now = crate::core::now();
    // goal/set can update an unloaded thread on disk without waking its executor.
    // Acquire the native writer through the app-server and recheck the interruption
    // on that connection. Codex itself rejects a conflicting writer.
    let loaded = client
        .rpc(
            "thread/resume",
            json!({"threadId":task.thread_id,"excludeTurns":true}),
            Duration::from_secs(15),
        )
        .await;
    if let Err(error) = loaded {
        back_to_waiting(
            store,
            task,
            &format!("cannot load original Goal executor: {error:#}"),
            Some(now + 60_000),
        )
        .await;
        return;
    }
    match refresh_thread(store, client, rt, &task.thread_id).await {
        Ok(current)
            if current
                .goal
                .as_ref()
                .is_some_and(|g| g["status"] == "usageLimited")
                && crate::codex_sessions::interruption_id(&current) == task.interruption_id
                && current.thread["status"]["type"] != "active"
                && current.last_turn_id() == before.last_turn_id()
                && current.cwd == task.cwd => {}
        Ok(_) => {
            transition(
                store,
                task,
                &["submitting"],
                "superseded",
                "Goal or thread activity changed while loading",
                None,
            )
            .await;
            return;
        }
        Err(error) => {
            back_to_waiting(
                store,
                task,
                &format!("cannot verify loaded Goal: {error:#}"),
                Some(now + 60_000),
            )
            .await;
            return;
        }
    }
    let thread = task.thread_id.clone();
    if store
        .read(move |db| store::session_policy(db, &thread))
        .await
        .ok()
        .flatten()
        != Some(true)
    {
        transition(
            store,
            task,
            &["submitting"],
            "cancelled",
            "policy revoked before activating loaded Goal",
            None,
        )
        .await;
        return;
    }
    let result = client
        .rpc(
            "thread/goal/set",
            json!({"threadId":task.thread_id,"status":"active","origin":"automatic"}),
            Duration::from_secs(10),
        )
        .await;
    match result {
        Ok(value) => {
            let status = value["goal"]["status"].as_str().unwrap_or("unknown");
            transition(
                store,
                task,
                &["submitting"],
                "verifying",
                "goal restored; verifying executor wake",
                None,
            )
            .await;
            rt.verify_deadline
                .insert(task.id.clone(), now + VERIFY_DEADLINE);
            record(
                store,
                task,
                "goal_set",
                "accepted",
                &format!("goal status {status}"),
            )
            .await;
        }
        Err(error) if unknown_outcome(&error) => {
            transition(
                store,
                task,
                &["submitting"],
                "verifying",
                "goal set outcome unknown; reconciling without replay",
                None,
            )
            .await;
            rt.verify_deadline
                .insert(task.id.clone(), now + VERIFY_DEADLINE);
            record(store, task, "goal_set", "unknown", &format!("{error:#}")).await;
        }
        Err(error) => {
            back_to_waiting(
                store,
                task,
                &format!("goal restore rejected: {error:#}"),
                Some(now + 120_000),
            )
            .await;
        }
    }
}

/// Normal session resume routed by ownership. Desktop-held threads use the
/// IpcRouter continue message; unowned threads use official thread/resume plus
/// turn/start on our own app-server. Writer locks are never forced.
async fn execute_normal(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    task: &store::TaskRow,
) {
    let now = crate::core::now();
    match desktop_probe(&client.codex_home, &rt.desktop_temp_root, &task.thread_id).await {
        DesktopProbe::Owner(path) => match desktop_send(&path, &task.thread_id).await {
            Ok(()) => {
                transition(
                    store,
                    task,
                    &["submitting"],
                    "verifying",
                    "Desktop accepted the continue message; verifying a new turn",
                    None,
                )
                .await;
                rt.verify_deadline
                    .insert(task.id.clone(), now + VERIFY_DEADLINE);
                record(
                    store,
                    task,
                    "desktop_send",
                    "accepted",
                    "continue message acknowledged",
                )
                .await;
            }
            Err(error) if unknown_outcome(&error) => {
                transition(
                    store,
                    task,
                    &["submitting"],
                    "verifying",
                    "Desktop send outcome unknown; reconciling without replay",
                    None,
                )
                .await;
                rt.verify_deadline
                    .insert(task.id.clone(), now + VERIFY_DEADLINE);
                record(
                    store,
                    task,
                    "desktop_send",
                    "unknown",
                    &format!("{error:#}"),
                )
                .await;
            }
            Err(error) => {
                back_to_waiting(
                    store,
                    task,
                    &format!("Desktop continue rejected: {error:#}"),
                    Some(now + 120_000),
                )
                .await;
            }
        },
        DesktopProbe::NotOwner => {
            match client
                .rpc("thread/resume", json!({"threadId":task.thread_id,"excludeTurns":true}), Duration::from_secs(15))
                .await
            {
                Ok(_) => {
                    match client
                        .rpc(
                            "turn/start",
                            json!({"threadId":task.thread_id,"input":[{"type":"text","text":crate::codex_sessions::CONTINUE_INSTRUCTION}]}),
                            Duration::from_secs(15),
                        )
                        .await
                    {
                        Ok(response) => {
                            let turn_id = response["turn"]["id"].as_str().map(str::to_owned);
                            transition(store, task, &["submitting"], "verifying", "continue turn started; verifying execution", turn_id.as_deref()).await;
                            rt.verify_deadline.insert(task.id.clone(), now + VERIFY_DEADLINE);
                            record(store, task, "turn_start", "accepted", turn_id.as_deref().unwrap_or("turn id unavailable")).await;
                        }
                        Err(error) if unknown_outcome(&error) => {
                            transition(store, task, &["submitting"], "verifying", "turn start outcome unknown; reconciling without replay", None).await;
                            rt.verify_deadline.insert(task.id.clone(), now + VERIFY_DEADLINE);
                            record(store, task, "turn_start", "unknown", &format!("{error:#}")).await;
                        }
                        Err(error) => {
                            back_to_waiting(store, task, &format!("turn start rejected: {error:#}"), Some(now + 120_000)).await;
                        }
                    }
                }
                Err(error) if unknown_outcome(&error) => {
                    transition(store, task, &["submitting"], "verifying", "resume outcome unknown; reconciling without replay", None).await;
                    rt.verify_deadline.insert(task.id.clone(), now + VERIFY_DEADLINE);
                    record(store, task, "thread_resume", "unknown", &format!("{error:#}")).await;
                }
                Err(error) => {
                    back_to_waiting(store, task, &format!("blocked: {error:#}"), Some(now + 120_000)).await;
                }
            }
        }
        DesktopProbe::Unreachable => {
            back_to_waiting(
                store,
                task,
                "Desktop owner unreachable; keeping wait without a competing writer",
                Some(now + 120_000),
            )
            .await;
        }
    }
}

async fn mark_succeeded(
    store: &crate::storage::Store,
    task: &store::TaskRow,
    rt: &mut Runtime,
    detail: &str,
    turn: Option<&str>,
) {
    transition(store, task, &["verifying"], "succeeded", detail, turn).await;
    record(store, task, "verify", "succeeded", detail).await;
    rt.verify_deadline.remove(&task.id);
}

fn interrupted_turn(task: &store::TaskRow) -> Option<&str> {
    task.interruption_id.split(":turn:").nth(1)
}

/// Reconcile a submitted or unknown-outcome resume from observed state. A new
/// turn in the original thread is the success evidence; goals additionally need
/// their native lifecycle active with executor activity.
pub(super) async fn reconcile(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    task: &store::TaskRow,
) {
    let now = crate::core::now();
    let deadline = *rt
        .verify_deadline
        .entry(task.id.clone())
        .or_insert(now + VERIFY_DEADLINE);
    let observed = match refresh_thread(store, client, rt, &task.thread_id).await {
        Ok(observed) => observed,
        Err(_) => {
            if now >= deadline {
                transition(
                    store,
                    task,
                    &["verifying"],
                    "attention",
                    "verification failed; inspect the session before an explicit retry",
                    None,
                )
                .await;
                rt.verify_deadline.remove(&task.id);
            }
            return;
        }
    };
    let (state, _, _) = crate::codex_sessions::classify(&observed);
    let last_turn = observed.last_turn_id();
    let baseline = task
        .previous_turn_id
        .as_deref()
        .or_else(|| interrupted_turn(task));
    let new_turn = baseline
        .zip(last_turn.as_deref())
        .is_some_and(|(before, after)| before != after)
        && task
            .resume_turn_id
            .as_ref()
            .is_none_or(|expected| Some(expected) == last_turn.as_ref());
    let current_interruption = crate::codex_sessions::interruption_id(&observed);
    if task.mode == "goal" {
        let goal_status = observed
            .goal
            .as_ref()
            .and_then(|g| g["status"].as_str())
            .unwrap_or("");
        let woke = new_turn
            && observed.thread["turns"]
                .as_array()
                .and_then(|t| t.last())
                .is_some_and(|t| matches!(t["status"].as_str(), Some("inProgress" | "completed")));
        if matches!(goal_status, "active" | "complete") && woke {
            mark_succeeded(
                store,
                task,
                rt,
                "native goal lifecycle resumed and executor activity observed",
                last_turn.as_deref(),
            )
            .await;
        } else if state == SessionState::UsageLimited
            && current_interruption != task.interruption_id
        {
            transition(
                store,
                task,
                &["verifying"],
                "superseded",
                "a newer usage interruption was recorded",
                None,
            )
            .await;
            rt.verify_deadline.remove(&task.id);
        } else if now >= deadline {
            transition(
                store,
                task,
                &["verifying"],
                "attention",
                "goal state changed but no executor wake observed; manual review required",
                None,
            )
            .await;
            record(store, task, "verify", "attention", "no executor wake").await;
            rt.verify_deadline.remove(&task.id);
        }
    } else if new_turn {
        mark_succeeded(
            store,
            task,
            rt,
            "a new turn was observed in the original thread",
            last_turn.as_deref(),
        )
        .await;
    } else if current_interruption != task.interruption_id {
        transition(
            store,
            task,
            &["verifying"],
            "superseded",
            "interruption identity changed without the expected new turn",
            None,
        )
        .await;
        rt.verify_deadline.remove(&task.id);
    } else if now >= deadline {
        transition(
            store,
            task,
            &["verifying"],
            "attention",
            "no new turn after the resume request; explicit retry required",
            None,
        )
        .await;
        record(store, task, "verify", "attention", "no new turn").await;
        rt.verify_deadline.remove(&task.id);
    }
}
