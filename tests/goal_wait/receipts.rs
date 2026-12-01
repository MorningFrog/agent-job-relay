//! End-to-end final receipt recovery against an isolated Desktop and native runner.
use super::*;

/// Use a real runner side effect, not just a count of durable Run IDs.
async fn start_receipt_job(f: &Fixture, mode: &str) -> (String, String, String) {
    f.activity.lock().unwrap()["send_mode"] = json!(mode);
    let connected = f
        .cli_value(&[
            "connect",
            "--request-label",
            "receipt recovery",
            "--wait-goal",
        ])
        .await;
    let wait = connected["binding"]["goal_wait_id"].as_str().unwrap();
    let request = connected["consent"]["request_id"].as_str().unwrap();
    let mut spec = f.spec("only-launch");
    spec.session = Some(connected["session_key"].as_str().unwrap().into());
    spec.command = CommandSpec::Exec {
        program: "sh".into(),
        args: vec!["-c".into(), "echo launched >> launches".into()],
    };
    let result = ipc::call(
        &f.store.config,
        Request::StartGoal {
            spec,
            goal_wait_id: wait.into(),
        },
    )
    .await
    .unwrap();
    f.pause_and_confirm(wait).await;
    let delivery = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let state = f.state(wait).await;
            if (mode == "hold_ack"
                && state["diagnostics"]["delivery"]["status"] == "leased"
                && f.controller.home.join("history.json").exists())
                || state["diagnostics"]["delivery"]["status"] == "retry_wait"
            {
                break state["diagnostics"]["delivery"]["delivery_id"]
                    .as_str()
                    .unwrap()
                    .to_owned();
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        f.state(wait).await["jobs"][0]["run_id"],
        result["job"]["run_id"]
    );
    (request.into(), wait.into(), delivery)
}

pub(super) fn assert_one_launch(f: &Fixture) {
    assert_eq!(
        std::fs::read_to_string(f.dir.path().join("launches")).unwrap(),
        "launched\n"
    );
    assert_eq!(f.mutations().len(), 1);
}

#[tokio::test]
async fn explicit_desktop_rejection_retries_same_delivery_and_waits_for_positive_ack() {
    let f = Fixture::new().await;
    let _daemon = f.daemon().await;
    let (request, wait, delivery) = start_receipt_job(&f, "reject").await;
    let rejected = f.state(&wait).await;
    let detail = rejected["diagnostics"]["delivery"]["error"]
        .as_str()
        .unwrap();
    assert!(detail.contains("tools/call") && detail.contains("-32002"));
    assert!(!detail.contains("private host diagnostic"));
    assert_eq!(rejected["notification_accepted"], false);
    assert_eq!(rejected["notification_observed"], false);
    assert_eq!(
        f.cli_value(&["connect", "--request-id", &request]).await["continuation"]["can_admit"],
        false
    );
    f.activity.lock().unwrap()["send_mode"] = Value::Null;
    tokio::time::timeout(Duration::from_secs(10), async {
        while f.state(&wait).await["notification_accepted"] != true {
            tokio::time::sleep(Duration::from_millis(25)).await
        }
    })
    .await
    .unwrap();
    assert!(
        f.messages
            .lock()
            .unwrap()
            .iter()
            .all(|m| m["params"]["callId"] == delivery)
    );
    assert_eq!(
        f.cli_value(&["connect", "--request-id", &request]).await["status"],
        "ready"
    );
    assert_one_launch(&f);
}

#[tokio::test]
async fn lost_final_ack_reconciles_only_the_typed_delegation_after_daemon_restart() {
    let f = Fixture::new().await;
    let mut daemon = f.daemon().await;
    let (request, wait, delivery) = start_receipt_job(&f, "lose_ack").await;
    daemon.kill().unwrap();
    daemon.wait().unwrap();
    let path = f.controller.home.join("history.json");
    let history: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let turn = history.as_object().unwrap().keys().next().unwrap();
    let mut untrusted = history.clone();
    untrusted[turn][0]["item"]["type"] = json!("agentMessage");
    std::fs::write(&path, untrusted.to_string()).unwrap();
    let args = [
        "goal-wait",
        &wait,
        "--reconcile-delivery",
        &delivery,
        "--turn-id",
        turn,
        "--expected-revision",
        "5",
        "--check-only",
    ];
    assert_eq!(
        f.cli_value(&args).await["receipt_check"]["status"],
        "unverified"
    );
    let _daemon = f.daemon().await;
    let pending = f.cli_value(&["connect", "--request-id", &request]).await;
    assert_eq!(pending["continuation"]["can_admit"], false);
    assert_eq!(pending["goal_wait"]["notification_accepted"], false);
    // While evidence is absent, a duplicate send would be rejected by the host.
    // Even if the daemon reclaims the delivery it must only search native history.
    tokio::time::sleep(Duration::from_millis(1400)).await;
    assert_eq!(f.messages.lock().unwrap().len(), 1);
    std::fs::write(&path, history.to_string()).unwrap();
    tokio::time::timeout(Duration::from_secs(15), async {
        while f.state(&wait).await["notification_observed"] != true {
            tokio::time::sleep(Duration::from_millis(40)).await
        }
    })
    .await
    .unwrap();
    let state = f.state(&wait).await;
    assert_eq!(state["notification_accepted"], false);
    assert_eq!(state["final_delivery_receipt"]["turn_id"], turn.as_str());
    assert_eq!(
        state["diagnostics"]["delivery"]["status"],
        "notification_recorded"
    );
    assert_eq!(state["continuation"]["action"], "inspect_results");
    assert_eq!(f.messages.lock().unwrap().len(), 1);
    let next = f.cli_value(&["connect", "--request-id", &request]).await;
    assert_eq!(next["goal_wait"]["continuation"]["can_admit"], true);
    assert_eq!(next["consent"]["jobs_admitted"], 1);
    assert_one_launch(&f);
}

#[tokio::test]
async fn legacy_late_receipt_preserves_blocked_goal_cancelled_outbox_and_attempts() {
    let f = Fixture::new().await;
    let mut daemon = f.daemon().await;
    let (request, wait, delivery) = start_receipt_job(&f, "lose_ack").await;
    daemon.kill().unwrap();
    daemon.wait().unwrap();
    // Reproduce 0.1.29's already-persisted first timeout and subsequent rejection.
    let original = f.messages.lock().unwrap()[0].clone();
    let mut socket = tokio::net::UnixStream::connect(f.dir.path().join("desktop.sock"))
        .await
        .unwrap();
    ipc::write_frame(&mut socket, &json!({"id":1,"method":"tools/list"}))
        .await
        .unwrap();
    ipc::read_frame(&mut socket, 65536).await.unwrap();
    ipc::write_frame(&mut socket, &original).await.unwrap();
    assert_eq!(
        ipc::read_frame(&mut socket, 65536).await.unwrap()["error"]["code"],
        -32002
    );
    let pin = delivery.clone();
    f.store.call(move |db|{
        let tx=db.transaction()?;
        tx.execute("UPDATE delivery_attempts SET outcome='retry_wait',error='host delivery deadline exceeded (3s): deadline has elapsed' WHERE delivery_id=? AND attempt=1",[&pin])?;
        tx.execute("INSERT INTO delivery_attempts(delivery_id,attempt,started,ended,token,outcome,error) VALUES(?,2,?,?,'duplicate','retry_wait','Desktop rejected request (host error details suppressed)')",rusqlite::params![pin,now(),now()])?;
        tx.execute("UPDATE deliveries SET attempts=2,next_at=0 WHERE id=?",[pin])?;
        tx.commit()?;Ok(())
    }).await.unwrap();
    let path = f.controller.home.join("history.json");
    let mut history: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let turn = history.as_object().unwrap().keys().next().unwrap().clone();
    let output = history[&turn][0]["item"]["output"].as_str().unwrap();
    let (_, suffix) = output.split_once(" Delivery ").unwrap();
    history[&turn][0]["item"]["output"] = json!(format!(
        "{}\n{}",
        output.split_once(" Delivery ").unwrap().0,
        suffix.split_once('\n').unwrap().1
    ));
    std::fs::write(&path, history.to_string()).unwrap();
    let mut goal = f.controller.read().await.unwrap().unwrap();
    goal.status = "blocked".into();
    f.write_goal(&goal);
    let _daemon = f.daemon().await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while f.state(&wait).await["diagnostics"]["delivery"]["status"] != "cancelled" {
            tokio::time::sleep(Duration::from_millis(20)).await
        }
    })
    .await
    .unwrap();
    let args = [
        "goal-wait",
        &wait,
        "--reconcile-delivery",
        &delivery,
        "--turn-id",
        &turn,
        "--expected-revision",
        "6",
        "--full",
    ];
    let mut preview = args.to_vec();
    preview.push("--check-only");
    assert_eq!(
        f.cli_value(&preview).await["receipt_check"]["status"],
        "matched"
    );
    for _ in 0..2 {
        let receipt = f.cli_value(&args).await;
        assert_eq!(receipt["status"], "suppressed");
        assert_eq!(receipt["revision"], 6);
        assert_eq!(receipt["notification_accepted"], false);
        assert_eq!(receipt["notification_observed"], true);
        assert_eq!(receipt["diagnostics"]["delivery"]["status"], "cancelled");
        assert_eq!(receipt["final_delivery_receipt"]["request_id"], request);
        assert_eq!(
            receipt["audits"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|a| a["status"] == "delivery_observed")
                .count(),
            1
        );
    }
    let attempts = f.store.attempts(delivery, 0, 10).await.unwrap();
    assert_eq!(attempts["attempts"][0]["outcome"], "retry_wait");
    assert_eq!(attempts["attempts"][1]["outcome"], "retry_wait");
    assert!(
        attempts["attempts"][1]["error"]
            .as_str()
            .unwrap()
            .contains("rejected")
    );
    assert_eq!(
        f.cli_value(&["connect", "--request-id", &request]).await["status"],
        "goal_not_active"
    );
    goal.status = "active".into(); // Model an explicit change by the original host/user.
    f.write_goal(&goal);
    let next = f.cli_value(&["connect", "--request-id", &request]).await;
    assert_eq!(next["status"], "ready");
    assert_eq!(next["goal_wait"]["continuation"]["can_admit"], true);
    assert_eq!(next["consent"]["jobs_admitted"], 1);
    assert_one_launch(&f);
}

#[tokio::test]
async fn revocation_while_desktop_is_sending_keeps_ack_separate_from_future_authority() {
    use agent_job_relay::goal_consent::Decision;
    let f = Fixture::new().await;
    let _daemon = f.daemon().await;
    let held = f.acknowledgements.acquire().await.unwrap();
    let connected = f
        .cli_value(&[
            "connect",
            "--request-label",
            "revoke in flight",
            "--wait-goal",
        ])
        .await;
    let wait = connected["binding"]["goal_wait_id"].as_str().unwrap();
    let request = connected["consent"]["request_id"].as_str().unwrap();
    let session = connected["session_key"].as_str().unwrap();
    let mut spec = f.spec("single");
    spec.session = Some(session.into());
    spec.command = CommandSpec::Exec {
        program: "sh".into(),
        args: vec!["-c".into(), "echo launched >> launches".into()],
    };
    ipc::call(
        &f.store.config,
        Request::StartGoal {
            goal_wait_id: wait.into(),
            spec,
        },
    )
    .await
    .unwrap();
    f.pause_and_confirm(wait).await;
    tokio::time::timeout(Duration::from_secs(12), async {
        while f.messages.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(15)).await
        }
    })
    .await
    .unwrap();
    let consent = f
        .store
        .goal_consent_view(request.into(), session.into())
        .await
        .unwrap();
    f.store
        .decide_goal_consent(
            request.into(),
            session.into(),
            consent["revision"].as_i64().unwrap(),
            Decision::Revoke,
            "fixture user revoked",
        )
        .await
        .unwrap();
    let closed = f.state(wait).await;
    drop(held);
    tokio::time::timeout(Duration::from_secs(5), async {
        while f.state(wait).await["diagnostics"]["delivery"]["status"] != "accepted_by_host" {
            tokio::time::sleep(Duration::from_millis(15)).await
        }
    })
    .await
    .unwrap();
    let state = f.state(wait).await;
    assert_eq!(state["revision"], closed["revision"]);
    assert_eq!(state["status"], closed["status"]);
    assert_eq!(state["notification_accepted"], false);
    assert_eq!(state["notification_observed"], false);
    let next = f.cli_value(&["connect", "--request-id", request]).await;
    assert_eq!(next["consent"]["status"], "revoked");
    assert!(next.get("binding").is_none());
    assert_one_launch(&f);
}

#[tokio::test]
async fn restart_reclaims_the_interrupted_sender_by_observing_its_committed_message() {
    let f = Fixture::new().await;
    let mut daemon = f.daemon().await;
    let held = f.acknowledgements.acquire().await.unwrap();
    let (request, wait, delivery) = start_receipt_job(&f, "hold_ack").await;
    daemon.kill().unwrap();
    daemon.wait().unwrap();
    drop(held);
    // Advance only this isolated lease past its deadline. No attempt outcome
    // has been persisted at the point where the original daemon disappeared.
    let original = delivery.clone();
    f.store
        .call(move |db| {
            assert_eq!(
                db.execute(
                    "UPDATE deliveries SET lease_until=0 WHERE id=? AND status='leased'",
                    [original]
                )?,
                1
            );
            Ok(())
        })
        .await
        .unwrap();
    let _daemon = f.daemon().await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while f.state(&wait).await["notification_observed"] != true {
            tokio::time::sleep(Duration::from_millis(20)).await
        }
    })
    .await
    .unwrap();
    let attempts = f.store.attempts(delivery, 0, 10).await.unwrap();
    assert_eq!(attempts["attempts"][0]["outcome"], "lease_expired");
    assert_eq!(attempts["attempts"][1]["outcome"], "delivery_observed");
    assert_eq!(
        f.cli_value(&["connect", "--request-id", &request]).await["status"],
        "ready"
    );
    assert_eq!(f.messages.lock().unwrap().len(), 1);
    assert_one_launch(&f);
}
