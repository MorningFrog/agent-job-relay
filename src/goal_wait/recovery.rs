//! Reconnect to recorded handoffs without admitting work or replaying controls.
use super::*;

pub(super) fn describe(value: &mut Value) {
    let state = value["status"].as_str().unwrap_or("");
    let settled = value["notification_accepted"] == true || value["notification_observed"] == true;
    let expired = value["expires_at"].as_i64().is_some_and(|t| t <= now())
        && !(state == "resumed" && settled);
    let action = if expired {
        "host_control"
    } else {
        match state {
            "prepared" => "submit",
            "sealed" => "native_pause",
            "waiting" => "wait",
            "resumed" if value["feedback"].is_object() => "report_then_pause",
            "resumed" if settled => "inspect_results",
            "resumed" => "await_notification",
            _ => "host_control",
        }
    };
    set_action(value, action);
    if expired {
        value["next_step"] =
            json!("Handoff expired. Retain the original runs and use the original host controls.");
    }
}

pub(crate) fn set_action(value: &mut Value, action: &str) {
    let (actor, next_step) = match action {
        "submit" => ("agent", "Submit with this original binding."),
        "native_pause" => (
            "original_chat",
            "Before expires_at, native-pause this Goal now and immediately confirm success with job_goal_wait(confirm_paused=true, expected_revision=confirmation_revision). If delayed past expiry, inspect this wait before touching the Goal.",
        ),
        "confirm_pause" => (
            "agent",
            "Confirm the original native success with job_goal_wait(confirm_paused=true, expected_revision=confirmation_revision). If success is uncertain, preserve the handoff and use host controls.",
        ),
        "report_then_pause" => (
            "original_chat",
            "Report this feedback, then native-pause and confirm this same wait/revision even if jobs finished. If pause already succeeded, only confirm it. Preserve uncertain handoffs.",
        ),
        "wait" => (
            "relay",
            "End this turn. Relay waits for the original host turn to finish before restoring the Goal.",
        ),
        "await_notification" => (
            "relay",
            "Yield while Relay settles final delivery. For a missing ACK, inspect the delivery and reconcile the original Desktop delegation turn using goal-wait --reconcile-delivery.",
        ),
        "inspect_results" => (
            "agent",
            "Summarize terminal member evidence. Inspect only original jobs whose evidence is needed.",
        ),
        "reconnect_request" => (
            "agent",
            "Reconnect once with the original request_id and workspace.",
        ),
        _ => (
            "original_chat",
            "Retain the original IDs and use the original host controls. Preserve any uncertain handoff.",
        ),
    };
    value["continuation"] = json!({
        "action":action,
        "actor":actor,
        "requires_original_chat":true,
        "can_admit":action=="submit",
        "retry_native_mutation":false,
        "confirmation_revision":if matches!(action,"native_pause"|"confirm_pause"|"report_then_pause") {value["revision"].clone()} else {Value::Null},
    });
    value["next_step"] = json!(next_step);
}

pub(crate) fn for_request(db: &Connection, request: &str) -> Result<Vec<Value>> {
    let mut q =
        db.prepare("SELECT id FROM goal_waits WHERE consent_id=? ORDER BY rowid DESC LIMIT 16")?;
    q.query_map([request], |r| r.get::<_, String>(0))?
        .map(|id| brief(db, &id?))
        .collect()
}

impl Store {
    /// A bounded local read, using the freshly registered caller. Never adopts
    /// another request's consent or changes the recorded host binding.
    pub(crate) async fn pending_goal_handoff(
        &self,
        session_key: String,
        observed: Option<(Controller, Goal)>,
    ) -> Result<Option<Value>> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
        loop {
            let key = session_key.clone();
            let observed = observed.clone();
            let result = self.read(move |db| {
                let tx = db.transaction()?;
                let keys = crate::session::related_restarted_desktop_keys(&tx, &key)?;
                let mut id: Option<String> = None;
                for candidate_key in &keys {
                    id = tx.query_row(
                        "SELECT id FROM goal_waits WHERE session_key=?1 AND (status IN ('prepared','sealed','pausing','waiting','resuming') OR (status='resumed' AND notified=0)) AND (status<>'prepared' OR expires>?2) ORDER BY rowid LIMIT 1",
                        params![candidate_key, now()],
                        |r| r.get(0),
                    ).optional()?;
                    if id.is_some() {
                        break;
                    }
                }
                // After an initial pause timeout, an unscoped reconnect must
                // not issue an ordinary job binding for that same paused Goal.
                let id = match id {
                    Some(id) => id,
                    None if observed.as_ref().is_some_and(|(_, goal)| goal.status == "paused") => {
                        let mut latest = None;
                        for candidate_key in &keys {
                            latest = tx.query_row(
                                "SELECT id FROM (SELECT id,status,consent_id FROM goal_waits WHERE session_key=? ORDER BY rowid DESC LIMIT 1)
                                 WHERE status='attention' AND consent_id IS NOT NULL",
                                [candidate_key],
                                |row| row.get(0),
                            ).optional()?;
                            if latest.is_some() {
                                break;
                            }
                        }
                        let Some(id) = latest else { return Ok(None) };
                        id
                    }
                    None => return Ok(None),
                };
                let record = read(&tx, &id)?;
                let session = crate::session::read_session(&tx, &key)?;
                let mut value = brief(&tx, &id)?;
                let same_goal = match observed.as_ref() {
                    Some((controller, goal)) => record.expected.same_identity(goal)
                        && controller.same_installation(&record.controller),
                    None => false,
                };
                let same_binding = if record.session_key == key {
                    serde_json::to_string(&json!({"registration":session.registration,"endpoint_identity":session.endpoint_identity}))? == record.session_snapshot
                        && session.connected
                } else {
                    let original = crate::session::read_session(&tx, &record.session_key)?;
                    serde_json::to_string(&json!({"registration":original.registration,"endpoint_identity":original.endpoint_identity}))? == record.session_snapshot
                        && crate::adapters::same_restarted_desktop_chat(&original, &session)
                };
                let status = observed.as_ref().map(|(_, goal)| goal.status.as_str());
                if record.status == "attention" && !(same_goal && same_binding && value["late_pause"].is_object()) {
                    return Ok(None);
                }
                value["goal_status"] = json!(status);
                if !same_goal || !same_binding || !matches!(status, Some("active" | "paused")) {
                    set_action(&mut value, "host_control");
                } else if status == Some("paused")
                    && matches!(value["continuation"]["action"].as_str(), Some("native_pause" | "report_then_pause"))
                {
                    set_action(&mut value, "confirm_pause");
                }
                // The host can start handling a final message before its ACK
                // reaches our transaction. Settle only this local live claim;
                // do not probe/poll the host or mark it accepted ourselves.
                value["diagnostics"]["next_action"] = value["continuation"]["action"].clone();
                let in_flight = value["continuation"]["action"] == "await_notification"
                    && tx.query_row("SELECT EXISTS(SELECT 1 FROM deliveries d JOIN targets t ON t.id=d.target_id JOIN goal_wait_jobs m ON m.job_id=t.job_id WHERE m.wait_id=? AND d.status='leased' AND d.lease_until>? AND d.expires>?)", params![id,now(),now()], |r| r.get::<_,bool>(0))?;
                Ok(Some((value,in_flight)))
            }).await?;
            match result {
                Some((_, true)) if tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
                Some((value, _)) => return Ok(Some(value)),
                None => return Ok(None),
            }
        }
    }
}
