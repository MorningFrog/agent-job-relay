mod common;
use agent_job_relay::{
    config::Config,
    core::*,
    ipc::{self, Request},
    monitor::{Mutation, RuleSpec},
    session::{Adapter, Registration},
    storage::Store,
};
use serde_json::{Value, json};

async fn fixture() -> (tempfile::TempDir, Store, StartSpec) {
    agent_job_relay::platform::initialize();
    let dir = tempfile::tempdir_in(common::root()).unwrap();
    let config = Config::new(Some(dir.path().join("state"))).unwrap();
    config.prepare().unwrap();
    let store = Store::new(config);
    store.init().await.unwrap();
    let spec = StartSpec {
        background_server: false,
        after: vec![],
        after_join: Default::default(),
        notify_terminal: true,
        title: None,
        command: CommandSpec::Exec {
            program: "must-never-execute".into(),
            args: vec![],
        },
        cwd: dir.path().into(),
        env: Default::default(),
        timeout_seconds: None,
        queue_timeout_seconds: None,
        session: None,
        idempotency_key: Some("receipt".into()),
        monitor_rules: vec![],
    };
    (dir, store, spec)
}
fn registration(name: &str) -> Registration {
    Registration {
        agent_kind: "test".into(),
        session_id: name.into(),
        instance_id: name.into(),
        host_id: "fixture".into(),
        adapter: Adapter::Inbox,
        endpoint: None,
        caller_thread_id: None,
        lease_seconds: 3600,
        experimental: false,
        renew_on_delivery: false,
    }
}
async fn submit(store: &Store, spec: &StartSpec) -> Value {
    ipc::dispatch(store, Request::Start { spec: spec.clone() })
        .await
        .unwrap()
}
async fn inspect(store: &Store, id: &str) -> Value {
    store.inspect(Some(id.into()), None, 20).await.unwrap()
}

async fn record_sample(store: &Store, id: &str, sample: Value) {
    let id = id.to_owned();
    store.call(move |db| {
        db.execute("INSERT INTO runtime_observations(job_id,data) VALUES(?,?) ON CONFLICT(job_id) DO UPDATE SET data=excluded.data",
            rusqlite::params![id, sample.to_string()])?;
        Ok(())
    }).await.unwrap();
}

fn quiet_sample(at: i64, elapsed: u64) -> Value {
    json!({"sampled_at":at,"elapsed_seconds":elapsed,
        "stdout":{"total_bytes":0,"last_output_at":null},
        "stderr":{"total_bytes":116,"last_output_at":at-(elapsed as i64)*1000}})
}

#[tokio::test]
async fn long_run_visibility_surfaces_output_and_notification_gaps_without_mutation() {
    let (_dir, store, mut spec) = fixture().await;
    spec.session = Some(
        store
            .register(registration("visibility"))
            .await
            .unwrap()
            .key,
    );
    let initial = submit(&store, &spec).await;
    let id = initial["job"]["job_id"].as_str().unwrap();
    assert_eq!(
        initial["feedback"]["visibility"]["status"],
        "awaiting_sample"
    );
    record_sample(&store, id, quiet_sample(now(), 599)).await;
    let short = inspect(&store, id).await;
    assert_eq!(short["feedback"]["visibility"]["status"], "observed");
    assert_eq!(short["feedback"]["visibility"]["advisories"], json!([]));

    record_sample(&store, id, quiet_sample(now(), 600)).await;
    let quiet = inspect(&store, id).await;
    let visibility = &quiet["feedback"]["visibility"];
    assert_eq!(visibility["status"], "quiet");
    assert_eq!(visibility["output_bytes"], 116);
    assert_eq!(visibility["output_idle_seconds"], 600);
    assert_eq!(visibility["advisories"][0]["code"], "quiet_output");
    assert_eq!(
        visibility["advisories"][1]["code"],
        "no_mid_run_notification"
    );
    let compact = agent_job_relay::output::compact("inspect", quiet.clone());
    assert_eq!(compact["feedback"]["visibility"], *visibility);
    let retry = submit(&store, &spec).await;
    assert_eq!(retry["job"], initial["job"]);
    assert_eq!(retry["feedback"]["visibility"], *visibility);
    assert_eq!(
        store.monitor(id.into(), None).await.unwrap()["rules"],
        json!([])
    );
    assert_eq!(quiet["deliveries"]["deliveries"], json!([]));
    assert!(store.events(id.into(), 0, 20).await.unwrap().is_empty());

    // Output and chat feedback are independent: fresh output clears only the
    // quiet advisory; selecting a rule clears only the notification advisory.
    let mut active = quiet_sample(now(), 601);
    active["stdout"] = json!({"total_bytes":17,"last_output_at":active["sampled_at"]});
    record_sample(&store, id, active).await;
    let active = inspect(&store, id).await;
    assert_eq!(active["feedback"]["visibility"]["status"], "observed");
    assert_eq!(active["feedback"]["visibility"]["output_idle_seconds"], 0);
    assert_eq!(
        active["feedback"]["visibility"]["advisories"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        active["feedback"]["visibility"]["advisories"][0]["code"],
        "no_mid_run_notification"
    );
    store
        .monitor(
            id.into(),
            Some(Mutation::Add {
                rule: serde_json::from_value(json!({
                    "condition":{"kind":"elapsed","seconds":1800},"notify_agent":true
                }))
                .unwrap(),
            }),
        )
        .await
        .unwrap();
    record_sample(&store, id, quiet_sample(now(), 602)).await;
    let selected = inspect(&store, id).await;
    assert_eq!(
        selected["feedback"]["visibility"]["advisories"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        selected["feedback"]["visibility"]["advisories"][0]["code"],
        "quiet_output"
    );
    assert_eq!(selected["feedback"]["status"], "inbox_only");
    assert_eq!(selected["feedback"]["rules"][0]["application"], "pending");
    assert_eq!(selected["feedback"]["can_confirm_resume"], false);
    store
        .finish(id.into(), "completed", Some(0), None, "fixture".into())
        .await
        .unwrap();
    let terminal = inspect(&store, id).await;
    assert_eq!(terminal["feedback"]["visibility"]["status"], "terminal");
    assert_eq!(terminal["feedback"]["visibility"]["advisories"], json!([]));
}

#[tokio::test]
async fn visibility_does_not_invent_silence_from_stale_incomplete_or_external_evidence() {
    let (_dir, store, spec) = fixture().await;
    let initial = submit(&store, &spec).await;
    let id = initial["job"]["job_id"].as_str().unwrap();
    for at in [now() - 6000, now() + 60000] {
        record_sample(&store, id, quiet_sample(at, 3600)).await;
        let stale = inspect(&store, id).await;
        assert_eq!(stale["feedback"]["visibility"]["status"], "stale");
        assert_eq!(stale["feedback"]["visibility"]["output_idle_seconds"], 3600);
        assert_eq!(stale["feedback"]["visibility"]["advisories"], json!([]));
    }
    for sample in [
        json!({"sampled_at":now()}),
        json!({"sampled_at":now(),"elapsed_seconds":1,"stdout":{"total_bytes":1},"stderr":{"total_bytes":0}}),
        json!({"sampled_at":now(),"elapsed_seconds":1,"stdout":{"total_bytes":1,"last_output_at":now()+60000},"stderr":{"total_bytes":0}}),
    ] {
        record_sample(&store, id, sample).await;
        let unknown = inspect(&store, id).await;
        assert_eq!(unknown["feedback"]["visibility"]["status"], "unavailable");
        assert_eq!(unknown["feedback"]["visibility"]["advisories"], json!([]));
    }
    let at = now();
    record_sample(
        &store,
        id,
        json!({"sampled_at":at,"elapsed_seconds":600,
        "stdout":{"total_bytes":0},"stderr":{"total_bytes":0}}),
    )
    .await;
    let empty = inspect(&store, id).await;
    assert_eq!(empty["feedback"]["visibility"]["status"], "quiet");
    assert_eq!(empty["feedback"]["visibility"]["output_idle_seconds"], 600);

    let mut external = spec;
    external.idempotency_key = Some("external".into());
    external.command = serde_json::from_value(json!({"kind":"github_actions",
        "workflow":{"repository":"owner/repo","run_id":1,"attempt":1}}))
    .unwrap();
    let external = submit(&store, &external).await;
    let external_id = external["job"]["job_id"].as_str().unwrap();
    record_sample(&store, external_id, quiet_sample(now(), 3600)).await;
    let external = inspect(&store, external_id).await;
    assert_eq!(external["feedback"]["visibility"]["status"], "external");
    assert_eq!(external["feedback"]["visibility"]["advisories"], json!([]));
}

#[tokio::test]
async fn receipts_follow_persisted_rule_changes_and_do_not_replay_on_diagnostic_failure() {
    let (_dir, store, spec) = fixture().await;
    let initial = submit(&store, &spec).await;
    let id = initial["job"]["job_id"].as_str().unwrap();
    assert_eq!(initial["feedback"]["status"], "not_configured");
    let rule: RuleSpec = serde_json::from_value(json!({
        "condition":{"kind":"contains","text":"CHECKPOINT"},"action":"alert"
    }))
    .unwrap();
    store
        .monitor(id.into(), Some(Mutation::Add { rule }))
        .await
        .unwrap();
    let detail = inspect(&store, id).await;
    assert_eq!(detail["feedback"]["status"], "local_only");
    assert_eq!(detail["feedback"]["rules"][0]["application"], "pending");
    let rule_id = detail["feedback"]["rules"][0]["rule_id"].as_str().unwrap();
    // A lost-response retry must describe the current persisted rules, rather
    // than the original empty StartSpec, without creating another job/run.
    let retry = submit(&store, &spec).await;
    assert_eq!(initial["job"], retry["job"]);
    assert_eq!(retry["feedback"], detail["feedback"]);
    let compact = agent_job_relay::output::compact("start", retry);
    assert_eq!(compact["accepted"], true);
    assert_eq!(compact["job"]["job_id"], id);
    assert_eq!(compact["continuation"]["action"], "share_inspection");
    assert_eq!(compact["wake"]["mode"], "unavailable");
    assert_eq!(compact["feedback"]["rules"][0]["rule_id"], rule_id);
    assert_eq!(compact["feedback"]["rules"][0]["application"], "pending");
    assert_eq!(compact["feedback"]["rules"][0]["revision"], 1);
    store
        .monitor(
            id.into(),
            Some(Mutation::Enable {
                rule_id: rule_id.into(),
                enabled: false,
                expected_revision: 1,
            }),
        )
        .await
        .unwrap();
    let disabled = inspect(&store, id).await;
    assert_eq!(disabled["feedback"]["status"], "not_configured");
    assert_eq!(disabled["feedback"]["rules"][0]["application"], "disabled");
    assert_eq!(disabled["feedback"]["rules"][0]["revision"], 2);
    let job_id = id.to_owned();
    store
        .call(move |db| {
            db.execute(
                "INSERT INTO runtime_observations(job_id,data) VALUES(?,'broken-json')",
                [&job_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let degraded = submit(&store, &spec).await;
    assert_eq!(degraded["job"], initial["job"]);
    assert_eq!(degraded["feedback"]["status"], "unknown");
    assert_eq!(store.list(0, 20).await.unwrap().len(), 1);
    assert!(store.events(id.into(), 0, 20).await.unwrap().is_empty());
}

#[tokio::test]
async fn inbox_configuration_and_progress_samples_do_not_claim_agent_execution() {
    let (_dir, store, mut spec) = fixture().await;
    let session = store.register(registration("inbox")).await.unwrap();
    spec.session = Some(session.key);
    spec.monitor_rules = vec![serde_json::from_value(json!({
        "condition":{"kind":"progress","source":"train","trigger":{"kind":"stage"},"cooldown_seconds":60},
        "notify_agent":true
    })).unwrap()];
    let receipt = submit(&store, &spec).await;
    let id = receipt["job"]["job_id"].as_str().unwrap();
    assert_eq!(receipt["feedback"]["status"], "inbox_only");
    assert_eq!(receipt["feedback"]["rules"][0]["sample_observed"], false);
    assert_eq!(receipt["feedback"]["can_confirm_resume"], false);
    let job_id = id.to_owned();
    store
        .call(move |db| {
            db.execute(
                "UPDATE monitor_rules SET applied_revision=revision WHERE job_id=?",
                [&job_id],
            )?;
            db.execute(
                "INSERT INTO runtime_observations(job_id,data) VALUES(?,?)",
                rusqlite::params![
                    job_id,
                    json!({"progress":{"sources":{"train":{"seq":1,"stage":"checkpoint"}}}})
                        .to_string()
                ],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let sampled = inspect(&store, id).await;
    assert_eq!(sampled["feedback"]["rules"][0]["application"], "applied");
    assert_eq!(sampled["feedback"]["rules"][0]["sample_observed"], true);
    assert_eq!(sampled["feedback"]["status"], "inbox_only");
    assert!(
        sampled["deliveries"]["deliveries"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let job_id = id.to_owned();
    store
        .call(move |db| {
            db.execute(
                "UPDATE runtime_observations SET data=? WHERE job_id=?",
                rusqlite::params![
                    json!({"progress":{"alerts":128,"sources":{"train":{"seq":128}}}}).to_string(),
                    job_id
                ],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(inspect(&store, id).await["feedback"]["status"], "exhausted");
    store
        .finish(id.into(), "completed", Some(0), None, "fixture".into())
        .await
        .unwrap();
    let terminal = submit(&store, &spec).await;
    assert_eq!(terminal["feedback"]["status"], "terminal");
    assert_eq!(terminal["feedback"]["rules"][0]["can_trigger_again"], false);
    assert!(
        terminal["feedback"]["targets"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn host_feedback_follows_recorded_rebinds_lease_state_and_one_shot_exhaustion() {
    let (dir, store, mut spec) = fixture().await;
    let original = store.register(registration("original")).await.unwrap();
    spec.session = Some(original.key.clone());
    spec.monitor_rules = vec![
        serde_json::from_value(json!({
            "condition":{"kind":"contains","text":"CHECKPOINT"},"notify_agent":true
        }))
        .unwrap(),
    ];
    let initial = submit(&store, &spec).await;
    let id = initial["job"]["job_id"].as_str().unwrap();
    let old_target = initial["feedback"]["targets"][0]["target_id"]
        .as_str()
        .unwrap();
    let endpoint = dir.path().join("host.sock");
    let listener = std::os::unix::net::UnixListener::bind(&endpoint).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut host = registration("host");
    host.adapter = Adapter::DesktopExperimental;
    host.endpoint = Some(endpoint);
    host.caller_thread_id = Some("host".into());
    host.experimental = true;
    host.renew_on_delivery = true;
    let bound = store.register(host).await.unwrap();
    store
        .rebind(old_target.into(), bound.key.clone())
        .await
        .unwrap();
    store.invalidate(original.key).await.unwrap();
    let rebound = submit(&store, &spec).await;
    assert_eq!(rebound["job"], initial["job"]);
    assert_eq!(rebound["feedback"]["status"], "configured");
    assert_eq!(rebound["feedback"]["targets"][0]["session_key"], bound.key);
    let compact = agent_job_relay::output::compact("start", rebound);
    assert_eq!(compact["wake"]["can_confirm_resume"], false);
    assert_eq!(compact["wake"]["mode"], "host");
    assert_eq!(compact["wake"]["session_key"], bound.key);
    assert_eq!(compact["feedback"]["notifying_rules"], 1);
    assert_eq!(compact["continuation"]["action"], "yield_for_notification");
    // Inspection never probes or mutates the host as a side effect.
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let key = bound.key.clone();
    store
        .call(move |db| {
            db.execute(
                "UPDATE sessions SET expires=? WHERE key=?",
                rusqlite::params![now() - 1, key],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        inspect(&store, id).await["feedback"]["status"],
        "binding_unavailable"
    );
    let expired = agent_job_relay::output::compact("start", submit(&store, &spec).await);
    assert_eq!(expired["wake"]["mode"], "host");
    assert_eq!(expired["wake"]["target_status"], "renewal_required");
    assert_eq!(expired["continuation"]["action"], "yield_for_notification");
    store.invalidate(bound.key).await.unwrap();
    assert_eq!(
        inspect(&store, id).await["feedback"]["targets"][0]["status"],
        "invalidated"
    );
    let job_id = id.to_owned();
    store
        .call(move |db| {
            db.execute(
                "UPDATE monitor_rules SET triggered_revision=revision WHERE job_id=?",
                [job_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let exhausted = inspect(&store, id).await;
    assert_eq!(exhausted["feedback"]["status"], "exhausted");
    let job_id = id.to_owned();
    store
        .call(move |db| {
            db.execute(
                "UPDATE monitor_rules SET triggered_revision=0 WHERE job_id=?",
                [&job_id],
            )?;
            db.execute("UPDATE targets SET active=0 WHERE job_id=?", [&job_id])?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(inspect(&store, id).await["feedback"]["status"], "unbound");
    assert_eq!(
        exhausted["feedback"]["rules"][0]["can_trigger_again"],
        false
    );
}

#[tokio::test]
async fn notification_diagnostics_preserve_delivery_identity_and_archive_equivalence() {
    use agent_job_relay::delivery::{DeliveryError, FailureKind};
    let (_dir, store, mut spec) = fixture().await;
    spec.session = Some(
        store
            .register(registration("notifications"))
            .await
            .unwrap()
            .key,
    );
    let job = store.start(spec).await.unwrap();
    store
        .finish(
            job.job_id.clone(),
            "completed",
            Some(0),
            None,
            "done".into(),
        )
        .await
        .unwrap();
    let initial = inspect(&store, &job.job_id).await;
    assert_eq!(initial["notifications"]["status"], "pending");
    assert_eq!(
        initial["notifications"]["recovery"]["plan"]["action"],
        "wait_delivery"
    );
    let claim = store.claim().await.unwrap().unwrap();
    let delivery = claim.delivery.id.clone();
    store
        .complete_claim(
            claim,
            Err(DeliveryError(FailureKind::RebindRequired, "host instance changed").into()),
        )
        .await
        .unwrap();
    let failed = inspect(&store, &job.job_id).await;
    assert_eq!(
        failed["notifications"]["latest_problem"]["delivery_id"],
        delivery
    );
    assert_eq!(
        failed["notifications"]["latest_problem"]["failure_kind"],
        "rebind_required"
    );
    assert_eq!(
        failed["notifications"]["recovery"]["plan"]["action"],
        "recover_binding"
    );
    assert_eq!(
        failed["notifications"]["recovery"]["plan"]["run_id"],
        job.run_id
    );
    assert_eq!(
        failed["notifications"]["recovery"]["desktop_preview"]["args"][1],
        store.config.root.to_string_lossy().as_ref()
    );
    assert_eq!(
        failed["notifications"]["recovery"]["plan"]["automatic_mutation"],
        false
    );
    store.retry_delivery(delivery.clone()).await.unwrap();
    let claim = store.claim().await.unwrap().unwrap();
    store
        .complete_claim(claim, Ok("accepted_by_host"))
        .await
        .unwrap();
    let hot = inspect(&store, &job.job_id).await;
    assert_eq!(hot["notifications"]["status"], "accepted_by_host");
    assert_eq!(hot["notifications"]["agent_execution"], "unconfirmed");
    assert_eq!(
        hot["notifications"]["recovery"]["plan"]["action"],
        "inspect_results"
    );
    store
        .data_policy(
            Some(agent_job_relay::maintenance::Policy {
                archive_after_days: 0,
                ..Default::default()
            }),
            true,
        )
        .await
        .unwrap();
    store.maintain(true).await.unwrap();
    let cold = inspect(&store, &job.job_id).await;
    assert_eq!(hot["notifications"], cold["notifications"]);
    assert_eq!(cold["job"]["run_id"], job.run_id);
    assert_eq!(
        store.attempts(delivery, 0, 20).await.unwrap()["attempts"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn compact_inspection_bounds_output_and_keeps_result_and_control_identity() {
    let full = json!({"job":{"job_id":"job","run_id":"run","status":"failed","exit_code":1,"run":{"started_at":1,"ended_at":2}},
        "observation":{"stdout":{"text":"训练🙂".repeat(20000),"total_bytes":160000},"stderr":{"text":"x".repeat(65536)}},
        "events":[{"seq":9,"run_id":"run","kind":"failed","event_id":"terminal","payload":{"detail":"x".repeat(65536),
            "progress":{"sources":{"train":{"stage":"checkpoint","step":9,"total":10}}}}},
            {"seq":8,"run_id":"run","kind":"monitor_alert","payload":"x".repeat(65536)}],
        "rules":[{"private":"large"}],"goal_wait":{"goal_wait_id":"wait","revision":7,"status":"sealed","host_pause_required":true,"controller":"private"},
        "notifications":{"status":"retry_wait","agent_execution":"unconfirmed"},"deliveries":{"next_cursor":12}});
    let compact = agent_job_relay::output::compact("inspect", full.clone());
    assert!(serde_json::to_vec(&compact).unwrap().len() < 16000);
    assert!(compact["output"]["stdout"]["text"].as_str().unwrap().len() <= 2048);
    assert_eq!(compact["job"]["run_id"], "run");
    assert_eq!(compact["job"]["exit_code"], 1);
    assert_eq!(compact["events_after"], 9);
    assert_eq!(compact["recent_events_after"], 7);
    assert_eq!(compact["terminal_event"]["event_id"], "terminal");
    assert_eq!(
        compact["progress"]["sources"]["train"]["stage"],
        "checkpoint"
    );
    assert!(compact["recent_events"][0].get("payload_excerpt").is_none());
    assert_eq!(compact["job"]["run"]["ended_at"], 2);
    assert!(
        compact["recent_events"][1]["payload_excerpt"]
            .as_str()
            .unwrap()
            .len()
            <= 768
    );
    assert_eq!(compact["deliveries_after"], 12);
    assert_eq!(compact["goal_wait"]["revision"], 7);
    assert!(compact["goal_wait"].get("controller").is_none());
    assert!(compact.get("rules").is_none());
    assert!(
        full["observation"]["stdout"]["text"]
            .as_str()
            .unwrap()
            .len()
            > 65536
    );
}

#[test]
fn compact_inspect_omits_output_on_completed_active_and_skipped_and_supports_opt_in_and_compact_logs()
 {
    use agent_job_relay::output;
    let make = |status: &str, exit_code: Option<i32>, chain_state: Option<&str>| {
        let mut job = json!({
            "job_id": "job-1",
            "run_id": "run-1",
            "status": status,
            "run": {"started_at": 1000, "ended_at": 4000, "attempt": 1}
        });
        if let Some(code) = exit_code {
            job["exit_code"] = json!(code);
        }
        if let Some(state) = chain_state {
            job["deps"] = json!({
                "state": state,
                "edges": [{"after_job_id": "up-1", "after_run_id": "up-run", "on": "completed", "state": "mismatched"}],
                "root_cause": {"job_id": "up-1", "run_id": "up-run", "status": "failed", "exit_code": 2}
            });
        }
        json!({
            "job": job,
            "sampled_at": 5000,
            "observation": {
                "stdout": {"text": "S".repeat(4000), "total_bytes": 4000, "retained_from": 0, "last_output_at": 3000},
                "stderr": {"text": "", "total_bytes": 0, "retained_from": 0, "last_output_at": null},
                "external": {}
            },
            "stop": null,
            "goal_wait": {},
            "events": [],
            "notifications": {"status": "none"},
            "feedback": {"status": "none"},
            "deliveries": {"next_cursor": 0}
        })
    };

    // Completed (exit 0), active, and skipped jobs omit raw output by default and trim empty fields.
    for (status, exit_code, chain_state, expected_hint) in [
        ("completed", Some(0), None, "Exit status is sufficient"),
        ("running", None, None, "Avoid polling"),
        ("cancelled", None, Some("skipped"), "deps.root_cause"),
    ] {
        let compact = output::compact("inspect", make(status, exit_code, chain_state));
        assert!(compact["output"]["stdout"].get("text").is_none());
        assert_eq!(compact["output"]["stdout"]["omitted"], true);
        assert_eq!(compact["output"]["stdout"]["total_bytes"], 4000);
        assert!(compact["output"]["stderr"].get("text").is_none());
        assert!(compact["output"]["stderr"].get("omitted").is_none());
        assert!(compact.get("goal_wait").is_none());
        assert!(compact.get("stop").is_none());
        assert!(compact.get("external").is_none());
        assert!(
            compact["next_step"]
                .as_str()
                .unwrap()
                .contains(expected_hint)
        );
    }

    // Failed jobs return a bounded 1024-byte tail on non-empty streams only.
    let failed = make("failed", Some(1), None);
    let compact_failed = output::compact("inspect", failed.clone());
    assert_eq!(
        compact_failed["output"]["stdout"]["text"]
            .as_str()
            .unwrap()
            .len(),
        1024
    );
    assert_eq!(
        compact_failed["output"]["stdout"]["excerpt_truncated"],
        true
    );
    assert!(compact_failed["output"]["stderr"].get("text").is_none());

    // Explicit include_output overrides the status-based default in both directions.
    let opted_in = output::compact_inspect(make("completed", Some(0), None), Some(true));
    assert_eq!(
        opted_in["output"]["stdout"]["text"].as_str().unwrap().len(),
        2048
    );
    assert_eq!(opted_in["output"]["stdout"]["excerpt_truncated"], true);
    let opted_out = output::compact_inspect(failed, Some(false));
    assert!(opted_out["output"]["stdout"].get("text").is_none());
    assert_eq!(opted_out["output"]["stdout"]["omitted"], true);

    // Compact logs drops constant metadata when there are no gaps/skips and preserves them when present.
    let plain = output::compact(
        "logs",
        json!({
            "text": "ok\n",
            "bytes": 3,
            "cursor": 10,
            "next_cursor": 13,
            "retained_end": 13,
            "retained_ranges": [{"from": 0, "to": 13}],
            "gaps": [],
            "skipped": null,
            "untrusted": true,
            "encoding": "utf8_lossy",
            "cap_bytes": 16777216,
            "recent_cap_bytes": 4194304
        }),
    );
    assert_eq!(plain["text"], "ok\n");
    assert!(plain.get("cap_bytes").is_none());
    assert!(plain.get("recent_cap_bytes").is_none());
    assert!(plain.get("encoding").is_none());
    assert!(plain.get("gaps").is_none());
    assert!(plain.get("retained_ranges").is_none());
    assert!(plain.get("skipped").is_none());

    let gapped = output::compact(
        "logs",
        json!({
            "text": "tail",
            "bytes": 4,
            "cursor": 200,
            "next_cursor": 204,
            "retained_end": 204,
            "retained_ranges": [{"from": 0, "to": 100}, {"from": 200, "to": 204}],
            "gaps": [{"from": 100, "to": 200}],
            "skipped": {"from": 100, "to": 200},
            "untrusted": true,
            "encoding": "utf8_lossy",
            "cap_bytes": 16777216,
            "recent_cap_bytes": 4194304
        }),
    );
    assert_eq!(gapped["gaps"], json!([{"from": 100, "to": 200}]));
    assert_eq!(
        gapped["retained_ranges"],
        json!([{"from": 0, "to": 100}, {"from": 200, "to": 204}])
    );
    assert_eq!(gapped["skipped"], json!({"from": 100, "to": 200}));
}
