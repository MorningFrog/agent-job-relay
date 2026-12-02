//! Real Goal handoff and native runner, with only the host/clock boundary simulated.
use super::*;

async fn set_deadline_now(f: &Fixture, wait: &str) {
    let key = wait.to_string();
    f.store
        .call(move |db| {
            db.execute(
                "UPDATE goal_waits SET expires=?, next_at=0 WHERE id=?",
                rusqlite::params![now(), key],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn on_time_confirmation_can_finish_its_host_read_across_the_deadline() {
    let f = Fixture::new().await;
    let wait = f.prepare().await;
    let job = f.admit(&wait, "near-deadline").await;
    f.native_pause();
    std::fs::write(f.controller.home.join("mode"), "hold_first_read").unwrap();
    let store = f.store.clone();
    let target = wait.clone();
    let confirm = tokio::spawn(async move { store.confirm_goal_pause(target, Some(2)).await });
    tokio::time::timeout(Duration::from_secs(3), async {
        while !f.controller.home.join("blocked").exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    // Advance the deadline while the originating confirmation is already
    // verifying the host snapshot. The worker must not cancel the outbox.
    set_deadline_now(&f, &wait).await;
    goal_wait::progress(&f.store, &wait).await.unwrap();
    assert_eq!(f.state(&wait).await["status"], "sealed");
    std::fs::write(f.controller.home.join("release"), "").unwrap();
    let state = confirm.await.unwrap().unwrap();
    assert_eq!(state["status"], "waiting");
    assert_eq!(state["revision"], 3);
    assert_eq!(state["jobs"][0]["run_id"], job["job"]["run_id"]);
    assert!(f.mutations().is_empty());
}

async fn wait_for(f: &Fixture, wait: &str, flag: &str) {
    tokio::time::timeout(Duration::from_secs(20), async {
        while f.state(wait).await[flag] != true {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

async fn finish_job(f: &Fixture, job_id: &str) {
    std::fs::write(f.dir.path().join("finish"), "").unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while f.store.status(job_id.into()).await.unwrap().status != JobState::Completed {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

// A disconnected 0.1.29 profile has no v16 message tables or daemon.
// A recovery preview must work without opening it for migration.
async fn preview_legacy_copy(f: &Fixture, preview: &[&str], expected: &Value) {
    let legacy = Config::new(Some(f.dir.path().join("legacy"))).unwrap();
    std::fs::create_dir(&legacy.root).unwrap();
    let path = legacy.root.join("relay.sqlite3");
    let copy = path.to_str().unwrap().to_owned();
    f.store
        .call(move |db| {
            db.execute("VACUUM INTO ?", [copy])?;
            Ok(())
        })
        .await
        .unwrap();
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch("DROP TABLE codex_messages; ALTER TABLE codex_resume_tasks DROP COLUMN previous_turn_id; PRAGMA user_version=15;").unwrap();
    let result = tokio::process::Command::new(env!("CARGO_BIN_EXE_agent-job-relay"))
        .arg("--state-dir")
        .arg(&legacy.root)
        .args(preview)
        .output()
        .await
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let checked: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(&checked["late_pause"], expected);
    assert_eq!(
        db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        15
    );
    assert!(!legacy.socket().exists());
}

#[tokio::test]
async fn late_native_confirmation_recovers_running_and_finished_original_runs_once() {
    for scenario in [
        "running",
        "finished",
        "finished_before_deadline",
        "keep_paused",
        "revoked",
        "later_pause",
    ] {
        let finished = matches!(scenario, "finished" | "finished_before_deadline");
        let f = Fixture::new().await;
        let mut daemon = f.daemon().await;
        let conn = f
            .cli_value(&[
                "connect",
                "--request-label",
                "late native pause",
                "--wait-goal",
            ])
            .await;
        let wait = conn["binding"]["goal_wait_id"].as_str().unwrap();
        let mut spec = f.spec("one-only");
        spec.session = Some(conn["session_key"].as_str().unwrap().into());
        spec.command = CommandSpec::Exec {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                "echo run >> launches; while [ ! -f finish ]; do sleep .05; done".into(),
            ],
        };
        spec.timeout_seconds = Some(60);
        let submit = Request::StartGoal {
            spec: spec.clone(),
            goal_wait_id: wait.into(),
        };
        let job = ipc::call(&f.store.config, submit).await.unwrap();
        let id = job["job"]["job_id"].as_str().unwrap();
        let run = job["job"]["run_id"].clone();
        tokio::time::timeout(Duration::from_secs(10), async {
            while !f.dir.path().join("launches").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        if scenario == "finished_before_deadline" {
            finish_job(&f, id).await;
        }
        set_deadline_now(&f, wait).await;
        if scenario != "finished_before_deadline" {
            goal_wait::progress(&f.store, wait).await.unwrap();
        }
        let mut paused = f.goal.clone();
        paused.status = "paused".into();
        paused.updated_at = now() / 1000;
        f.write_goal(&paused);
        let expired = f
            .cli_value(&[
                "goal-wait",
                wait,
                "--confirm-paused",
                "--expected-revision",
                "2",
            ])
            .await;
        assert_eq!(expired["status"], "attention");
        assert_eq!(expired["late_pause"]["sealed_revision"], 2);
        let turn = agent_job_relay::core::id();
        let entry = json!({"turnId":turn,"startedAtMs":now(),"completedAtMs":now(),"item":{
            "type":"mcpToolCall","id":"native-confirm","server":"agent-job-relay","tool":"job_goal_wait",
            "arguments":{"confirm_paused":true,"expected_revision":2,"goal_wait_id":wait},"status":"failed"}});
        let history = f.controller.home.join("history.json");
        let base = [
            "goal-wait",
            wait,
            "--recover-paused",
            "--turn-id",
            &turn,
            "--expected-revision",
            "3",
        ];
        let mut preview = base.to_vec();
        preview.push("--check-only");
        std::fs::write(&history,serde_json::to_vec(&json!({(turn.as_str()):[{"turnId":turn,"item":{"type":"userMessage","text":entry.to_string()}}]})).unwrap()).unwrap();
        assert!(
            !f.cli()
                .args(&preview)
                .output()
                .await
                .unwrap()
                .status
                .success()
        );
        std::fs::write(
            &history,
            serde_json::to_vec(&json!({(turn.as_str()):[entry,{"turnId":turn,"startedAtMs":1,"item":{"type":"agentMessage"}}]})).unwrap(),
        )
        .unwrap();
        let checked = f.cli_value(&preview).await;
        if scenario == "finished_before_deadline" {
            preview_legacy_copy(&f, &preview, &checked["late_pause"]).await;
            for reconnect in [
                vec!["connect"],
                vec![
                    "connect",
                    "--request-id",
                    conn["consent"]["request_id"].as_str().unwrap(),
                ],
            ] {
                let pending = f.cli_value(&reconnect).await;
                assert_eq!(pending["goal_wait"]["goal_wait_id"], wait);
                assert_eq!(pending["continuation"]["can_admit"], false);
                assert!(pending["binding"].is_null());
            }
        }
        let proof = checked["late_pause"]["proof"].as_str().unwrap();
        let mut apply = base.to_vec();
        apply.extend(["--pause-proof", proof]);
        assert!(
            !f.cli()
                .args(&apply)
                .env("CODEX_THREAD_ID", agent_job_relay::core::id())
                .output()
                .await
                .unwrap()
                .status
                .success()
        );
        assert_eq!(checked["late_pause"]["status"], "verified");
        assert_eq!(f.state(wait).await["status"], "attention");
        assert!(f.mutations().is_empty());
        if matches!(scenario, "keep_paused" | "revoked" | "later_pause") {
            match scenario {
                "keep_paused" => {
                    f.store.goal_wait(wait.into(), true, Some(3)).await.unwrap();
                }
                "revoked" => {
                    let request = conn["consent"]["request_id"].as_str().unwrap().to_owned();
                    let session = conn["session_key"].as_str().unwrap().to_owned();
                    let current = f
                        .store
                        .goal_consent_record(request.clone(), session.clone())
                        .await
                        .unwrap();
                    f.store
                        .decide_goal_consent(
                            request,
                            session,
                            current.revision,
                            agent_job_relay::goal_consent::Decision::Revoke,
                            "fixture user",
                        )
                        .await
                        .unwrap();
                }
                _ => {
                    paused.updated_at += 10;
                    f.write_goal(&paused);
                }
            }
            assert!(
                !f.cli()
                    .args(&apply)
                    .output()
                    .await
                    .unwrap()
                    .status
                    .success()
            );
            finish_job(&f, id).await;
            goal_wait::progress(&f.store, wait).await.unwrap();
            assert!(f.mutations().is_empty());
            assert!(f.messages.lock().unwrap().is_empty());
            assert_eq!(
                std::fs::read_to_string(f.dir.path().join("launches")).unwrap(),
                "run\n"
            );
            continue;
        }
        if scenario == "finished" {
            finish_job(&f, id).await;
        }
        let old = f.store.deliveries(Some(id.into()), 0, 10).await.unwrap();
        let (one, two) = tokio::join!(f.cli_value(&apply), f.cli_value(&apply));
        assert_eq!(one["late_pause"], two["late_pause"]);
        let recovered = if one["status"] == "waiting" { one } else { two };
        assert_eq!(recovered["status"], "waiting");
        assert_eq!(recovered["late_pause"]["status"], "recovered");
        assert_eq!(recovered["jobs"][0]["run_id"], run);
        if finished {
            assert_eq!(
                recovered["late_pause"]["rearmed_delivery_ids"][0],
                old["deliveries"][0]["id"]
            );
        } else {
            assert_eq!(recovered["late_pause"]["rearmed_delivery_ids"], json!([]));
            assert_eq!(
                f.store.status(id.into()).await.unwrap().status,
                JobState::Running
            );
            std::fs::write(f.dir.path().join("finish"), "").unwrap();
        }
        wait_for(&f, wait, "notification_accepted").await;
        ipc::call(&f.store.config, Request::Shutdown).await.unwrap();
        daemon.wait().unwrap();
        let _restarted = f.daemon().await;
        assert_eq!(
            f.cli_value(&apply).await["late_pause"],
            recovered["late_pause"]
        );
        let duplicate = ipc::call(
            &f.store.config,
            Request::StartGoal {
                spec,
                goal_wait_id: wait.into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(duplicate["job"]["run_id"], run);
        assert_eq!(
            std::fs::read_to_string(f.dir.path().join("launches")).unwrap(),
            "run\n"
        );
        assert_eq!(f.mutations().len(), 1);
        assert_eq!(f.messages.lock().unwrap().len(), 1);
    }
}
