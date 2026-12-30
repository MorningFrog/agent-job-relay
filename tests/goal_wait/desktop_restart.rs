use super::*;

struct DesktopDirFixture {
    dir: tempfile::TempDir,
    tools_dir: PathBuf,
    endpoint: PathBuf,
    store: Store,
    controller: Controller,
    goal: Goal,
    session: String,
    host: Option<tokio::task::JoinHandle<()>>,
    messages: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
    activity: std::sync::Arc<std::sync::Mutex<Value>>,
}

impl Drop for DesktopDirFixture {
    fn drop(&mut self) {
        if let Some(host) = self.host.take() {
            host.abort();
        }
    }
}

impl DesktopDirFixture {
    async fn new() -> Self {
        agent_job_relay::platform::initialize();
        let dir = tempfile::Builder::new()
            .prefix("gr-")
            .tempdir_in(common::root())
            .unwrap();
        let tools_dir = dir
            .path()
            .join(format!("codex-app-tools-{}", unsafe { libc::geteuid() }));
        std::fs::create_dir_all(&tools_dir).unwrap();
        std::fs::set_permissions(&tools_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let home = dir.path().join("codex");
        std::fs::create_dir(&home).unwrap();
        let executable = dir.path().join("fake-codex");
        std::fs::write(&executable, include_str!("../fixtures/fake-codex-goal.py")).unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let thread = id();
        let goal = Goal {
            thread_id: thread.clone(),
            objective: "Survive joint Codex and ChatGPT Desktop updates".into(),
            status: "active".into(),
            token_budget: Some(5000),
            tokens_used: 73,
            time_used_seconds: 9,
            created_at: 10,
            updated_at: 10,
            extra: Default::default(),
        };
        std::fs::write(home.join("goal.json"), serde_json::to_vec(&goal).unwrap()).unwrap();
        let controller = Controller {
            executable_sha256: agent_job_relay::goal_control::executable_hash(&executable).unwrap(),
            executable,
            home,
            thread_id: thread.clone(),
            host_pause: true,
        };
        let endpoint = tools_dir.join("old.sock");
        let messages = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let activity = std::sync::Arc::new(std::sync::Mutex::new(json!({
            "schemaVersion": 1,
            "thread": {"id": thread, "status": {"type": "idle"}},
            "turns": [{"id": "original-turn", "status": "completed"}]
        })));
        let host = Self::spawn_host(&endpoint, &thread, messages.clone(), activity.clone());
        let config = Config::new(Some(dir.path().join("state"))).unwrap();
        config.prepare().unwrap();
        let store = Store::new(config);
        store.init().await.unwrap();
        let fingerprint = agent_job_relay::platform::endpoint_identity(&endpoint).unwrap();
        let session = store
            .register(Registration {
                agent_kind: "codex_desktop".into(),
                session_id: thread.clone(),
                instance_id: format!("socket:{fingerprint}"),
                host_id: "local-desktop".into(),
                adapter: Adapter::DesktopExperimental,
                endpoint: Some(endpoint.clone()),
                caller_thread_id: Some(thread),
                lease_seconds: 86400,
                experimental: true,
                renew_on_delivery: true,
            })
            .await
            .unwrap()
            .key;
        Self {
            dir,
            tools_dir,
            endpoint,
            store,
            controller,
            goal,
            session,
            host: Some(host),
            messages,
            activity,
        }
    }

    fn spawn_host(
        endpoint: &std::path::Path,
        thread: &str,
        messages: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
        activity: std::sync::Arc<std::sync::Mutex<Value>>,
    ) -> tokio::task::JoinHandle<()> {
        let listener = tokio::net::UnixListener::bind(endpoint).unwrap();
        std::fs::set_permissions(endpoint, std::fs::Permissions::from_mode(0o600)).unwrap();
        let thread = thread.to_owned();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let messages = messages.clone();
                let activity = activity.clone();
                let thread = thread.clone();
                tokio::spawn(async move {
                    loop {
                        let Ok(request) = ipc::read_frame(&mut socket, 65536).await else {
                            break;
                        };
                        let id = request["id"].clone();
                        let response = if request["method"] == "tools/list" {
                            json!({"jsonrpc":"2.0","id":id,"result":{"tools":[
                                {"namespace":"codex_app","name":"send_message_to_thread"},
                                {"namespace":"codex_app","name":"read_thread"}
                            ]}})
                        } else if request["params"]["tool"] == "read_thread" {
                            assert_eq!(request["params"]["arguments"]["threadId"], thread);
                            let snapshot = activity.lock().unwrap().clone();
                            json!({"jsonrpc":"2.0","id":id,"result":{"success":true,"contentItems":[{"type":"inputText","text":snapshot.to_string()}]}})
                        } else {
                            messages.lock().unwrap().push(request.clone());
                            json!({"jsonrpc":"2.0","id":id,"result":{"success":true}})
                        };
                        if ipc::write_frame(&mut socket, &response).await.is_err() {
                            break;
                        }
                    }
                });
            }
        })
    }

    fn stop_desktop(&mut self, remove_socket: bool) {
        if let Some(host) = self.host.take() {
            host.abort();
        }
        if remove_socket {
            let _ = std::fs::remove_file(&self.endpoint);
        }
    }

    fn start_restarted_desktop(&mut self, status: &str) {
        self.activity.lock().unwrap()["thread"]["status"]["type"] = json!(status);
        let new_endpoint = self.tools_dir.join("new.sock");
        let host = Self::spawn_host(
            &new_endpoint,
            &self.controller.thread_id,
            self.messages.clone(),
            self.activity.clone(),
        );
        self.endpoint = new_endpoint;
        self.host = Some(host);
    }

    fn replace_codex(&self) {
        let new = self.dir.path().join("updated-codex");
        let script = include_str!("../fixtures/fake-codex-goal.py").replace(
            "    method = request[\"method\"]",
            "    method = request[\"method\"]\n    with (home / 'updated.calls').open('a') as log: print(method, file=log)",
        );
        std::fs::write(&new, script).unwrap();
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::rename(new, &self.controller.executable).unwrap();
    }

    fn write_goal(&self, goal: &Goal) {
        std::fs::write(
            self.controller.home.join("goal.json"),
            serde_json::to_vec(goal).unwrap(),
        )
        .unwrap();
    }

    fn cli(&self) -> tokio::process::Command {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_agent-job-relay"));
        command
            .args(["--state-dir", self.store.config.root.to_str().unwrap()])
            .env("CODEX_THREAD_ID", &self.controller.thread_id)
            .env("CODEX_APP_TOOLS_PIPE_PATH", &self.endpoint)
            .env("CODEX_APP_RUNTIME_CLI_PATH", &self.controller.executable)
            .env("CODEX_HOME", &self.controller.home)
            .current_dir(self.dir.path());
        command
    }

    async fn cli_value(&self, args: &[&str]) -> Value {
        let out = self.cli().args(args).output().await.unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    async fn daemon(&self) -> OwnedDaemon {
        let stderr = self.dir.path().join("daemon.stderr");
        let mut daemon = OwnedDaemon(
            Command::new(env!("CARGO_BIN_EXE_agent-job-relay"))
                .args([
                    "--state-dir",
                    self.store.config.root.to_str().unwrap(),
                    "daemon",
                ])
                .env("AJR_WEB_UI", "off")
                .env("CODEX_HOME", &self.controller.home)
                .env("CODEX_APP_RUNTIME_CLI_PATH", &self.controller.executable)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(std::fs::File::create(&stderr).unwrap())
                .spawn()
                .unwrap(),
        );
        let readiness = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                anyhow::ensure!(
                    daemon.try_wait()?.is_none(),
                    "daemon exited before readiness"
                );
                if ipc::call(
                    &self.store.config,
                    Request::List {
                        session_key: None,
                        same_chat: false,
                        after: 0,
                        limit: 1,
                    },
                )
                .await
                .is_ok()
                {
                    return Ok::<_, anyhow::Error>(());
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await;
        assert!(
            matches!(readiness, Ok(Ok(()))),
            "goal restart fixture daemon failed readiness: {readiness:?}\n{}",
            std::fs::read_to_string(stderr).unwrap_or_default()
        );
        daemon
    }

    fn spec(&self, session: &str, key: &str) -> StartSpec {
        StartSpec {
            background_server: false,
            after: vec![],
            after_join: Default::default(),
            notify_terminal: true,
            title: None,
            command: CommandSpec::Exec {
                program: "true".into(),
                args: vec![],
            },
            cwd: self.dir.path().into(),
            env: Default::default(),
            timeout_seconds: None,
            queue_timeout_seconds: None,
            session: Some(session.into()),
            idempotency_key: Some(key.into()),
            monitor_rules: vec![],
        }
    }

    async fn state(&self, wait: &str) -> Value {
        self.store
            .goal_wait(wait.into(), false, None)
            .await
            .unwrap()
    }

    async fn pause_and_confirm(&self, wait: &str) -> Value {
        let mut paused = self.goal.clone();
        paused.status = "paused".into();
        paused.updated_at += 1;
        self.write_goal(&paused);
        let revision = self.state(wait).await["revision"].as_i64();
        self.store
            .confirm_goal_pause(wait.into(), revision)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn joint_codex_and_desktop_update_resumes_goal_and_reuses_consent() {
    let mut f = DesktopDirFixture::new().await;
    let pending = f
        .store
        .prepare_goal_consent(
            f.session.clone(),
            f.controller.clone(),
            f.goal.clone(),
            f.dir.path().into(),
            agent_job_relay::goal_consent::Options {
                label: Some("joint update rounds".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let request_id = pending["request_id"].as_str().unwrap().to_owned();
    f.store
        .decide_goal_consent(
            request_id.clone(),
            f.session.clone(),
            pending["revision"].as_i64().unwrap(),
            agent_job_relay::goal_consent::Decision::Allow,
            "simulated explicit user answer",
        )
        .await
        .unwrap();
    let wait1 = f
        .store
        .prepare_goal_wait_scoped(
            f.session.clone(),
            f.controller.clone(),
            f.goal.clone(),
            Some(request_id.clone()),
        )
        .await
        .unwrap()["goal_wait_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let round1 = ipc::dispatch(
        &f.store,
        Request::StartGoal {
            spec: f.spec(&f.session, "joint-round-1"),
            goal_wait_id: wait1.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(f.pause_and_confirm(&wait1).await["status"], "waiting");

    // Simulate joint update gap: old Desktop stops (leaving a stale socket file)
    // and Codex is temporarily absent while the background job finishes.
    f.stop_desktop(false);
    let moved_codex = f.dir.path().join("codex-during-update");
    std::fs::rename(&f.controller.executable, &moved_codex).unwrap();
    let job1 = round1["job"]["job_id"].as_str().unwrap().to_owned();
    f.store
        .finish(job1.clone(), "completed", Some(0), None, "done".into())
        .await
        .unwrap();
    goal_wait::progress(&f.store, &wait1).await.unwrap();
    assert_eq!(f.state(&wait1).await["status"], "waiting");
    assert!(f.messages.lock().unwrap().is_empty());

    // Finish the joint update: new Codex binary at the same path + restarted
    // Desktop on a brand-new UUID socket reporting the thread as notLoaded.
    f.replace_codex();
    f.start_restarted_desktop("notLoaded");

    let _daemon = f.daemon().await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while f.state(&wait1).await["notification_accepted"] != true {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    let calls = std::fs::read_to_string(f.controller.home.join("updated.calls")).unwrap();
    assert_eq!(calls.matches("thread/goal/set").count(), 1);
    assert_eq!(f.messages.lock().unwrap().len(), 1);
    assert_eq!(
        f.messages.lock().unwrap()[0]["params"]["arguments"]["threadId"],
        f.controller.thread_id
    );
    let mut updated_controller = f.controller.clone();
    updated_controller.executable_sha256 =
        agent_job_relay::goal_control::executable_hash(&updated_controller.executable).unwrap();
    let restored = updated_controller.read().await.unwrap().unwrap();
    assert_eq!(restored.status, "active");
    assert_eq!(restored.tokens_used, f.goal.tokens_used);

    // Round 2 from the restarted Desktop reuses the original request_id without re-asking.
    let connected = f
        .cli_value(&[
            "connect",
            "--request-id",
            &request_id,
            "--cwd",
            f.dir.path().to_str().unwrap(),
        ])
        .await;
    assert_eq!(connected["status"], "ready", "{connected}");
    assert_eq!(connected["consent"]["request_id"], request_id);
    assert_eq!(connected["consent"]["jobs_admitted"], 1);
    let new_session = connected["session_key"].as_str().unwrap().to_owned();
    assert_ne!(new_session, f.session);
    let wait2 = connected["binding"]["goal_wait_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Ordinary submission on the restarted Desktop registration cannot bypass active consent.
    assert!(
        f.store
            .start(f.spec(&new_session, "bypass-after-restart"))
            .await
            .is_err()
    );

    let round2 = ipc::dispatch(
        &f.store,
        Request::StartGoal {
            spec: f.spec(&new_session, "joint-round-2"),
            goal_wait_id: wait2.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(f.pause_and_confirm(&wait2).await["status"], "waiting");
    let job2 = round2["job"]["job_id"].as_str().unwrap().to_owned();
    f.store
        .finish(job2, "completed", Some(0), None, "done".into())
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while f.state(&wait2).await["notification_accepted"] != true {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(f.messages.lock().unwrap().len(), 2);
    let consent = f
        .store
        .goal_consent_view(request_id, new_session)
        .await
        .unwrap();
    assert_eq!(consent["jobs_admitted"], 2);
}

#[tokio::test]
async fn goal_feedback_pending_handoff_and_deletion_fence_across_desktop_restart() {
    let mut f = DesktopDirFixture::new().await;
    let pending = f
        .store
        .prepare_goal_consent(
            f.session.clone(),
            f.controller.clone(),
            f.goal.clone(),
            f.dir.path().into(),
            agent_job_relay::goal_consent::Options {
                label: Some("joint feedback".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let request_id = pending["request_id"].as_str().unwrap().to_owned();
    f.store
        .decide_goal_consent(
            request_id.clone(),
            f.session.clone(),
            pending["revision"].as_i64().unwrap(),
            agent_job_relay::goal_consent::Decision::Allow,
            "simulated explicit user answer",
        )
        .await
        .unwrap();
    let wait = f
        .store
        .prepare_goal_wait_scoped(
            f.session.clone(),
            f.controller.clone(),
            f.goal.clone(),
            Some(request_id.clone()),
        )
        .await
        .unwrap()["goal_wait_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let gate = f.dir.path().join("feedback.gate");
    let mut spec = f.spec(&f.session, "joint-feedback-job");
    spec.command = CommandSpec::Shell {
        interpreter: "/bin/sh".into(),
        script: format!(
            "while [ ! -f '{}' ]; do sleep 0.02; done; echo done",
            gate.display()
        ),
    };
    spec.monitor_rules = vec![
        serde_json::from_value(json!({
            "condition": {"kind":"progress","source":"test","trigger":{"kind":"stage"},"cooldown_seconds":1},
            "notify_agent": true
        }))
        .unwrap(),
    ];
    let started = ipc::dispatch(
        &f.store,
        Request::StartGoal {
            spec,
            goal_wait_id: wait.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(f.pause_and_confirm(&wait).await["status"], "waiting");

    // Joint update: old Desktop socket unlinked + Codex replaced + new Desktop socket.
    f.stop_desktop(true);
    f.replace_codex();
    f.start_restarted_desktop("idle");

    let job_id = started["job"]["job_id"].as_str().unwrap().to_owned();
    let run_id = started["job"]["run_id"].as_str().unwrap().to_owned();
    let session = f.session.clone();
    let alert_job = job_id.clone();
    f.store
        .call(move |db| {
            let tx = db.transaction()?;
            agent_job_relay::storage::insert_event(
                &tx,
                &alert_job,
                &run_id,
                "monitor_alert",
                json!({"fixture":"bounded stage"}),
            )?;
            let event: String = tx.query_row(
                "SELECT id FROM events WHERE seq=last_insert_rowid()",
                [],
                |r| r.get(0),
            )?;
            let target: String = tx.query_row(
                "SELECT id FROM targets WHERE job_id=? AND session_key=?",
                rusqlite::params![alert_job, session],
                |r| r.get(0),
            )?;
            agent_job_relay::session::enqueue(&tx, &event, &target, now())?;
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();

    // The live daemon restores the Goal via updated Codex and delivers feedback
    // to the restarted Desktop socket (exercising before_delivery + deliver).
    let _daemon = f.daemon().await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while f.messages.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(f.messages.lock().unwrap().len(), 1);
    assert_eq!(f.state(&wait).await["status"], "resumed");
    assert_eq!(f.state(&wait).await["host_pause_required"], true);

    // Reconnecting from the restarted Desktop surfaces the pending feedback handoff.
    let reconnected = f
        .cli_value(&[
            "connect",
            "--request-id",
            &request_id,
            "--cwd",
            f.dir.path().to_str().unwrap(),
        ])
        .await;
    assert_eq!(reconnected["status"], "goal_wait_pending", "{reconnected}");
    assert_eq!(reconnected["continuation"]["action"], "report_then_pause");

    // Native re-pause + confirmation works across the restarted Desktop.
    let repaused = f.pause_and_confirm(&wait).await;
    assert_eq!(repaused["status"], "waiting");
    assert_eq!(repaused["feedback_count"], 1);

    // Deleting the Goal after restart still suppresses final continuation.
    std::fs::remove_file(f.controller.home.join("goal.json")).unwrap();
    std::fs::write(&gate, "finish").unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while f.state(&wait).await["status"] != "suppressed" {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(f.messages.lock().unwrap().len(), 1);
}
