//! Reconcile a lost final ACK against a typed delegation in the original chat.
//! The only writes here are to Relay's outbox and wait audit. Job execution,
//! host Goal control and consent remain with their respective owners.
use super::*;
use crate::delivery::{Claim, DeliveryError, FailureKind};

pub(crate) enum Check {
    Preview,
    Record,
    Claim(String),
}

// Legacy timeouts have no structured failure kind. Only these two recorded
// errors enable matching the old envelope without a delivery and event ID.
const LEGACY_TIMEOUT: &str = "(error LIKE 'host delivery deadline exceeded (3s)%'
                              OR error LIKE 'Desktop sequence deadline exceeded (3s)%')";
pub(crate) fn uncertain_attempts() -> String {
    format!("(outcome IN ('lease_expired','receipt_unknown') OR {LEGACY_TIMEOUT})")
}

pub(super) fn recorded(db: &Connection, wait: &str) -> Result<Option<Value>> {
    let detail: Option<String> = db
        .query_row(
            "SELECT detail FROM goal_wait_audits WHERE wait_id=? AND status='delivery_observed'
         ORDER BY sequence DESC LIMIT 1",
            [wait],
            |r| r.get(0),
        )
        .optional()?;
    Ok(detail.map(|s| serde_json::from_str(&s)).transpose()?)
}

pub(crate) async fn recover_claim(store: &Store, claim: &Claim) -> Result<bool> {
    if claim.event["goal_wait_phase"] != "completion" || claim.delivery.attempts <= 1 {
        return Ok(false);
    }
    let delivery = claim.delivery.id.clone();
    let uncertain = store
        .read(move |db| {
            let sql = format!(
                "SELECT EXISTS(SELECT 1 FROM delivery_attempts WHERE delivery_id=? AND {})",
                uncertain_attempts()
            );
            Ok(db.query_row(&sql, [delivery], |r| r.get::<_, bool>(0))?)
        })
        .await?;
    if !uncertain {
        return Ok(false);
    }

    let result = reconcile(
        store,
        claim.event["goal_wait_id"]
            .as_str()
            .context("missing Goal wait")?
            .into(),
        claim.delivery.id.clone(),
        claim.event["goal_wait_revision"]
            .as_i64()
            .context("missing Goal revision")?,
        None,
        Check::Claim(claim.token.clone()),
    )
    .await;
    if !result.is_ok_and(|v| v["notification_observed"] == true) {
        let error = DeliveryError(
            FailureKind::ReceiptUnknown,
            "Desktop send outcome unknown; inspect the original delegation with goal-wait --reconcile-delivery and --turn-id",
        );
        store
            .complete_claim(claim.clone(), Err(error.into()))
            .await?;
    }
    Ok(true)
}

struct Lookup {
    controller: Controller,
    identity: Value,
    prompts: Vec<String>,
    since: i64,
}

impl Lookup {
    fn load(db: &Connection, wait: &str, delivery: &str, revision: i64) -> Result<Self> {
        let record = read(db, wait)?;
        ensure!(
            record.revision == revision,
            "goal wait revision changed; inspect the current handoff"
        );
        ensure!(
            record.feedback_delivery.is_none()
                && matches!(
                    record.status.as_str(),
                    "resumed" | "suppressed" | "cancelled" | "attention"
                ),
            "wait is not in final delivery"
        );
        let snapshot: Value = serde_json::from_str(&record.session_snapshot)?;
        let reg = &snapshot["registration"];
        ensure!(
            reg["adapter"] == "desktop_experimental"
                && reg["session_id"] == record.controller.thread_id
                && reg["caller_thread_id"] == record.controller.thread_id,
            "not an original Desktop goal delivery"
        );

        let (event, job, run, kind): (String,String,String,String) = db.query_row(
            "SELECT e.id,e.job_id,e.run_id,e.kind FROM deliveries d
             JOIN events e ON e.id=d.event_id JOIN targets t ON t.id=d.target_id AND t.job_id=e.job_id
             JOIN goal_wait_jobs m ON m.job_id=e.job_id AND m.run_id=e.run_id
             WHERE d.id=? AND m.wait_id=? AND t.session_key=?",
            params![delivery, wait, record.session_key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        ensure!(
            terminal(&kind),
            "only a terminal event may settle a final handoff"
        );
        let sql = format!(
            "SELECT min(started),coalesce(max({LEGACY_TIMEOUT}),0)
                           FROM delivery_attempts WHERE delivery_id=? AND {}",
            uncertain_attempts()
        );
        let (since, legacy): (Option<i64>, bool) =
            db.query_row(&sql, [delivery], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let since = since.context("no uncertain send attempt for this delivery")?;

        let value = brief(db, wait)?;
        let members = value["jobs"].as_array().context("missing wait members")?;
        let results = crate::output::terminal_results(db, members);
        ensure!(
            !results.is_empty()
                && results
                    .iter()
                    .all(|r| r["status"].as_str().is_some_and(terminal)),
            "original terminal run evidence unavailable"
        );
        let identity = json!({"goal_wait_id":wait,"request_id":value["request_id"],"delivery_id":delivery,
            "event_id":event,"job_id":job,"run_id":run});
        let mut message = identity.clone();
        message["results"] = json!(results);
        let mut prompts = vec![crate::adapters::notification_prompt(&message)];
        if legacy {
            message["delivery_id"] = Value::Null;
            prompts.push(crate::adapters::notification_prompt(&message));
        }
        Ok(Self {
            controller: record.controller,
            identity,
            prompts,
            since,
        })
    }
}

/// A turn ID is a search hint. The saved host selection and the native chat
/// history supply the evidence. Preview can run against a read-only 0.1.29 DB.
pub(crate) async fn reconcile(
    store: &Store,
    wait: String,
    delivery: String,
    revision: i64,
    turn: Option<String>,
    check: Check,
) -> Result<Value> {
    for id in [&wait, &delivery].into_iter().chain(turn.iter()) {
        validate_id(id)?
    }
    let w = wait.clone();
    let d = delivery.clone();
    let lookup = store
        .read(move |db| {
            let tx = db.transaction()?;
            if let Some(existing) = recorded(&tx, &w)? {
                ensure!(existing["delivery_id"] == d, "different final delivery");
                return Ok(None);
            }
            Ok(Some(Lookup::load(&tx, &w, &d, revision)?))
        })
        .await?;
    let Some(lookup) = lookup else {
        return store.goal_wait(wait, false, None).await;
    };
    let evidence = lookup
        .controller
        .current_installation()
        .await?
        .find_delegation(turn, &lookup.prompts, lookup.since)
        .await?;
    let Some(evidence) = evidence else {
        let mut state = store.goal_wait(wait, false, None).await?;
        state["receipt_check"] = json!({"status":"unverified","delivery_id":delivery,"next_step":"Supply the delegation turn ID from the original chat. If the host has no matching record, preserve the uncertain attempt."});
        return Ok(state);
    };
    let mut receipt = lookup.identity;
    receipt
        .as_object_mut()
        .unwrap()
        .extend(evidence.as_object().unwrap().clone());
    if matches!(check, Check::Preview) {
        let mut state = store.goal_wait(wait, false, None).await?;
        state["receipt_check"] = json!({"status":"matched","evidence":receipt});
        return Ok(state);
    }

    store
        .call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            if recorded(&tx, &wait)?.is_none() {
                record_evidence(&tx, &wait, &delivery, revision, &check, &receipt)?;
            }
            let result = view(&tx, &wait)?;
            tx.commit()?;
            Ok(result)
        })
        .await
}

fn record_evidence(
    tx: &Connection,
    wait: &str,
    delivery: &str,
    revision: i64,
    check: &Check,
    receipt: &Value,
) -> Result<()> {
    let current = read(tx, wait)?;
    ensure!(
        current.revision == revision,
        "goal wait revision changed while checking the receipt"
    );
    let (status, owner, until, expires): (String, Option<String>, Option<i64>, i64) = tx
        .query_row(
            "SELECT status,token,lease_until,expires FROM deliveries WHERE id=?",
            [delivery],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
    let at = now();
    if let Check::Claim(token) = check {
        ensure!(
            status == "leased" && owner.as_ref() == Some(token) && until.is_some_and(|t| t > at),
            "delivery claim changed"
        );
    } else {
        ensure!(
            status != "leased",
            "delivery has an outstanding claim; inspect after it settles"
        );
    }

    // Closing or expiring a wait removes control authority. Its independently
    // observed message can still be audited without reopening it or its outbox.
    let live = current.status == "resumed"
        && current.expires > at
        && expires > at
        && matches!(status.as_str(), "leased" | "retry_wait" | "pending");
    let mut audit_revision = revision;
    if live {
        tx.execute("UPDATE deliveries SET status='notification_recorded',failure_kind=NULL,last_error=NULL,
            token=NULL,lease_until=NULL WHERE id=?", [delivery])?;
        if let Check::Claim(token) = check {
            tx.execute(
                "UPDATE delivery_attempts SET ended=?,outcome='delivery_observed'
                WHERE delivery_id=? AND token=? AND ended IS NULL",
                params![at, delivery, token],
            )?;
        }
        // notified=1 is a positive transport ACK; 2 is independent native evidence.
        let changed = tx.execute(
            "UPDATE goal_waits SET notified=2,revision=revision+1,updated=?
            WHERE id=? AND revision=? AND notified=0 AND feedback_delivery IS NULL",
            params![at, wait, revision],
        )?;
        ensure!(changed == 1, "final receipt already settled");
        audit_revision += 1;
    }
    audit(
        tx,
        wait,
        audit_revision,
        "delivery_observed",
        &serde_json::to_string(receipt)?,
    )
}
