//! Resume the existing native Goal on the executor that can actually run it.
use super::*;
use crate::goal_control::Goal;

async fn permitted(store: &crate::storage::Store, task: &store::TaskRow) -> bool {
    let id = task.id.clone();
    let thread = task.thread_id.clone();
    store
        .read(move |db| {
            Ok(store::session_policy(db, &thread)? == Some(true)
                && store::task(db, &id)?.is_some_and(|row| row.status == "submitting"))
        })
        .await
        .unwrap_or(false)
}

fn native_goal(observed: &Observed) -> Option<Goal> {
    serde_json::from_value(observed.goal.clone()?).ok()
}

/// Retain a fingerprint of the immutable fields without copying the user's
/// objective into the attempt log. Status, usage and timestamps may advance.
fn identity(goal: &Goal) -> String {
    let fields = json!([
        goal.thread_id,
        goal.created_at,
        goal.objective,
        goal.token_budget,
        goal.extra
    ]);
    crate::archive::hash(fields.to_string().as_bytes())
}

/// A secondary app-server can activate a persisted Goal but cannot schedule
/// turns for another writer. In that case first prove Desktop owns the idle
/// thread, then activate status-only and wake that same host once.
pub(super) async fn execute_goal(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    task: &store::TaskRow,
    before: &Observed,
) {
    let now = crate::core::now();
    let Some(original) = native_goal(before).filter(|g| g.thread_id == task.thread_id) else {
        back_to_waiting(
            store,
            task,
            "cannot verify native Goal identity",
            Some(now + 60_000),
        )
        .await;
        return;
    };
    if !before.ready_for_goal_resume() {
        back_to_waiting(
            store,
            task,
            "waiting for the original quota-interrupted turn to settle",
            Some(now + 60_000),
        )
        .await;
        return;
    }
    let mut owner = match client
        .rpc(
            "thread/resume",
            json!({"threadId":task.thread_id,"excludeTurns":true}),
            Duration::from_secs(15),
        )
        .await
    {
        Ok(_) => None,
        Err(error)
            if error.to_string()
                == format!(
                    "Codex RPC rejected: thread {} already has an active writer",
                    task.thread_id
                ) =>
        {
            let Some(owner) =
                desktop::GoalOwner::find(&client.codex_home, &rt.desktop_temp_root, before).await
            else {
                back_to_waiting(
                    store,
                    task,
                    "active writer; waiting for the original idle Desktop owner",
                    Some(now + 60_000),
                )
                .await;
                return;
            };
            Some(owner)
        }
        Err(error) if unknown_outcome(&error) => {
            record(
                store,
                task,
                "thread_resume",
                "unknown",
                &format!("{error:#}"),
            )
            .await;
            verify(
                store,
                rt,
                task,
                "Goal executor load outcome unknown; reconciling without replay",
            )
            .await;
            return;
        }
        Err(error) => {
            back_to_waiting(
                store,
                task,
                &format!("cannot load original Goal executor: {error:#}"),
                Some(now + 60_000),
            )
            .await;
            return;
        }
    };
    let current = match refresh_thread(store, client, rt, &task.thread_id).await {
        Ok(current) => current,
        Err(error) => {
            back_to_waiting(
                store,
                task,
                &format!("cannot verify native Goal: {error:#}"),
                Some(now + 60_000),
            )
            .await;
            return;
        }
    };
    if !native_goal(&current)
        .is_some_and(|g| original.same_identity(&g) && original.status == g.status)
        || crate::codex_sessions::classify(&current).0 != SessionState::UsageLimited
        || crate::codex_sessions::interruption_id(&current) != task.interruption_id
        || !current.ready_for_goal_resume()
        || current.last_turn_id() != before.last_turn_id()
        || current.cwd != task.cwd
    {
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
    if !permitted(store, task).await {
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

    let needs_wake = owner.is_some() || original.status == "active";
    let route = if needs_wake {
        "explicit_wake"
    } else {
        "native_activation"
    };
    let fingerprint = identity(&original);
    let id = task.id.clone();
    if store
        .call(move |db| store::attempt(db, &id, "goal_route", route, &fingerprint, now))
        .await
        .is_err()
    {
        back_to_waiting(
            store,
            task,
            "could not persist Goal verification evidence",
            Some(now + 60_000),
        )
        .await;
        return;
    }

    if original.status == "usageLimited" {
        let result = client
            .rpc(
                "thread/goal/set",
                json!({"threadId":task.thread_id,"status":"active","origin":"automatic"}),
                Duration::from_secs(10),
            )
            .await;
        match result {
            Ok(value)
                if serde_json::from_value::<Goal>(value["goal"].clone())
                    .is_ok_and(|g| original.same_identity(&g) && g.status == "active") =>
            {
                record(
                    store,
                    task,
                    "goal_set",
                    "accepted",
                    "original native Goal active",
                )
                .await;
            }
            Err(error)
                if !unknown_outcome(&error)
                    && error.to_string().starts_with("Codex RPC rejected:") =>
            {
                back_to_waiting(
                    store,
                    task,
                    &format!("goal restore rejected: {error:#}"),
                    Some(now + 120_000),
                )
                .await;
                return;
            }
            _ => {
                record(
                    store,
                    task,
                    "goal_set",
                    "unknown",
                    "no matching native Goal receipt",
                )
                .await;
                verify(
                    store,
                    rt,
                    task,
                    "Goal activation outcome unknown; reconciling without replay",
                )
                .await;
                return;
            }
        }
    }

    // Activating an executor loaded by this client schedules its native turn.
    // An already-active Goal with a quota-failed turn still needs one wake.
    if needs_wake {
        let action = if owner.is_some() {
            "desktop_send"
        } else {
            "turn_start"
        };
        let result = wake(store, client, rt, task, before, &original, owner.as_mut()).await;
        match result {
            Ok(()) => {
                record(
                    store,
                    task,
                    action,
                    "accepted",
                    "original executor acknowledged wake",
                )
                .await
            }
            Err(error) => {
                record(store, task, action, "unconfirmed", &format!("{error:#}")).await;
                verify(
                    store,
                    rt,
                    task,
                    "Goal wake unconfirmed; reconciling without replay",
                )
                .await;
                return;
            }
        }
    }
    verify(store, rt, task, "verifying original Goal executor activity").await;
}

async fn verify(
    store: &crate::storage::Store,
    rt: &mut Runtime,
    task: &store::TaskRow,
    detail: &str,
) {
    transition(store, task, &["submitting"], "verifying", detail, None).await;
    rt.verify_deadline
        .insert(task.id.clone(), crate::core::now() + VERIFY_DEADLINE);
}

async fn wake(
    store: &crate::storage::Store,
    client: &Client,
    rt: &mut Runtime,
    task: &store::TaskRow,
    before: &Observed,
    original: &Goal,
    mut owner: Option<&mut desktop::GoalOwner>,
) -> Result<()> {
    if let Some(peer) = &mut owner {
        peer.check_idle(before).await?;
    }
    let current = refresh_thread(store, client, rt, &task.thread_id).await?;
    ensure!(
        native_goal(&current).is_some_and(|g| original.same_identity(&g) && g.status == "active")
            && current.last_turn_id() == before.last_turn_id()
            && current.cwd == task.cwd
            && current.ready_for_goal_resume()
            && permitted(store, task).await,
        "Goal, policy or original turn changed before wake"
    );
    match owner {
        Some(peer) => peer.wake(task).await,
        None => {
            let result = client.rpc("turn/start", json!({"threadId":task.thread_id,"input":[{"type":"text","text":crate::codex_sessions::CONTINUE_INSTRUCTION}]}), Duration::from_secs(15)).await?;
            ensure!(
                result["turn"]["id"].is_string(),
                "turn/start outcome unknown"
            );
            Ok(())
        }
    }
}

/// An injected continuation turn can finish even when the Goal scheduler is
/// asleep. After an explicit wake require either Goal completion or a further
/// turn. The route and immutable identity survive Relay restarts.
pub(super) async fn executor_progress(
    store: &crate::storage::Store,
    client: &Client,
    task: &store::TaskRow,
    observed: &Observed,
    baseline: Option<&str>,
) -> Result<Option<String>> {
    use rusqlite::OptionalExtension;
    let Some(baseline) = baseline.filter(|id| !id.is_empty()) else {
        return Ok(None);
    };
    if observed.cwd != task.cwd {
        return Ok(None);
    }
    let id = task.id.clone();
    let route = store
        .read(move |db| {
            Ok(db
                .query_row(
                    "SELECT outcome,evidence FROM codex_resume_attempts
             WHERE task_id=? AND action='goal_route' ORDER BY sequence DESC LIMIT 1",
                    [id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()?)
        })
        .await?;
    let needed = if let Some((route, fingerprint)) = route {
        let Some(goal) = native_goal(observed).filter(|g| identity(g) == fingerprint) else {
            return Ok(None);
        };
        if route == "explicit_wake" && goal.status != "complete" {
            2
        } else {
            1
        }
    } else {
        // Older versions only requested native activation on their own writer.
        1
    };
    // An unloaded reader can reconstruct the currently open last turn as
    // interrupted until the writer flushes its completion. Read preceding
    // completed turns in the SAME page, including on fast-moving Goals.
    let page = client
        .rpc(
            "thread/turns/list",
            json!({
                "threadId":task.thread_id,"sortDirection":"desc","limit":3,"itemsView":"notLoaded"
            }),
            Duration::from_secs(10),
        )
        .await?;
    let turns = page["data"].as_array().context("missing native turns")?;
    let mut activity = turns
        .iter()
        .take_while(|turn| turn["id"].as_str() != Some(baseline))
        .filter(|turn| matches!(turn["status"].as_str(), Some("completed" | "inProgress")))
        .filter_map(|turn| turn["id"].as_str());
    let Some(latest) = activity.next() else {
        return Ok(None);
    };
    if needed == 2 && !activity.any(|id| id != latest) {
        return Ok(None);
    }
    Ok(Some(latest.to_owned()))
}
