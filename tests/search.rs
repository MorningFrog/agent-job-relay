mod common;
use agent_job_relay::remote::{Intent, RemoteSpec, RunRef, Transport};
use agent_job_relay::{
    config::Config,
    core::*,
    ipc::{self, Request},
    search::TaskQuery,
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
        title: Some("检索早期任务".into()),
        command: CommandSpec::Exec {
            program: "never-execute".into(),
            args: vec![format!("{}深处参数", "x".repeat(300))],
        },
        cwd: dir.path().into(),
        env: Default::default(),
        timeout_seconds: None,
        queue_timeout_seconds: None,
        session: None,
        idempotency_key: None,
        monitor_rules: vec![],
    };
    (dir, store, spec)
}
#[tokio::test]
async fn history_search_reaches_cold_records_after_empty_pages_and_preserves_state() {
    let (dir, store, mut spec) = fixture().await;
    let old = store.start(spec.clone()).await.unwrap();
    store
        .finish(
            old.job_id.clone(),
            "failed",
            Some(2),
            None,
            "fixture".into(),
        )
        .await
        .unwrap();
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
    assert_eq!(store.data_status().await.unwrap()["archived_jobs"], 1);
    spec.title = Some("unrelated".into());
    spec.command = CommandSpec::Exec {
        program: "unrelated".into(),
        args: vec![],
    };
    for _ in 0..130 {
        let job = store.start(spec.clone()).await.unwrap();
        store
            .finish(job.job_id, "completed", Some(0), None, "fixture".into())
            .await
            .unwrap();
    }
    let query = TaskQuery {
        text: "检索".into(),
        status: Some("failed".into()),
        cwd: Some(dir.path().to_string_lossy().into()),
        created_after: Some(old.created_at),
        created_before: Some(old.created_at),
        ..Default::default()
    };
    let first = store.search_tasks(query.clone(), None, 20).await.unwrap();
    assert_eq!(first["jobs"], json!([]));
    assert_eq!(first["has_more"], true);
    let second = store
        .search_tasks(query, first["next_cursor"].as_i64(), 20)
        .await
        .unwrap();
    assert_eq!(second["jobs"][0]["job_id"], old.job_id);
    assert_eq!(second["has_more"], false);
    let deep = store
        .search_tasks(
            TaskQuery {
                text: "深处参数".into(),
                ..Default::default()
            },
            Some(2),
            20,
        )
        .await
        .unwrap();
    assert_eq!(deep["jobs"][0]["run_id"], old.run_id);
    let cli = std::process::Command::new(env!("CARGO_BIN_EXE_agent-job-relay"))
        .arg("--state-dir")
        .arg(&store.config.root)
        .args(["search", "--text", "深处参数", "--before", "2"])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&cli.stdout).unwrap()["jobs"][0]["job_id"],
        old.job_id
    );
    let registration = store
        .register(agent_job_relay::session::Registration {
            agent_kind: "codex_cli".into(),
            session_id: "late-chat".into(),
            instance_id: "one".into(),
            host_id: "host".into(),
            adapter: agent_job_relay::session::Adapter::Inbox,
            endpoint: None,
            caller_thread_id: None,
            lease_seconds: 3600,
            experimental: false,
            renew_on_delivery: false,
        })
        .await
        .unwrap();
    spec.session = Some(registration.key.clone());
    let bound = store.start(spec).await.unwrap();
    let active = store
        .search_tasks(
            TaskQuery {
                session_key: Some(registration.key.clone()),
                same_chat: true,
                status: Some("active".into()),
                task_type: Some(TaskType::Local),
                ..Default::default()
            },
            None,
            20,
        )
        .await
        .unwrap();
    assert_eq!(active["scanned"], 1);
    assert_eq!(active["has_more"], false);
    assert_eq!(active["jobs"][0]["job_id"], bound.job_id);
    let list = |after| Request::List {
        session_key: Some(registration.key.clone()),
        same_chat: false,
        after,
        limit: 20,
    };
    let first = ipc::dispatch(&store, list(0)).await.unwrap();
    assert_eq!(first["jobs"], json!([]));
    assert_eq!(first["has_more"], true);
    let next = ipc::dispatch(&store, list(first["next_cursor"].as_i64().unwrap()))
        .await
        .unwrap();
    assert_eq!(next["jobs"][0]["job_id"], bound.job_id);
    assert_eq!(next["has_more"], false);
    assert_eq!(store.data_status().await.unwrap()["archived_jobs"], 1);
    assert_eq!(
        store.status(old.job_id).await.unwrap().status,
        JobState::Failed
    );
    assert!(ipc::call(&store.config, Request::Doctor).await.is_err());
    assert!(
        store
            .search_tasks(
                TaskQuery {
                    status: Some("invented".into()),
                    ..Default::default()
                },
                None,
                20
            )
            .await
            .is_err()
    );
    assert!(
        store
            .search_tasks(
                TaskQuery {
                    created_after: Some(2),
                    created_before: Some(1),
                    ..Default::default()
                },
                None,
                20
            )
            .await
            .is_err()
    );
}

#[tokio::test]
async fn search_combines_type_and_state_sets_across_live_and_archived_pages() {
    let (_dir, store, mut spec) = fixture().await;
    let old = store.start(spec.clone()).await.unwrap();
    store
        .finish(
            old.job_id.clone(),
            "failed",
            Some(1),
            None,
            "fixture".into(),
        )
        .await
        .unwrap();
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
    assert_eq!(store.data_status().await.unwrap()["archived_jobs"], 1);
    let completed = store.start(spec.clone()).await.unwrap();
    store
        .finish(
            completed.job_id,
            "completed",
            Some(0),
            None,
            "fixture".into(),
        )
        .await
        .unwrap();
    spec.background_server = true;
    let server = store.start(spec).await.unwrap();
    let search = |query: Value, before: Option<i64>| {
        let request: Request = serde_json::from_value(json!({
            "op":"search", "query":query, "before":before, "limit":1
        }))
        .unwrap();
        ipc::dispatch(&store, request)
    };
    let mixed =
        json!({"statuses":[server.status,"failed"],"task_types":["local","background_server"]});
    let first = search(mixed.clone(), None).await.unwrap();
    assert_eq!(first["jobs"][0]["job_id"], server.job_id);
    let second = search(mixed.clone(), first["next_cursor"].as_i64())
        .await
        .unwrap();
    assert_eq!(second["jobs"][0]["job_id"], old.job_id);
    let active = search(
        json!({"statuses":["queued","launching","running"],"task_types":["local","remote"]}),
        None,
    )
    .await
    .unwrap();
    assert_eq!(active["scanned"], 1);
    assert_eq!(active["jobs"], json!([]));
    for invalid in [
        json!({"statuses":[]}),
        json!({"task_types":[]}),
        json!({"status":"failed","statuses":["failed"]}),
        json!({"task_type":"local","task_types":["local"]}),
    ] {
        assert!(search(invalid, None).await.is_err());
    }
}

#[tokio::test]
async fn batch_stop_rolls_back_stale_selections_and_skips_finished_runs() {
    let (_dir, store, mut spec) = fixture().await;
    let finished = store.start(spec.clone()).await.unwrap();
    let unselected = store.start(spec.clone()).await.unwrap();
    spec.background_server = true;
    let service = store.start(spec.clone()).await.unwrap();
    let other = store.start(spec).await.unwrap();
    let review = store
        .search_tasks(
            TaskQuery {
                task_type: Some(TaskType::BackgroundServer),
                status: Some("active".into()),
                ..Default::default()
            },
            None,
            100,
        )
        .await
        .unwrap();
    assert_eq!(review["jobs"].as_array().unwrap().len(), 2);
    assert_eq!(review["jobs"][0]["task_type"], "background_server");
    assert_eq!(review["jobs"][0]["job_id"], other.job_id);
    let selected = |job: &Job| json!({"job_id":job.job_id,"run_id":job.run_id});
    let request =
        |runs: Value| serde_json::from_value(json!({"op":"stop_batch","runs":runs})).unwrap();
    for invalid in [
        json!([]),
        json!([selected(&service), selected(&service)]),
        json!([selected(&service), {"job_id":other.job_id, "run_id":service.run_id}]),
    ] {
        assert!(ipc::dispatch(&store, request(invalid)).await.is_err());
        assert!(
            !store
                .status(service.job_id.clone())
                .await
                .unwrap()
                .cancel_requested
        );
    }
    store
        .finish(
            finished.job_id.clone(),
            "completed",
            Some(0),
            None,
            "fixture".into(),
        )
        .await
        .unwrap();
    let runs = json!([selected(&service), selected(&finished), selected(&other)]);
    let result = ipc::dispatch(&store, request(runs)).await.unwrap();
    assert_eq!(result["results"][0]["stop_outcome"], "terminal_observed");
    assert_eq!(result["results"][0]["status"], "cancelled");
    assert_eq!(result["results"][1]["stop_outcome"], "already_terminal");
    assert_eq!(result["results"][1]["status"], "completed");
    for job in [service, other] {
        assert!(store.status(job.job_id).await.unwrap().cancel_requested);
    }
    assert!(
        !store
            .status(unselected.job_id)
            .await
            .unwrap()
            .cancel_requested
    );
}

#[tokio::test]
async fn remote_command_search_and_summaries_preserve_hot_and_archived_intent() {
    let (_dir, store, spec) = fixture().await;
    let target = id();
    let mut remote_spec = spec.clone();
    remote_spec.title = Some("Remote training".into());
    remote_spec
        .env
        .insert("TOKEN".into(), "not-searchable-env".into());
    let transport = Transport {
        program: "never-execute-transport".into(),
        args: vec!["not-searchable-transport".into()],
    };
    let mut jobs = Vec::new();
    for (command, expected_preview) in [
        (
            CommandSpec::Exec {
                program: "python".into(),
                args: vec!["train.py".into(), format!("{}深处参数", "测".repeat(300))],
            },
            "python train.py",
        ),
        (
            CommandSpec::Shell {
                interpreter: "searchable-interpreter".into(),
                script: format!("printf '%s' '{}深处参数'", "测".repeat(300)),
            },
            "printf",
        ),
    ] {
        remote_spec.command = command;
        let mut outer = spec.clone();
        outer.command = CommandSpec::Remote {
            remote: Box::new(RemoteSpec {
                target_id: target.clone(),
                transport: transport.clone(),
                intent: Intent::Launch {
                    spec: Box::new(remote_spec.clone()),
                },
            }),
        };
        outer.background_server = true;
        assert!(
            outer
                .validate()
                .unwrap_err()
                .to_string()
                .contains("background_server")
        );
        outer.background_server = false;
        let job = store.start(outer).await.unwrap();
        store
            .finish(
                job.job_id.clone(),
                "completed",
                Some(0),
                None,
                "fixture; no execution".into(),
            )
            .await
            .unwrap();
        jobs.push((job, expected_preview));
    }
    let attached = RunRef {
        job_id: id(),
        run_id: id(),
        attempt: 1,
    };
    let mut attach_spec = spec.clone();
    attach_spec.command = CommandSpec::Remote {
        remote: Box::new(RemoteSpec {
            target_id: target.clone(),
            transport,
            intent: Intent::Attach {
                run: attached,
                allow_stop: false,
            },
        }),
    };
    let attach = store.start(attach_spec).await.unwrap();
    store
        .finish(
            attach.job_id.clone(),
            "cancelled",
            None,
            None,
            "fixture; no execution".into(),
        )
        .await
        .unwrap();

    for archived in [false, true] {
        if archived {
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
        }
        let query = |text: &str| TaskQuery {
            text: text.into(),
            ..Default::default()
        };
        let deep = store
            .search_tasks(query("深处参数"), None, 20)
            .await
            .unwrap();
        assert_eq!(deep["jobs"].as_array().unwrap().len(), 2);
        for (summary, (original, expected_preview)) in deep["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .zip(jobs.iter().rev())
        {
            assert_eq!(summary["job_id"], original.job_id);
            assert_eq!(summary["run_id"], original.run_id);
            assert_eq!(summary["command_kind"], "remote");
            assert_eq!(summary["observation_only"], false);
            let preview = summary["command_preview"].as_str().unwrap();
            assert_eq!(preview.chars().count(), 256);
            assert!(!preview.contains("深处参数"));
            assert!(preview.starts_with(*expected_preview));
            let detail = store
                .inspect(Some(original.job_id.clone()), None, 20)
                .await
                .unwrap();
            assert_eq!(detail["job"]["command"], json!(original.command));
        }
        let interpreter = store
            .search_tasks(query("searchable-interpreter"), None, 20)
            .await
            .unwrap();
        assert_eq!(interpreter["jobs"].as_array().unwrap().len(), 1);
        let by_target = store.search_tasks(query(&target), None, 20).await.unwrap();
        assert_eq!(by_target["jobs"].as_array().unwrap().len(), 3);
        let unavailable = store
            .search_tasks(query("command unavailable"), None, 20)
            .await
            .unwrap();
        assert_eq!(unavailable["jobs"][0]["job_id"], attach.job_id);
        assert_eq!(unavailable["jobs"][0]["observation_only"], true);
        for hidden in ["not-searchable-env", "not-searchable-transport"] {
            assert_eq!(
                store.search_tasks(query(hidden), None, 20).await.unwrap()["jobs"],
                json!([])
            );
        }
        assert_eq!(
            store.data_status().await.unwrap()["archived_jobs"],
            if archived { 3 } else { 0 }
        );
    }
    assert!(ipc::call(&store.config, Request::Doctor).await.is_err());
}

#[tokio::test]
async fn literal_log_search_uses_original_bytes_context_and_fixed_end() {
    let (_dir, store, spec) = fixture().await;
    let job = store.start(spec).await.unwrap();
    let path = store.config.run_dir(&job.run_id);
    agent_job_relay::platform::secure_dir(&path).unwrap();
    let mut bytes = vec![b'x'; 600000];
    bytes[524287..524293].copy_from_slice(b"needle");
    bytes[599990..599996].copy_from_slice(b"needle");
    bytes[0] = 255;
    // Use the runner's explicit owner/private permissions on Windows too.
    std::io::Write::write_all(
        &mut agent_job_relay::platform::create_new_file(&path.join("stderr.log")).unwrap(),
        &bytes,
    )
    .unwrap();
    let request = |cursor, end, limit| Request::SearchLogs {
        job_id: job.job_id.clone(),
        text: "needle".into(),
        stream: "stderr".into(),
        cursor,
        end,
        limit,
    };
    let first = ipc::dispatch(&store, request(0, None, 20)).await.unwrap();
    assert_eq!(first["matches"][0]["offset"], 524287);
    assert_eq!(first["next_cursor"], 524293);
    assert_eq!(first["end"], 600000);
    let second = ipc::dispatch(
        &store,
        request(
            first["next_cursor"].as_u64().unwrap(),
            first["end"].as_u64(),
            20,
        ),
    )
    .await
    .unwrap();
    assert_eq!(second["matches"].as_array().unwrap().len(), 1);
    assert_eq!(second["matches"][0]["offset"], 599990);
    assert_eq!(second["complete"], true);
    let limited = ipc::dispatch(&store, request(0, None, 1)).await.unwrap();
    assert_eq!(limited["next_cursor"], 524293);
    let cli = std::process::Command::new(env!("CARGO_BIN_EXE_agent-job-relay"))
        .arg("--state-dir")
        .arg(&store.config.root)
        .args([
            "search-logs",
            &job.job_id,
            "--text",
            "needle",
            "--stream",
            "stderr",
            "--cursor",
            "524293",
            "--end",
            "600000",
        ])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&cli.stdout).unwrap()["matches"],
        second["matches"]
    );
    assert!(
        ipc::dispatch(
            &store,
            Request::SearchLogs {
                job_id: job.job_id,
                text: "".into(),
                stream: "stderr".into(),
                cursor: 0,
                end: None,
                limit: 20
            }
        )
        .await
        .is_err()
    );
}
