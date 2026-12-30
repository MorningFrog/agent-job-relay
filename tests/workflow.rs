#![cfg(target_os = "linux")]
use agent_job_relay::{
    config::Config,
    core::{CommandSpec, StartSpec},
    ipc::{self, Request},
    maintenance::Policy,
    remote::{Intent, RemoteSpec, Transport},
    session::{Adapter, Registration},
    storage::Store,
    workflow::{DepSpec, JoinMode, NotifyMode, Trigger, WorkflowSpec},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::Duration,
};
use tempfile::TempDir;

struct Rig {
    dir: TempDir,
    config: Config,
    daemon: Option<Child>,
}
impl Rig {
    async fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let config = Config::new(Some(dir.path().join("state"))).unwrap();
        let mut rig = Self {
            dir,
            config,
            daemon: None,
        };
        rig.boot().await;
        rig
    }
    async fn boot(&mut self) {
        self.config.prepare().unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_agent-job-relay"))
            .arg("--state-dir")
            .arg(&self.config.root)
            .arg("daemon")
            .env("AJR_NO_WEB", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.daemon = Some(child);
        for _ in 0..100 {
            if ipc::call(&self.config, Request::Doctor).await.is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("daemon did not become ready");
    }
    async fn call(&self, request: Request) -> Value {
        ipc::call(&self.config, request).await.unwrap()
    }
    fn shell(&self, script: &str, key: &str) -> StartSpec {
        StartSpec {
            title: None,
            background_server: false,
            after: vec![],
            after_join: JoinMode::All,
            notify_terminal: true,
            command: CommandSpec::Shell {
                interpreter: "/bin/sh".into(),
                script: script.into(),
            },
            cwd: self.dir.path().to_path_buf(),
            env: BTreeMap::new(),
            timeout_seconds: Some(30),
            queue_timeout_seconds: Some(60),
            session: None,
            idempotency_key: Some(key.into()),
            monitor_rules: vec![],
        }
    }
    async fn register_desktop(
        &self,
        label: &str,
    ) -> (String, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let sock_path = self.dir.path().join(format!("desktop-{label}.sock"));
        let listener = tokio::net::UnixListener::bind(&sock_path).unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let tx = tx.clone();
                tokio::spawn(async move {
                    while let Ok(frame) = ipc::read_frame(&mut s, 65536).await {
                        let id = frame["id"].clone();
                        let method = frame["method"].as_str().unwrap_or("");
                        let result = match method {
                            "tools/list" => {
                                json!({"tools":[{"namespace":"codex_app","name":"send_message_to_thread"}]})
                            }
                            "tools/call" => {
                                if let Some(msg) = frame["params"]["arguments"]["prompt"].as_str() {
                                    let _ = tx.send(msg.to_owned());
                                }
                                json!({"success":true})
                            }
                            _ => json!({}),
                        };
                        let _ = ipc::write_frame(
                            &mut s,
                            &json!({"jsonrpc":"2.0","id":id,"result":result}),
                        )
                        .await;
                    }
                });
            }
        });
        let session = self
            .call(Request::RegisterSession {
                registration: Registration {
                    agent_kind: "chatgpt_desktop".into(),
                    session_id: label.into(),
                    instance_id: format!("inst-{label}"),
                    host_id: "local".into(),
                    adapter: Adapter::DesktopExperimental,
                    endpoint: Some(sock_path),
                    caller_thread_id: Some(label.into()),
                    lease_seconds: 3600,
                    experimental: true,
                    renew_on_delivery: false,
                },
            })
            .await["session"]["key"]
            .as_str()
            .unwrap()
            .to_owned();
        (session, rx)
    }
    async fn register_inbox(&self, label: &str) -> String {
        self.call(Request::RegisterSession {
            registration: Registration {
                agent_kind: "codex_cli".into(),
                session_id: label.into(),
                instance_id: format!("inst-{label}"),
                host_id: "local".into(),
                adapter: Adapter::Inbox,
                endpoint: None,
                caller_thread_id: None,
                lease_seconds: 3600,
                experimental: false,
                renew_on_delivery: false,
            },
        })
        .await["session"]["key"]
            .as_str()
            .unwrap()
            .to_owned()
    }
    async fn wait_status(&self, job_id: &str, states: &[&str]) -> Value {
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                let st = self
                    .call(Request::Status {
                        job_id: job_id.into(),
                    })
                    .await;
                if states.contains(&st["status"].as_str().unwrap_or("")) {
                    return st;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("job {job_id} did not reach {states:?}"))
    }
    async fn wait_workflow_terminal(&self, wf_id: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                let wf = self
                    .call(Request::InspectWorkflow {
                        workflow_id: wf_id.into(),
                    })
                    .await;
                if wf["workflow"]["status"].as_str() != Some("running") {
                    return wf;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("workflow {wf_id} did not finish"))
    }
    async fn recv_message(rx: &mut tokio::sync::mpsc::UnboundedReceiver<String>) -> String {
        tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("expected Desktop workflow notification")
            .expect("notification channel closed")
    }
    fn cli(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_agent-job-relay"))
            .arg("--state-dir")
            .arg(&self.config.root)
            .args(args)
            .output()
            .unwrap()
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(mut c) = self.daemon.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn init_remote(dir: &TempDir) -> (PathBuf, String, Transport) {
    let remote_state = dir.path().join("remote-state");
    let out = Command::new(env!("CARGO_BIN_EXE_agent-job-relay"))
        .arg("--state-dir")
        .arg(&remote_state)
        .args(["remote", "init"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let target_id = v["target_id"].as_str().unwrap().to_owned();
    let transport = Transport {
        program: env!("CARGO_BIN_EXE_agent-job-relay").into(),
        args: vec![
            "--state-dir".into(),
            remote_state.to_str().unwrap().into(),
            "remote".into(),
            "serve".into(),
        ],
    };
    (remote_state, target_id, transport)
}

#[tokio::test]
async fn remote_workflow_chains_into_local_pull_with_single_merged_wake_and_clean_ownership() {
    let rig = Rig::new().await;
    let (_remote_state, target_id, transport) = init_remote(&rig.dir);
    let (session, mut rx) = rig.register_desktop("wf-remote-local").await;
    let remote_out = rig.dir.path().join("remote-artifact.txt");
    let local_out = rig.dir.path().join("pulled-artifact.txt");

    let mut step1 = rig.shell("unused", "remote-train");
    step1.title = Some("Remote train".into());
    step1.session = Some(session.clone());
    step1.command = CommandSpec::Remote {
        remote: Box::new(RemoteSpec {
            target_id,
            transport,
            intent: Intent::Launch {
                spec: Box::new(StartSpec {
                    title: Some("Remote train workload".into()),
                    background_server: false,
                    after: vec![],
                    after_join: JoinMode::All,
                    notify_terminal: true,
                    command: CommandSpec::Shell {
                        interpreter: "/bin/sh".into(),
                        script: format!(
                            "sleep 0.1; printf 'trained-v2' > '{}'",
                            remote_out.display()
                        ),
                    },
                    cwd: rig.dir.path().to_path_buf(),
                    env: BTreeMap::new(),
                    timeout_seconds: Some(30),
                    queue_timeout_seconds: None,
                    session: None,
                    idempotency_key: None,
                    monitor_rules: vec![],
                }),
            },
        }),
    };

    let mut step2 = rig.shell(
        &format!("cp '{}' '{}'", remote_out.display(), local_out.display()),
        "local-pull",
    );
    step2.title = Some("Pull artifact locally".into());
    step2.session = Some(session.clone());
    step2.after = vec![DepSpec::batch_key(
        "remote-train".into(),
        Trigger::Completed,
    )];

    // Workflow mode sends ONE merged notification without setting notify_terminal=false manually.
    let submitted = rig
        .call(Request::StartBatch {
            specs: vec![step1, step2],
            workflow: Some(WorkflowSpec {
                title: Some("Remote train + pull".into()),
                fail_fast: false,
                notify: NotifyMode::Workflow,
            }),
        })
        .await;
    assert_eq!(submitted["accepted"], 2, "{submitted}");
    let wf_id = submitted["workflow"]["workflow_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let j1 = submitted["results"][0]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let j2 = submitted["results"][1]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();

    let wf = rig.wait_workflow_terminal(&wf_id).await;
    assert_eq!(wf["workflow"]["status"], "completed", "{wf}");
    assert_eq!(wf["workflow"]["counts"]["completed"], 2);
    assert_eq!(wf["steps"].as_array().unwrap().len(), 2);
    assert_eq!(std::fs::read_to_string(&local_out).unwrap(), "trained-v2");
    assert!(
        wf["next_step"]
            .as_str()
            .unwrap()
            .contains("do not read logs")
    );

    let s1 = rig.call(Request::Status { job_id: j1.clone() }).await;
    let s2 = rig.call(Request::Status { job_id: j2.clone() }).await;
    assert_eq!(s1["command"]["kind"], "remote");
    assert_eq!(s2["command"]["kind"], "shell");
    assert_eq!(s1["workflow_id"], wf_id);
    assert_eq!(s2["workflow_id"], wf_id);
    assert_eq!(s2["deps"]["state"], "satisfied");

    // Exactly ONE merged workflow notification reaches Desktop with status-first guidance.
    let prompt = Rig::recv_message(&mut rx).await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        rx.try_recv().is_err(),
        "workflow must emit only one merged wake"
    );
    assert!(prompt.contains(&wf_id), "{prompt}");
    assert!(prompt.contains("Remote train + pull"), "{prompt}");
    assert!(prompt.contains("completed (2/2 exit 0"), "{prompt}");
    assert!(prompt.contains("do not read logs"), "{prompt}");

    let detail = rig
        .call(Request::Inspect {
            job_id: Some(j1),
            before: None,
            limit: 20,
        })
        .await;
    assert_eq!(detail["workflow"]["workflow_id"], wf_id);
    assert_eq!(detail["downstream"][0]["job_id"], j2);
}

#[tokio::test]
async fn diamond_dag_fan_out_fan_in_join_and_any_join_handlers() {
    let rig = Rig::new().await;
    let gate_b = rig.dir.path().join("release-b");
    let order = rig.dir.path().join("order.log");

    // 1. Successful diamond: root -> [branch_a (fast), branch_b (gated)] -> join_all
    let root = rig.shell(&format!("echo root >> '{}'", order.display()), "root");
    let mut branch_a = rig.shell(&format!("echo a >> '{}'", order.display()), "branch_a");
    branch_a.after = vec![DepSpec::batch_key("root".into(), Trigger::Completed)];
    let mut branch_b = rig.shell(
        &format!(
            "while [ ! -f '{}' ]; do sleep 0.02; done; echo b >> '{}'",
            gate_b.display(),
            order.display()
        ),
        "branch_b",
    );
    branch_b.after = vec![DepSpec::batch_key("root".into(), Trigger::Completed)];
    let mut join_all = rig.shell(&format!("echo join >> '{}'", order.display()), "join_all");
    join_all.after = vec![
        DepSpec::batch_key("branch_a".into(), Trigger::Completed),
        DepSpec::batch_key("branch_b".into(), Trigger::Completed),
    ];
    let mut on_any_fail = rig.shell(
        &format!("echo fail_handler >> '{}'", order.display()),
        "on_any_fail",
    );
    on_any_fail.after = vec![
        DepSpec::batch_key("branch_a".into(), Trigger::Failed),
        DepSpec::batch_key("branch_b".into(), Trigger::Failed),
    ];
    on_any_fail.after_join = JoinMode::Any;

    let diamond = rig
        .call(Request::StartBatch {
            specs: vec![root, branch_a, branch_b, join_all, on_any_fail],
            workflow: Some(WorkflowSpec {
                title: Some("Diamond DAG".into()),
                fail_fast: false,
                notify: NotifyMode::Workflow,
            }),
        })
        .await;
    assert_eq!(diamond["accepted"], 5, "{diamond}");
    let wf_id = diamond["workflow"]["workflow_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let a_id = diamond["results"][1]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let j_id = diamond["results"][3]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let f_id = diamond["results"][4]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Wait for branch_a to complete while branch_b is still blocked on gate_b.
    assert_eq!(
        rig.wait_status(&a_id, &["completed"]).await["status"],
        "completed"
    );
    tokio::time::sleep(Duration::from_millis(120)).await;
    let join_waiting = rig
        .call(Request::Status {
            job_id: j_id.clone(),
        })
        .await;
    assert_eq!(join_waiting["status"], "queued");
    assert_eq!(join_waiting["deps"]["state"], "waiting");
    assert_eq!(join_waiting["deps"]["edges"][0]["state"], "matched");
    assert_eq!(join_waiting["deps"]["edges"][1]["state"], "waiting");

    // Release branch_b -> join_all runs, on_any_fail skips cleanly because both edges mismatched.
    std::fs::write(&gate_b, "go").unwrap();
    let done = rig.wait_workflow_terminal(&wf_id).await;
    assert_eq!(done["workflow"]["status"], "mixed", "{done}");
    assert_eq!(
        rig.wait_status(&j_id, &["completed"]).await["status"],
        "completed"
    );
    let f_st = rig.wait_status(&f_id, &["cancelled"]).await;
    assert_eq!(f_st["deps"]["state"], "skipped");
    let lines: Vec<_> = std::fs::read_to_string(&order)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines, vec!["root", "a", "b", "join"]);

    // 2. Partial-failure diamond: branch_1 fails while branch_2 is still running ->
    //    join_all skips IMMEDIATELY with root_cause=branch_1, any_fail runs IMMEDIATELY,
    //    and terminal cleanup waits for branch_2 before running!
    let gate_2 = rig.dir.path().join("release-2");
    let log_2 = rig.dir.path().join("diamond2.log");
    let b1 = rig.shell("exit 3", "d2-b1");
    let b2 = rig.shell(
        &format!(
            "while [ ! -f '{}' ]; do sleep 0.02; done; echo b2 >> '{}'",
            gate_2.display(),
            log_2.display()
        ),
        "d2-b2",
    );
    let mut join2 = rig.shell(&format!("echo join2 >> '{}'", log_2.display()), "d2-join");
    join2.after = vec![
        DepSpec::batch_key("d2-b1".into(), Trigger::Completed),
        DepSpec::batch_key("d2-b2".into(), Trigger::Completed),
    ];
    let mut any_fail2 = rig.shell(
        &format!("echo anyfail >> '{}'", log_2.display()),
        "d2-anyfail",
    );
    any_fail2.after = vec![
        DepSpec::batch_key("d2-b1".into(), Trigger::Failed),
        DepSpec::batch_key("d2-b2".into(), Trigger::Failed),
    ];
    any_fail2.after_join = JoinMode::Any;
    let mut cleanup2 = rig.shell(
        &format!("echo cleanup >> '{}'", log_2.display()),
        "d2-cleanup",
    );
    cleanup2.after = vec![
        DepSpec::batch_key("d2-b1".into(), Trigger::Terminal),
        DepSpec::batch_key("d2-b2".into(), Trigger::Terminal),
    ];

    let wf2 = rig
        .call(Request::StartBatch {
            specs: vec![b1, b2, join2, any_fail2, cleanup2],
            workflow: Some(WorkflowSpec {
                title: Some("Diamond partial fail".into()),
                fail_fast: false,
                notify: NotifyMode::Workflow,
            }),
        })
        .await;
    let wf2_id = wf2["workflow"]["workflow_id"].as_str().unwrap().to_owned();
    let b1_id = wf2["results"][0]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let j2_id = wf2["results"][2]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let af2_id = wf2["results"][3]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let cl2_id = wf2["results"][4]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // While b2 is still blocked: join2 is already skipped with root_cause=b1, any_fail2 already ran!
    let j2_st = rig.wait_status(&j2_id, &["cancelled"]).await;
    assert_eq!(j2_st["deps"]["state"], "skipped");
    assert_eq!(j2_st["deps"]["root_cause"]["job_id"], b1_id);
    assert_eq!(j2_st["deps"]["root_cause"]["exit_code"], 3);
    assert_eq!(
        rig.wait_status(&af2_id, &["completed"]).await["status"],
        "completed"
    );
    assert_eq!(
        rig.call(Request::Status {
            job_id: cl2_id.clone()
        })
        .await["status"],
        "queued"
    );

    // Release b2 -> cleanup2 runs and workflow settles as failed.
    std::fs::write(&gate_2, "go").unwrap();
    let wf2_done = rig.wait_workflow_terminal(&wf2_id).await;
    assert_eq!(wf2_done["workflow"]["status"], "failed", "{wf2_done}");
    assert_eq!(
        rig.wait_status(&cl2_id, &["completed"]).await["status"],
        "completed"
    );
    let lines2: Vec<_> = std::fs::read_to_string(&log_2)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines2, vec!["anyfail", "b2", "cleanup"]);
}

#[tokio::test]
async fn workflow_fail_fast_stops_running_siblings_cancels_queued_and_preserves_terminal_cleanup() {
    let rig = Rig::new().await;
    let (session, mut rx) = rig.register_desktop("wf-fail-fast").await;
    let marker = rig.dir.path().join("failfast.log");

    let mut fast_fail = rig.shell("sleep 0.15; exit 5", "ff-bad");
    fast_fail.session = Some(session.clone());
    let mut slow_sib = rig.shell(
        &format!("sleep 30; echo slow-finished >> '{}'", marker.display()),
        "ff-slow",
    );
    slow_sib.session = Some(session.clone());
    let mut after_slow = rig.shell(
        &format!("echo after-slow >> '{}'", marker.display()),
        "ff-after",
    );
    after_slow.session = Some(session.clone());
    after_slow.after = vec![DepSpec::batch_key("ff-slow".into(), Trigger::Completed)];
    let mut cleanup = rig.shell(
        &format!("echo cleaned >> '{}'", marker.display()),
        "ff-cleanup",
    );
    cleanup.session = Some(session.clone());
    cleanup.after = vec![
        DepSpec::batch_key("ff-bad".into(), Trigger::Terminal),
        DepSpec::batch_key("ff-slow".into(), Trigger::Terminal),
    ];

    let submitted = rig
        .call(Request::StartBatch {
            specs: vec![fast_fail, slow_sib, after_slow, cleanup],
            workflow: Some(WorkflowSpec {
                title: Some("Fail fast suite".into()),
                fail_fast: true,
                notify: NotifyMode::Workflow,
            }),
        })
        .await;
    assert_eq!(submitted["accepted"], 4, "{submitted}");
    let wf_id = submitted["workflow"]["workflow_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let bad_id = submitted["results"][0]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let slow_id = submitted["results"][1]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let after_id = submitted["results"][2]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let clean_id = submitted["results"][3]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();

    let settled = rig.wait_workflow_terminal(&wf_id).await;
    assert_eq!(settled["workflow"]["status"], "failed", "{settled}");
    assert_eq!(rig.wait_status(&bad_id, &["failed"]).await["exit_code"], 5);
    assert_eq!(
        rig.wait_status(&slow_id, &["cancelled"]).await["status"],
        "cancelled"
    );
    let after_st = rig.wait_status(&after_id, &["cancelled"]).await;
    assert_eq!(after_st["deps"]["state"], "skipped");
    assert_eq!(after_st["deps"]["root_cause"]["job_id"], bad_id);
    assert_eq!(
        rig.wait_status(&clean_id, &["completed"]).await["status"],
        "completed"
    );
    assert_eq!(std::fs::read_to_string(&marker).unwrap().trim(), "cleaned");

    let prompt = Rig::recv_message(&mut rx).await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        rx.try_recv().is_err(),
        "fail_fast workflow must emit only one merged wake"
    );
    assert!(prompt.contains("Fail fast suite"), "{prompt}");
    assert!(
        prompt.contains(&format!("Failed: job {bad_id} [ff-bad] failed, exit 5.")),
        "{prompt}"
    );
    assert!(prompt.contains("on the failed job only."), "{prompt}");
}

#[tokio::test]
async fn atomic_workflow_admission_idempotent_retry_and_validation_fences() {
    let rig = Rig::new().await;
    let executed = rig.dir.path().join("must-not-run");

    // 1. Atomic rollback: invalid step 2 inside workflow rolls back step 1 completely.
    let s1 = rig.shell(&format!("echo ran > '{}'", executed.display()), "atomic-1");
    let mut s2 = rig.shell("echo 2", "atomic-2");
    s2.after = vec![DepSpec::pinned_run(
        agent_job_relay::core::id(),
        agent_job_relay::core::id(),
        Trigger::Completed,
    )];
    assert!(
        ipc::call(
            &rig.config,
            Request::StartBatch {
                specs: vec![s1, s2],
                workflow: Some(WorkflowSpec {
                    title: Some("Broken wf".into()),
                    ..Default::default()
                }),
            }
        )
        .await
        .is_err()
    );
    assert!(!executed.exists());
    let listed = rig
        .call(Request::List {
            session_key: None,
            same_chat: false,
            after: 0,
            limit: 20,
        })
        .await;
    assert!(listed["jobs"].as_array().unwrap().is_empty());

    // 2. Idempotent workflow retry returns identical workflow_id and job/run IDs without re-running.
    let count_file = rig.dir.path().join("idem-count");
    let w1 = rig.shell(&format!("printf x >> '{}'", count_file.display()), "idem-1");
    let mut w2 = rig.shell(&format!("printf y >> '{}'", count_file.display()), "idem-2");
    w2.after = vec![DepSpec::batch_key("idem-1".into(), Trigger::Completed)];
    let wf_spec = WorkflowSpec {
        title: Some("Idem wf".into()),
        fail_fast: false,
        notify: NotifyMode::Workflow,
    };
    let first = rig
        .call(Request::StartBatch {
            specs: vec![w1.clone(), w2.clone()],
            workflow: Some(wf_spec.clone()),
        })
        .await;
    let wf_id = first["workflow"]["workflow_id"]
        .as_str()
        .unwrap()
        .to_owned();
    rig.wait_workflow_terminal(&wf_id).await;
    let retry = rig
        .call(Request::StartBatch {
            specs: vec![w1, w2],
            workflow: Some(wf_spec),
        })
        .await;
    assert_eq!(retry["workflow"]["workflow_id"], wf_id);
    assert_eq!(
        retry["results"][0]["result"]["job"]["job_id"],
        first["results"][0]["result"]["job"]["job_id"]
    );
    assert_eq!(
        retry["results"][1]["result"]["job"]["job_id"],
        first["results"][1]["result"]["job"]["job_id"]
    );
    assert_eq!(std::fs::read_to_string(&count_file).unwrap(), "xy");

    // 3. Reject after.key on single Start, duplicate after edges, after_join=any with empty after,
    //    and depth > MAX_DEPTH (16).
    let mut bad_single = rig.shell("echo no", "bad-key");
    bad_single.after = vec![DepSpec::batch_key("idem-1".into(), Trigger::Completed)];
    assert!(
        ipc::call(&rig.config, Request::Start { spec: bad_single })
            .await
            .is_err()
    );

    let mut bad_join = rig.shell("echo no", "bad-join");
    bad_join.after_join = JoinMode::Any;
    assert!(
        ipc::call(&rig.config, Request::Start { spec: bad_join })
            .await
            .is_err()
    );

    let j1 = first["results"][0]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let r1 = first["results"][0]["result"]["job"]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut dup_dep = rig.shell("echo no", "dup-dep");
    dup_dep.after = vec![
        DepSpec::pinned_run(j1.clone(), r1.clone(), Trigger::Completed),
        DepSpec::pinned_run(j1.clone(), r1.clone(), Trigger::Terminal),
    ];
    assert!(
        ipc::call(&rig.config, Request::Start { spec: dup_dep })
            .await
            .is_err()
    );

    // Chain 16 hops deep succeeds; 17th hop fails depth limit.
    let mut prev_j = j1;
    let mut prev_r = r1;
    for hop in 1..=16 {
        let mut s = rig.shell("true", &format!("hop-{hop}"));
        s.after = vec![DepSpec::pinned_run(prev_j, prev_r, Trigger::Completed)];
        let res = rig.call(Request::Start { spec: s }).await;
        prev_j = res["job"]["job_id"].as_str().unwrap().to_owned();
        prev_r = res["job"]["run_id"].as_str().unwrap().to_owned();
    }
    let mut hop17 = rig.shell("true", "hop-17");
    hop17.after = vec![DepSpec::pinned_run(prev_j, prev_r, Trigger::Completed)];
    let err = ipc::call(&rig.config, Request::Start { spec: hop17 })
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("depth limit"), "{err}");

    // 4. Reject nested after inside remote.intent.spec.
    let (_rs, target_id, transport) = init_remote(&rig.dir);
    let mut nested_remote = rig.shell("unused", "bad-nested");
    let mut inner = rig.shell("true", "inner");
    inner.idempotency_key = None;
    inner.after = vec![DepSpec::pinned_run(
        agent_job_relay::core::id(),
        agent_job_relay::core::id(),
        Trigger::Completed,
    )];
    nested_remote.command = CommandSpec::Remote {
        remote: Box::new(RemoteSpec {
            target_id,
            transport,
            intent: Intent::Launch {
                spec: Box::new(inner),
            },
        }),
    };
    assert!(
        ipc::call(
            &rig.config,
            Request::Start {
                spec: nested_remote
            }
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn workflow_stop_cancels_waiting_handlers_and_preserves_archive_and_restore_fencing() {
    let rig = Rig::new().await;
    let session = rig.register_inbox("wf-stop-silent").await;
    let cleanup_ran = rig.dir.path().join("cleanup-must-not-run");

    let mut run_step = rig.shell("sleep 30", "stop-run");
    run_step.session = Some(session.clone());
    let mut cleanup_step = rig.shell(
        &format!("echo ran > '{}'", cleanup_ran.display()),
        "stop-cleanup",
    );
    cleanup_step.session = Some(session.clone());
    cleanup_step.after = vec![DepSpec::batch_key("stop-run".into(), Trigger::Terminal)];

    let submitted = rig
        .call(Request::StartBatch {
            specs: vec![run_step, cleanup_step],
            workflow: Some(WorkflowSpec {
                title: Some("Abortable wf".into()),
                fail_fast: false,
                notify: NotifyMode::Workflow,
            }),
        })
        .await;
    let wf_id = submitted["workflow"]["workflow_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let run_id = submitted["results"][0]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    rig.wait_status(&run_id, &["running"]).await;

    // Silent workflow stop cancels waiting `on: terminal` handler first and sends no notification.
    let stopped = rig
        .call(Request::StopWorkflow {
            workflow_id: wf_id.clone(),
            grace_seconds: 1,
            notify: false,
        })
        .await;
    assert_eq!(stopped["workflow_id"], wf_id);
    let done = rig.wait_workflow_terminal(&wf_id).await;
    assert_eq!(done["workflow"]["status"], "cancelled", "{done}");
    assert!(
        !cleanup_ran.exists(),
        "explicit workflow stop must cancel waiting terminal handlers"
    );
    tokio::time::sleep(Duration::from_millis(250)).await;
    let inbox = rig
        .call(Request::Inbox {
            session_key: session,
            after: 0,
            limit: 10,
        })
        .await;
    assert!(inbox["messages"].as_array().unwrap().is_empty());

    // Archive settled workflow members -> inspect_workflow stays intact across cold snapshots.
    let store = Store::new(rig.config.clone());
    store
        .data_policy(
            Some(Policy {
                archive_after_days: 0,
                ..Default::default()
            }),
            true,
        )
        .await
        .unwrap();
    store.maintain(true).await.unwrap();
    let cold_wf = rig
        .call(Request::InspectWorkflow {
            workflow_id: wf_id.clone(),
        })
        .await;
    assert_eq!(cold_wf["workflow"]["status"], "cancelled");
    assert_eq!(cold_wf["steps"].as_array().unwrap().len(), 2);

    // Backup while a new workflow is running -> restore fences waiting nodes & running workflow!
    let mut live_a = rig.shell("sleep 30", "restore-a");
    live_a.timeout_seconds = Some(60);
    let mut live_b = rig.shell("echo must-not-run", "restore-b");
    live_b.after = vec![DepSpec::batch_key("restore-a".into(), Trigger::Terminal)];
    let live = rig
        .call(Request::StartBatch {
            specs: vec![live_a, live_b],
            workflow: Some(WorkflowSpec {
                title: Some("Restored wf".into()),
                ..Default::default()
            }),
        })
        .await;
    let live_wf = live["workflow"]["workflow_id"].as_str().unwrap().to_owned();
    let live_a_id = live["results"][0]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_owned();
    rig.wait_status(&live_a_id, &["running"]).await;

    let backup = store.backup().await.unwrap();
    let restored_root = rig.dir.path().join("restored-state");
    agent_job_relay::maintenance::restore(
        backup["path"].as_str().unwrap().into(),
        restored_root.clone(),
    )
    .await
    .unwrap();
    let restored_store = Store::readonly(Config::new(Some(restored_root)).unwrap());
    let restored_wf = restored_store
        .inspect_workflow(live_wf.clone())
        .await
        .unwrap();
    assert_eq!(restored_wf["workflow"]["status"], "cancelled");
    assert_eq!(restored_wf["steps"][0]["status"], "orphaned");
    assert_eq!(restored_wf["steps"][1]["status"], "orphaned");
    assert_eq!(restored_wf["steps"][1]["state"], "cancelled");

    // Clean up live workflow before drop.
    rig.call(Request::StopWorkflow {
        workflow_id: live_wf,
        grace_seconds: 0,
        notify: false,
    })
    .await;
}

#[tokio::test]
async fn cli_and_mcp_workflow_end_to_end_multi_after_inspect_and_stop() {
    let rig = Rig::new().await;
    let out_file = rig.dir.path().join("cli-join.txt");

    // 1. CLI start with repeatable --after A:rA --after B:rB --after-join all
    let p1 = rig.cli(&["start", "--no-notify", "--", "/bin/true"]);
    assert!(
        p1.status.success(),
        "{}",
        String::from_utf8_lossy(&p1.stderr)
    );
    let j1: Value = serde_json::from_slice(&p1.stdout).unwrap();
    let p2 = rig.cli(&["start", "--no-notify", "--", "/bin/true"]);
    assert!(
        p2.status.success(),
        "{}",
        String::from_utf8_lossy(&p2.stderr)
    );
    let j2: Value = serde_json::from_slice(&p2.stdout).unwrap();
    let pair1 = format!(
        "{}:{}",
        j1["job"]["job_id"].as_str().unwrap(),
        j1["job"]["run_id"].as_str().unwrap()
    );
    let pair2 = format!(
        "{}:{}",
        j2["job"]["job_id"].as_str().unwrap(),
        j2["job"]["run_id"].as_str().unwrap()
    );
    let joined = rig.cli(&[
        "start",
        "--after",
        &pair1,
        "--after",
        &pair2,
        "--after-join",
        "all",
        "--shell",
        &format!("printf joined > '{}'", out_file.display()),
    ]);
    assert!(
        joined.status.success(),
        "{}",
        String::from_utf8_lossy(&joined.stderr)
    );
    let j3: Value = serde_json::from_slice(&joined.stdout).unwrap();
    let j3_id = j3["job"]["job_id"].as_str().unwrap();
    assert_eq!(
        rig.wait_status(j3_id, &["completed"]).await["status"],
        "completed"
    );
    assert_eq!(std::fs::read_to_string(&out_file).unwrap(), "joined");

    // 2. CLI start-batch --workflow + CLI inspect --workflow --json --compact + CLI stop --workflow
    let batch_path = rig.dir.path().join("wf.json");
    std::fs::write(
        &batch_path,
        serde_json::to_vec(&json!([
            {"idempotency_key":"cli-wf-1","cwd":rig.dir.path(),"command":{"kind":"shell","interpreter":"/bin/sh","script":"sleep 30"}},
            {"idempotency_key":"cli-wf-2","cwd":rig.dir.path(),"command":{"kind":"exec","program":"/bin/true"},"after":[{"key":"cli-wf-1"}]}
        ]))
        .unwrap(),
    )
    .unwrap();
    let started = rig.cli(&[
        "start-batch",
        "--file",
        batch_path.to_str().unwrap(),
        "--workflow",
        "--workflow-title",
        "CLI WF",
        "--fail-fast",
    ]);
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    let started_v: Value = serde_json::from_slice(&started.stdout).unwrap();
    let cli_wf_id = started_v["workflow"]["workflow_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(started_v["workflow"]["fail_fast"], true);

    let inspected = rig.cli(&["inspect", "--workflow", &cli_wf_id, "--json", "--compact"]);
    assert!(
        inspected.status.success(),
        "{}",
        String::from_utf8_lossy(&inspected.stderr)
    );
    let inspected_v: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    assert_eq!(inspected_v["workflow"]["title"], "CLI WF");
    assert_eq!(inspected_v["steps"].as_array().unwrap().len(), 2);

    let stopped = rig.cli(&[
        "stop",
        "--workflow",
        &cli_wf_id,
        "--grace",
        "0",
        "--no-notify",
    ]);
    assert!(
        stopped.status.success(),
        "{}",
        String::from_utf8_lossy(&stopped.stderr)
    );
    assert_eq!(
        rig.wait_workflow_terminal(&cli_wf_id).await["workflow"]["status"],
        "cancelled"
    );

    // 3. Real stdio MCP: job_start_batch(workflow) compact hoisted receipt + job_inspect(workflow_id) + job_stop(workflow_id)
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_agent-job-relay"))
        .arg("--state-dir")
        .arg(&rig.config.root)
        .args(["mcp", "--shared-host"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    async fn mcp_rpc(
        stdin: &mut tokio::process::ChildStdin,
        lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
        id: u64,
        method: &str,
        params: Value,
    ) -> Value {
        let msg = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        stdin
            .write_all(format!("{msg}\n").as_bytes())
            .await
            .unwrap();
        stdin.flush().await.unwrap();
        let line = lines.next_line().await.unwrap().unwrap();
        serde_json::from_str(&line).unwrap()
    }
    let _ = mcp_rpc(
        &mut stdin,
        &mut lines,
        1,
        "initialize",
        json!({"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"1"}}),
    )
    .await;
    stdin
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .await
        .unwrap();
    stdin.flush().await.unwrap();

    let batch_res = mcp_rpc(
        &mut stdin,
        &mut lines,
        2,
        "tools/call",
        json!({
            "name": "job_start_batch",
            "arguments": {
                "workflow": {"title": "MCP DAG"},
                "specs": [
                    {"idempotency_key":"mcp-dag-1","cwd":rig.dir.path(),"command":{"kind":"shell","interpreter":"/bin/sh","script":"sleep 30"}},
                    {"idempotency_key":"mcp-dag-2","cwd":rig.dir.path(),"command":{"kind":"exec","program":"/bin/true"},"after":[{"key":"mcp-dag-1"}]}
                ]
            }
        }),
    )
    .await;
    assert_ne!(batch_res["result"]["isError"], true, "{batch_res}");
    let batch_body: Value =
        serde_json::from_str(batch_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let mcp_wf = batch_body["workflow"]["workflow_id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Compact workflow receipt hoists `wake` once at top-level instead of repeating per step.
    assert!(batch_body.get("wake").is_some());
    assert!(batch_body["results"][0]["result"].get("wake").is_none());
    assert!(batch_body["results"][1]["result"].get("wake").is_none());

    let wf_inspect = mcp_rpc(
        &mut stdin,
        &mut lines,
        3,
        "tools/call",
        json!({"name": "job_inspect", "arguments": {"workflow_id": mcp_wf}}),
    )
    .await;
    assert_ne!(wf_inspect["result"]["isError"], true, "{wf_inspect}");
    let wf_body: Value =
        serde_json::from_str(wf_inspect["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(wf_body["workflow"]["title"], "MCP DAG");
    assert_eq!(wf_body["steps"].as_array().unwrap().len(), 2);

    let wf_stop = mcp_rpc(
        &mut stdin,
        &mut lines,
        4,
        "tools/call",
        json!({"name": "job_stop", "arguments": {"workflow_id": mcp_wf, "grace_seconds": 0, "notify": false}}),
    )
    .await;
    assert_ne!(wf_stop["result"]["isError"], true, "{wf_stop}");
    assert_eq!(
        rig.wait_workflow_terminal(&mcp_wf).await["workflow"]["status"],
        "cancelled"
    );
    drop(stdin);
    let _ = child.wait().await;
}
