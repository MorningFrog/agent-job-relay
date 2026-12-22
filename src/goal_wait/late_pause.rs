//! Explicit recovery of the initial sealed -> timeout transition. Recovery
//! records a verified pause; only the ordinary waiting worker may restore it.
use super::*;

pub(super) const TIMEOUT_REASON: &str = "originating-host pause was not confirmed within five minutes; admitted commands were retained; use host goal controls explicitly";

pub(super) fn timed_out(db: &Connection, w: &Wait) -> Result<bool> {
    if w.status != "attention"
        || w.paused.is_some()
        || w.feedback_count != 0
        || !w.controller.host_pause
    {
        return Ok(false);
    }
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM goal_wait_audits t JOIN goal_wait_audits s
         ON s.wait_id=t.wait_id AND s.revision=t.revision-1 AND s.status='sealed'
         WHERE t.wait_id=? AND t.revision=? AND t.status='attention' AND t.detail=?)",
        params![w.id, w.revision, TIMEOUT_REASON],
        |r| r.get(0),
    )?)
}

/// Check the frozen members and their original targets in the same snapshot.
/// Terminal deliveries may be re-enabled only if timeout alone suppressed an
/// unattempted, unexpired notification. Never create a delivery or execution.
fn eligible(db: &Connection, w: &Wait, revision: i64) -> Result<Vec<String>> {
    ensure!(
        w.revision == revision && timed_out(db, w)?,
        "expected the original initial pause timeout revision"
    );
    binding_matches(w, &crate::session::read_session(db, &w.session_key)?)?;
    let request: String = db
        .query_row(
            "SELECT consent_id FROM goal_waits WHERE id=?",
            [&w.id],
            |r| r.get(0),
        )
        .context("late recovery requires the original scoped request")?;
    crate::goal_consent::verify_admitted(db, &request, &w.session_key, &w.expected, &w.controller)?;
    let newer: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM goal_waits original
        JOIN sessions os ON os.key=original.session_key JOIN sessions ns ON ns.agent=os.agent AND ns.logical=os.logical AND ns.host=os.host
        JOIN goal_waits other ON other.session_key=ns.key AND other.rowid>original.rowid WHERE original.id=?)",
        [&w.id], |r|r.get(0))?;
    ensure!(!newer, "another handoff has superseded this wait");
    let mut members = db.prepare("SELECT job_id,run_id FROM goal_wait_jobs WHERE wait_id=?")?;
    let mut rearm = Vec::new();
    let mut count = 0;
    for member in members.query_map([&w.id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (id, run) = member?;
        let job = read_job(db, &id)?;
        ensure!(
            job.run_id == run && !job.cancel_requested && job.status != JobState::Cancelled,
            "original run changed or was cancelled"
        );
        let target: String = db
            .query_row(
                "SELECT id FROM targets WHERE job_id=? AND session_key=? AND active=1",
                params![id, w.session_key],
                |r| r.get(0),
            )
            .context("original notification target no longer active")?;
        if job.status.is_terminal() {
            let delivery: String=db.query_row("SELECT d.id FROM deliveries d JOIN events e ON e.id=d.event_id
                WHERE d.target_id=? AND e.job_id=? AND e.run_id=? AND e.kind=?
                  AND d.attempts=0 AND d.expires>? AND d.status='cancelled' AND d.failure_kind='goal_wait'
                  AND d.last_error IN (?, 'goal wait closed; completion retained locally')",
                params![target,id,run,job.status.as_str(),now(),TIMEOUT_REASON],|r|r.get(0))
                .context("original terminal delivery unavailable, expired or already attempted")?;
            rearm.push(delivery);
        }
        count += 1;
    }
    ensure!(count > 0, "no retained members");
    Ok(rearm)
}

fn prior(
    db: &Connection,
    wait: &str,
    revision: i64,
    turn: &str,
    proof: Option<&str>,
) -> Result<Option<Value>> {
    let detail: Option<String> = db
        .query_row(
            "SELECT detail FROM goal_wait_audits WHERE wait_id=?
        AND status='late_pause_recovered' AND revision=?",
            params![wait, revision.checked_add(1).context("invalid revision")?],
            |r| r.get(0),
        )
        .optional()?;
    let Some(detail) = detail else {
        return Ok(None);
    };
    let receipt: Value = serde_json::from_str(&detail)?;
    ensure!(
        receipt["turn_id"] == turn && proof.is_none_or(|p| receipt["proof"] == p),
        "pause recovery receipt mismatch"
    );
    let mut state = view(db, wait)?;
    state["late_pause"] = receipt;
    Ok(Some(state))
}

pub(crate) async fn recover(
    store: &Store,
    wait: String,
    revision: i64,
    turn: String,
    proof: Option<String>,
    caller: Option<String>,
) -> Result<Value> {
    validate_id(&wait)?;
    validate_id(&turn)?;
    ensure!(
        revision > 1
            && proof
                .as_ref()
                .is_none_or(|p| p.len() == 64 && p.bytes().all(|b| b.is_ascii_hexdigit())),
        "invalid recovery revision or proof"
    );
    // Serialize competing applies with each other and the progress worker.
    // A retry can then return its saved receipt even after the Goal is active.
    let _guard = if proof.is_some() {
        Some(hold_wait_lock(store, &wait).await?)
    } else {
        None
    };
    let key = wait.clone();
    let turn_key = turn.clone();
    let supplied = proof.clone();
    let (w, orig_session, previous, sealed_at) = store
        .read(move |db| {
            let tx = db.transaction()?;
            let w = read(&tx, &key)?;
            let orig_session = crate::session::read_session(&tx, &w.session_key)?;
            if supplied.is_some() {
                let caller_matches = caller.as_deref() == Some(&w.session_snapshot)
                    || caller.as_deref().is_some_and(|snapshot| {
                        crate::adapters::same_restarted_desktop_snapshot(&orig_session, snapshot)
                    });
                ensure!(
                    caller_matches,
                    "apply recovery from the original Desktop chat terminal"
                );
            }
            let previous = prior(&tx, &key, revision, &turn_key, supplied.as_deref())?;
            if previous.is_some() {
                return Ok((w, orig_session, previous, 0));
            }
            eligible(&tx, &w, revision)?;
            let at = tx.query_row(
                "SELECT at FROM goal_wait_audits WHERE wait_id=? AND revision=? AND status='sealed'",
                params![key, revision - 1],
                |row| row.get::<_, i64>(0),
            )?;
            Ok((w, orig_session, None, at))
        })
        .await?;
    if let Some(previous) = previous {
        return Ok(previous);
    }
    if crate::adapters::can_follow_desktop_restart(&orig_session) {
        crate::adapters::verify_desktop_host(&orig_session).await?;
    }
    let controller = w.controller.current_installation().await?;
    let evidence = controller
        .pause_confirmation(&turn, &wait, revision - 1, sealed_at)
        .await?;
    let paused = controller
        .read()
        .await?
        .context("original Goal no longer exists")?;
    ensure!(
        w.expected.same_identity(&paused) && paused.status == "paused",
        "original Goal is no longer the acknowledged paused Goal"
    );
    // Native Goal timestamps use seconds. A newer pause or other observable
    // change after the attestation requires the original user's host controls.
    let confirmed = evidence["confirmation_at_ms"]
        .as_i64()
        .context("missing confirmation timestamp")?;
    ensure!(
        (sealed_at / 1000..=confirmed / 1000).contains(&paused.updated_at),
        "pause timestamp does not match the original handoff; keep current host state"
    );
    let fingerprint = crate::archive::hash(&serde_json::to_vec(&json!([
        wait,
        revision,
        evidence,
        paused,
        w.session_snapshot
    ]))?);
    let mut receipt = evidence;
    receipt["proof"] = json!(fingerprint);
    receipt["source"] = json!("original_chat_pause_confirmation");
    receipt["sealed_revision"] = json!(revision - 1);
    receipt["timeout_revision"] = json!(revision);
    receipt["pause_updated_at"] = json!(paused.updated_at);
    let Some(proof) = proof else {
        let mut state = store
            .read(move |db| {
                let tx = db.transaction()?;
                eligible(&tx, &read(&tx, &wait)?, revision)?;
                view(&tx, &wait)
            })
            .await?;
        receipt["status"] = json!("verified");
        state["late_pause"] = receipt;
        return Ok(state);
    };
    ensure!(
        proof == fingerprint,
        "pause evidence changed since preview; keep current host state"
    );
    store.call(move |db| {
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let deliveries = eligible(&tx, &read(&tx, &wait)?, revision)?;
        for delivery in &deliveries {
            tx.execute(
                "UPDATE deliveries SET status='pending',next_at=?,last_error=NULL,failure_kind=NULL WHERE id=?",
                params![now(), delivery],
            )?;
        }
        let changed = tx.execute(
            "UPDATE goal_waits SET status='waiting',revision=revision+1,paused=?,updated=?,next_at=?,
             expires=?,detail='original native pause recovered' WHERE id=? AND revision=?",
            params![serde_json::to_string(&paused)?, now(), now(), i64::MAX, wait, revision],
        )?;
        ensure!(changed == 1, "pause recovery revision changed");
        receipt["status"] = json!("recovered");
        receipt["rearmed_delivery_ids"] = json!(deliveries);
        audit(&tx, &wait, revision + 1, "late_pause_recovered", &serde_json::to_string(&receipt)?)?;
        let mut state = view(&tx, &wait)?;
        state["late_pause"] = receipt;
        tx.commit()?;
        Ok(state)
    }).await
}
