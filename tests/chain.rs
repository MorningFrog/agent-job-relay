#![cfg(any(target_os = "linux", windows))]
mod common;
#[cfg(windows)]
#[path = "common/windows.rs"]
mod windows_fixture;

use agent_job_relay::{
    batch,
    chain::{AfterSpec, LinkState, MAX_DEPTH, Trigger},
    config::Config,
    core::*,
    ipc::{self, Request},
    maintenance,
    remote::{Intent, RemoteSpec, Transport, initialize},
    session::{Adapter, Registration},
    storage::Store,
};
use serde_json::Value;
#[cfg(not(windows))]
use std::process::Child;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
#[cfg(windows)]
use windows_fixture::{DaemonProcess as Child, launch_daemon};

const EXE: &str = env!("CARGO_BIN_EXE_agent-job-relay");

struct Rig {
    dir: tempfile::TempDir,
    config: Config,
    store: Store,
    daemon: Option<Child>,
}
impl Rig {
    async fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("chain-")
            .tempdir_in(common::root())
            .unwrap();
        let config = Config::new(Some(dir.path().join("state"))).unwrap();
        config.prepare().unwrap();
        let store = Store::new(config.clone());
        store.init().await.unwrap();
        let daemon_log = dir.path().join("daemon.log");
        #[cfg(not(windows))]
        let daemon = Some(
            Command::new(EXE)
                .args(["--state-dir"])
                .arg(&config.root)
                .arg("daemon")
                .env("AJR_WEB_UI", "off")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(std::fs::File::create(&daemon_log).unwrap())
                .spawn()
                .unwrap(),
        );
        #[cfg(windows)]
        let daemon = Some(launch_daemon(dir.path(), &config.root, true));
        let mut rig = Self {
            dir,
            config,
            store,
            daemon,
        };
        let daemon = rig.daemon.as_mut().unwrap();
        let ready = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                anyhow::ensure!(daemon.try_wait()?.is_none(), "daemon exited early");
                if ipc::call(&rig.config, Request::Doctor).await.is_ok() {
                    return Ok::<_, anyhow::Error>(());
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await;
        assert!(
            matches!(ready, Ok(Ok(()))),
            "chain fixture daemon failed readiness: {ready:?}\n{}",
            std::fs::read_to_string(daemon_log).unwrap_or_default()
        );
        rig
    }
    fn shell(&self, script: &str, key: &str) -> StartSpec {
        StartSpec {
            background_server: false,
            after: None,
            notify_terminal: true,
            title: Some(key.into()),
            command: CommandSpec::Shell {
                interpreter: "/bin/sh".into(),
                script: script.into(),
            },
            cwd: self.dir.path().to_path_buf(),
            env: BTreeMap::new(),
            timeout_seconds: Some(30),
            queue_timeout_seconds: None,
            session: None,
            idempotency_key: Some(key.into()),
            monitor_rules: vec![],
        }
    }
    fn remote_target(&self) -> (String, Transport) {
        let first = initialize(&self.config).unwrap();
        let target = first["target_id"].as_str().unwrap().into();
        (
            target,
            Transport {
                program: EXE.into(),
                args: vec![
                    "--state-dir".into(),
                    self.config.root.to_string_lossy().into(),
                    "remote".into(),
                    "serve".into(),
                ],
            },
        )
    }
    async fn register_inbox(&self, label: &str) -> String {
        self.store
            .register(Registration {
                agent_kind: "codex_cli".into(),
                session_id: format!("session-{label}"),
                instance_id: format!("inst-{label}"),
                host_id: "host-1".into(),
                adapter: Adapter::Inbox,
                endpoint: None,
                caller_thread_id: None,
                experimental: false,
                lease_seconds: 3600,
                renew_on_delivery: false,
            })
            .await
            .unwrap()
            .key
    }
    async fn call(&self, request: Request) -> Value {
        ipc::call(&self.config, request).await.unwrap()
    }
    async fn wait_terminal(&self, job_id: &str) -> Job {
        let until = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            let job = self.store.status(job_id.into()).await.unwrap();
            if job.status.is_terminal() {
                return job;
            }
            assert!(
                tokio::time::Instant::now() < until,
                "timed out waiting for {job_id}: {job:?}"
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }
    async fn wait_inbox(&self, session: &str, expected: usize) -> Vec<Value> {
        let until = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            let inbox = self.store.inbox(session.into(), 0, 50).await.unwrap();
            let items = inbox["messages"].as_array().unwrap().clone();
            if items.len() >= expected {
                return items;
            }
            assert!(
                tokio::time::Instant::now() < until,
                "timed out waiting for {expected} inbox items; got {items:?}"
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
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

#[cfg(unix)]
#[tokio::test]
async fn remote_task_chains_into_local_pull_with_single_wake_and_clean_ownership() {
    let remote = Rig::new().await;
    let origin = Rig::new().await;
    let (target_id, transport) = remote.remote_target();
    let session = origin.register_inbox("remote-pull").await;

    let remote_file = remote.dir.path().join("remote-artifact.txt");
    let local_file = origin.dir.path().join("pulled-artifact.txt");

    let mut step1 = origin.shell("unused", "remote-train");
    step1.session = Some(session.clone());
    step1.notify_terminal = false;
    step1.command = CommandSpec::Remote {
        remote: Box::new(RemoteSpec {
            target_id: target_id.clone(),
            transport,
            intent: Intent::Launch {
                spec: Box::new(StartSpec {
                    background_server: false,
                    after: None,
                    notify_terminal: true,
                    title: Some("remote-workload".into()),
                    command: CommandSpec::Shell {
                        interpreter: "/bin/sh".into(),
                        script: format!("printf 'checkpoint-ok' > '{}'", remote_file.display()),
                    },
                    cwd: remote.dir.path().to_path_buf(),
                    env: BTreeMap::new(),
                    timeout_seconds: Some(25),
                    queue_timeout_seconds: None,
                    session: None,
                    idempotency_key: None,
                    monitor_rules: vec![],
                }),
            },
        }),
    };

    let mut step2 = origin.shell(
        &format!("cp '{}' '{}'", remote_file.display(), local_file.display()),
        "local-pull",
    );
    step2.session = Some(session.clone());
    step2.after = Some(AfterSpec::batch_key(
        "remote-train".into(),
        Trigger::Completed,
    ));

    let batch = origin
        .call(Request::StartBatch {
            specs: vec![step1, step2],
        })
        .await;
    assert_eq!(batch["accepted"], 2, "{batch}");
    let remote_job_id = batch["results"][0]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_string();
    let remote_run_id = batch["results"][0]["result"]["job"]["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    let pull_job_id = batch["results"][1]["result"]["job"]["job_id"]
        .as_str()
        .unwrap()
        .to_string();

    // At admission, step 1 is remote and step 2 is local waiting on step 1.
    assert_eq!(
        batch["results"][0]["result"]["job"]["command"]["kind"],
        "remote"
    );
    assert_eq!(
        batch["results"][1]["result"]["job"]["command"]["kind"],
        "shell"
    );
    assert_eq!(
        batch["results"][1]["result"]["job"]["chain"]["after_job_id"],
        remote_job_id
    );
    assert_eq!(batch["results"][1]["result"]["job"]["chain"]["depth"], 1);

    let pull = origin.wait_terminal(&pull_job_id).await;
    assert_eq!(pull.status, JobState::Completed, "{pull:?}");
    assert_eq!(
        std::fs::read_to_string(&local_file).unwrap(),
        "checkpoint-ok"
    );

    let upstream = origin.store.status(remote_job_id.clone()).await.unwrap();
    assert_eq!(upstream.status, JobState::Completed);

    // Inspect confirms bidirectional chain links and ready_at metadata.
    let inspect_up = origin
        .store
        .inspect(Some(remote_job_id.clone()), None, 1)
        .await
        .unwrap();
    assert_eq!(inspect_up["downstream"].as_array().unwrap().len(), 1);
    assert_eq!(inspect_up["downstream"][0]["job_id"], pull_job_id);
    assert_eq!(inspect_up["downstream"][0]["state"], "satisfied");

    let inspect_pull = origin
        .store
        .inspect(Some(pull_job_id.clone()), None, 1)
        .await
        .unwrap();
    assert_eq!(inspect_pull["job"]["chain"]["state"], "satisfied");
    assert_eq!(inspect_pull["job"]["chain"]["after_run_id"], remote_run_id);
    assert!(inspect_pull["job"]["chain"]["ready_at"].is_i64());
    assert!(
        inspect_pull["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "chain_ready")
    );

    // Only one terminal notification wakes the bound session (the downstream pull).
    let notifications = origin.wait_inbox(&session, 1).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    let all = origin.store.inbox(session, 0, 50).await.unwrap()["messages"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(notifications[0]["job_id"], pull_job_id);
}

#[cfg(unix)]
#[tokio::test]
async fn nested_chains_branching_trees_late_extension_and_idempotent_batch_retry() {
    let rig = Rig::new().await;
    let trace = rig.dir.path().join("trace.log");
    let append = |label: &str| format!("printf '{label}\\n' >> '{}'", trace.display());

    // Nested chain: a -> b -> c -> d, plus sibling sub-chain a -> e -> f.
    let a = rig.shell(&append("a"), "step-a");
    let mut b = rig.shell(&append("b"), "step-b");
    b.after = Some(AfterSpec::batch_key("step-a".into(), Trigger::Completed));
    let mut c = rig.shell(&append("c"), "step-c");
    c.after = Some(AfterSpec::batch_key("step-b".into(), Trigger::Completed));
    let mut d = rig.shell(&append("d"), "step-d");
    d.after = Some(AfterSpec::batch_key("step-c".into(), Trigger::Completed));
    let mut e = rig.shell(&append("e"), "step-e");
    e.after = Some(AfterSpec::batch_key("step-a".into(), Trigger::Completed));
    let mut f = rig.shell(&append("f"), "step-f");
    f.after = Some(AfterSpec::batch_key("step-e".into(), Trigger::Completed));

    let specs = vec![a, b, c, d, e, f];
    let first = rig
        .call(Request::StartBatch {
            specs: specs.clone(),
        })
        .await;
    assert_eq!(first["accepted"], 6, "{first}");

    let ids: Vec<(String, String)> = (0..6)
        .map(|i| {
            (
                first["results"][i]["result"]["job"]["job_id"]
                    .as_str()
                    .unwrap()
                    .to_string(),
                first["results"][i]["result"]["job"]["run_id"]
                    .as_str()
                    .unwrap()
                    .to_string(),
            )
        })
        .collect();
    assert_eq!(first["results"][1]["result"]["job"]["chain"]["depth"], 1);
    assert_eq!(first["results"][2]["result"]["job"]["chain"]["depth"], 2);
    assert_eq!(first["results"][3]["result"]["job"]["chain"]["depth"], 3);
    assert_eq!(first["results"][4]["result"]["job"]["chain"]["depth"], 1);
    assert_eq!(first["results"][5]["result"]["job"]["chain"]["depth"], 2);
    for i in 1..6 {
        assert_eq!(
            first["results"][i]["result"]["job"]["chain"]["root_job_id"],
            ids[0].0
        );
    }

    let d_done = rig.wait_terminal(&ids[3].0).await;
    let f_done = rig.wait_terminal(&ids[5].0).await;
    assert_eq!(d_done.status, JobState::Completed);
    assert_eq!(f_done.status, JobState::Completed);

    // Execution order respects every chain link.
    let lines: Vec<String> = std::fs::read_to_string(&trace)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let pos = |name: &str| lines.iter().position(|l| l == name).unwrap();
    assert!(pos("a") < pos("b") && pos("b") < pos("c") && pos("c") < pos("d"));
    assert!(pos("a") < pos("e") && pos("e") < pos("f"));

    // Retrying the exact same nested batch is 100% idempotent even after completion.
    let retried = rig.call(Request::StartBatch { specs }).await;
    assert_eq!(retried["accepted"], 6);
    for (i, (job_id, run_id)) in ids.iter().enumerate() {
        assert_eq!(retried["results"][i]["result"]["job"]["job_id"], *job_id);
        assert_eq!(retried["results"][i]["result"]["job"]["run_id"], *run_id);
    }

    // Extending an already-completed leaf starts immediately as satisfied at depth 4.
    let mut g = rig.shell(&append("g"), "step-g");
    g.after = Some(AfterSpec::pinned_run(
        ids[3].0.clone(),
        ids[3].1.clone(),
        Trigger::Completed,
    ));
    let g_res = rig.call(Request::Start { spec: g }).await;
    let g_id = g_res["job"]["job_id"].as_str().unwrap().to_string();
    assert_eq!(g_res["job"]["chain"]["depth"], 4);
    assert_eq!(g_res["job"]["chain"]["root_job_id"], ids[0].0);
    assert_eq!(g_res["job"]["chain"]["state"], "satisfied");
    assert_eq!(rig.wait_terminal(&g_id).await.status, JobState::Completed);
    assert!(std::fs::read_to_string(&trace).unwrap().contains("g\n"));
}

#[cfg(unix)]
#[tokio::test]
async fn nested_error_propagation_preserves_root_cause_skips_descendants_and_runs_failure_handlers()
{
    let rig = Rig::new().await;
    let session = rig.register_inbox("error-prop").await;
    let touched = rig.dir.path().join("must-not-run.txt");
    let recovery = rig.dir.path().join("recovery.txt");
    let cleanup = rig.dir.path().join("cleanup.txt");

    // Root fails with exit code 7.
    let mut a = rig.shell("exit 7", "root-fail");
    a.session = Some(session.clone());
    a.notify_terminal = false;

    // 3-level nested chain waiting on completion: A -> B -> C -> D (only D notifies).
    let mut b = rig.shell(&format!("echo b > '{}'", touched.display()), "mid-b");
    b.session = Some(session.clone());
    b.notify_terminal = false;
    b.after = Some(AfterSpec::batch_key("root-fail".into(), Trigger::Completed));

    let mut c = rig.shell(&format!("echo c > '{}'", touched.display()), "mid-c");
    c.session = Some(session.clone());
    c.notify_terminal = false;
    c.after = Some(AfterSpec::batch_key("mid-b".into(), Trigger::Completed));

    let mut d = rig.shell(&format!("echo d > '{}'", touched.display()), "leaf-d");
    d.session = Some(session.clone());
    d.notify_terminal = true;
    d.after = Some(AfterSpec::batch_key("mid-c".into(), Trigger::Completed));

    // Failure recovery sub-chain: A -(failed)-> E -(completed)-> F
    let mut e = rig.shell(
        &format!("printf 'recovered:' > '{}'", recovery.display()),
        "on-fail-e",
    );
    e.after = Some(AfterSpec::batch_key("root-fail".into(), Trigger::Failed));

    let mut f = rig.shell(
        &format!("printf 'done' >> '{}'", recovery.display()),
        "after-recovery-f",
    );
    f.after = Some(AfterSpec::batch_key("on-fail-e".into(), Trigger::Completed));

    // Always-run cleanup: A -(terminal)-> cleanup
    let mut clean = rig.shell(
        &format!("printf 'cleaned' > '{}'", cleanup.display()),
        "always-clean",
    );
    clean.after = Some(AfterSpec::batch_key("root-fail".into(), Trigger::Terminal));

    let batch = rig
        .call(Request::StartBatch {
            specs: vec![a, b, c, d, e, f, clean],
        })
        .await;
    assert_eq!(batch["accepted"], 7, "{batch}");
    let id_at = |i: usize| {
        batch["results"][i]["result"]["job"]["job_id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let run_at = |i: usize| {
        batch["results"][i]["result"]["job"]["run_id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (a_id, a_run) = (id_at(0), run_at(0));
    let (b_id, c_id, d_id, f_id, clean_id) = (id_at(1), id_at(2), id_at(3), id_at(5), id_at(6));

    let d_job = rig.wait_terminal(&d_id).await;
    let f_job = rig.wait_terminal(&f_id).await;
    let clean_job = rig.wait_terminal(&clean_id).await;

    // B, C, D never launched and are atomically skipped with propagated root_cause = A (exit 7).
    assert!(
        !touched.exists(),
        "skipped downstream commands must never execute"
    );
    for (job_id, expected_parent, expected_depth) in [
        (&b_id, &a_id, 1u32),
        (&c_id, &b_id, 2u32),
        (&d_id, &c_id, 3u32),
    ] {
        let j = rig.store.status(job_id.clone()).await.unwrap();
        assert_eq!(j.status, JobState::Cancelled);
        assert!(j.run.started_at.is_none());
        let chain = j.chain.as_ref().unwrap();
        assert_eq!(chain.state, LinkState::Skipped);
        assert_eq!(chain.depth, expected_depth);
        assert_eq!(chain.after_job_id, *expected_parent);
        assert_eq!(chain.root_job_id, a_id);
        let root = chain.root_cause.as_ref().unwrap();
        assert_eq!(root.job_id, a_id);
        assert_eq!(root.run_id, a_run);
        assert_eq!(root.status, JobState::Failed);
        assert_eq!(root.exit_code, Some(7));
    }
    assert!(
        d_job.detail.as_deref().unwrap_or("").contains(&a_id)
            && d_job
                .detail
                .as_deref()
                .unwrap_or("")
                .contains("exit code 7"),
        "leaf detail must surface root cause: {:?}",
        d_job.detail
    );

    // Recovery sub-chain and terminal cleanup both executed cleanly.
    assert_eq!(f_job.status, JobState::Completed);
    assert_eq!(clean_job.status, JobState::Completed);
    assert_eq!(
        std::fs::read_to_string(&recovery).unwrap(),
        "recovered:done"
    );
    assert_eq!(std::fs::read_to_string(&cleanup).unwrap(), "cleaned");

    // Exactly 1 notification arrived (from leaf D), and D's terminal event carries root_cause = A.
    let inbox = rig.wait_inbox(&session, 1).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    let all = rig.store.inbox(session, 0, 50).await.unwrap()["messages"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(inbox[0]["job_id"], d_id);
    assert_eq!(inbox[0]["kind"], "cancelled");
    let d_events = rig.store.events(d_id.clone(), 0, 20).await.unwrap();
    let term_event = d_events.iter().find(|e| e.kind == "cancelled").unwrap();
    assert_eq!(term_event.payload["chain"]["state"], "skipped");
    assert_eq!(term_event.payload["chain"]["root_cause"]["job_id"], a_id);
    assert_eq!(
        term_event.payload["chain"]["root_cause"]["status"],
        "failed"
    );
    assert_eq!(term_event.payload["chain"]["root_cause"]["exit_code"], 7);

    // Late submission chaining onto skipped C rejects with propagated root cause A.
    let mut late = rig.shell("echo late", "late-after-skipped");
    late.after = Some(AfterSpec::pinned_run(
        c_id.clone(),
        run_at(2),
        Trigger::Completed,
    ));
    let err = rig.store.start(late).await.unwrap_err().to_string();
    assert!(
        err.contains(&a_id) && err.contains("exit code 7"),
        "late admission error should include propagated root cause: {err}"
    );
}

#[tokio::test]
async fn chain_validation_depth_limit_batch_rejection_propagation_and_orphan_safety() {
    let dir = tempfile::Builder::new()
        .prefix("chain-unit-")
        .tempdir_in(common::root())
        .unwrap();
    let config = Config::new(Some(dir.path().join("state"))).unwrap();
    config.prepare().unwrap();
    let store = Store::new(config);
    store.init().await.unwrap();

    let make = |key: &str| StartSpec {
        background_server: false,
        after: None,
        notify_terminal: true,
        title: Some(key.into()),
        command: CommandSpec::Exec {
            program: "never-execute".into(),
            args: vec![],
        },
        cwd: dir.path().to_path_buf(),
        env: BTreeMap::new(),
        timeout_seconds: None,
        queue_timeout_seconds: None,
        session: None,
        idempotency_key: Some(key.into()),
        monitor_rules: vec![],
    };

    // 1. Disallow after.key on single job_start.
    let mut bad_single = make("bad-single");
    bad_single.after = Some(AfterSpec::batch_key("other".into(), Trigger::Completed));
    assert!(
        store
            .start(bad_single)
            .await
            .unwrap_err()
            .to_string()
            .contains("start_batch")
    );

    // 2. Disallow forward/unknown after.key in batch::validate before admitting anything.
    let mut fwd = make("first");
    fwd.after = Some(AfterSpec::batch_key("second".into(), Trigger::Completed));
    let second = make("second");
    assert!(
        batch::submit(&store, vec![fwd, second])
            .await
            .unwrap_err()
            .to_string()
            .contains("earlier item")
    );

    // 3. Disallow nested after / notify_terminal=false inside remote.intent.spec.
    let mut nested_remote = make("nested-remote");
    let mut inner = make("inner");
    inner.idempotency_key = None;
    inner.after = Some(AfterSpec::pinned_run(id(), id(), Trigger::Completed));
    nested_remote.command = CommandSpec::Remote {
        remote: Box::new(RemoteSpec {
            target_id: id(),
            transport: Transport {
                program: "ssh".into(),
                args: vec![],
            },
            intent: Intent::Launch {
                spec: Box::new(inner),
            },
        }),
    };
    assert!(
        store
            .start(nested_remote)
            .await
            .unwrap_err()
            .to_string()
            .contains("outer job spec")
    );

    // 4. Depth limit: root (0) + 16 chained hops = 17 jobs succeeds; 17th hop fails.
    let mut prev = store.start(make("depth-0")).await.unwrap();
    for hop in 1..=MAX_DEPTH {
        let mut next = make(&format!("depth-{hop}"));
        next.after = Some(AfterSpec::pinned_run(
            prev.job_id.clone(),
            prev.run_id.clone(),
            Trigger::Completed,
        ));
        prev = store.start(next).await.unwrap();
        assert_eq!(prev.chain.as_ref().unwrap().depth, hop);
    }
    let mut too_deep = make("depth-17");
    too_deep.after = Some(AfterSpec::pinned_run(
        prev.job_id.clone(),
        prev.run_id.clone(),
        Trigger::Completed,
    ));
    assert!(
        store
            .start(too_deep)
            .await
            .unwrap_err()
            .to_string()
            .contains("depth limit")
    );

    // 5. Batch admission error propagation: item 0 fails validation -> item 1 & 2 propagate error; unrelated item 3 succeeds.
    let mut bad_root = make("batch-bad-root");
    bad_root.command = CommandSpec::Exec {
        program: "".into(),
        args: vec![],
    };
    let mut child1 = make("batch-child-1");
    child1.after = Some(AfterSpec::batch_key(
        "batch-bad-root".into(),
        Trigger::Completed,
    ));
    let mut child2 = make("batch-child-2");
    child2.after = Some(AfterSpec::batch_key(
        "batch-child-1".into(),
        Trigger::Completed,
    ));
    let independent = make("batch-independent");
    let res = batch::submit(&store, vec![bad_root, child1, child2, independent])
        .await
        .unwrap();
    assert_eq!(res["accepted"], 1, "{res}");
    assert_eq!(res["rejected"], 3, "{res}");
    assert_eq!(res["results"][0]["accepted"], false);
    assert!(
        res["results"][1]["error"]
            .as_str()
            .unwrap()
            .contains("batch-bad-root")
    );
    assert!(
        res["results"][2]["error"]
            .as_str()
            .unwrap()
            .contains("batch-child-1")
    );
    assert_eq!(res["results"][3]["accepted"], true);

    // 6. Orphaned upstream skips both `completed` and `failed` children, triggers `terminal`.
    let orphan_root = store.start(make("orphan-root")).await.unwrap();
    let mut on_ok = make("orphan-child-ok");
    on_ok.after = Some(AfterSpec::pinned_run(
        orphan_root.job_id.clone(),
        orphan_root.run_id.clone(),
        Trigger::Completed,
    ));
    let mut on_fail = make("orphan-child-fail");
    on_fail.after = Some(AfterSpec::pinned_run(
        orphan_root.job_id.clone(),
        orphan_root.run_id.clone(),
        Trigger::Failed,
    ));
    let mut on_term = make("orphan-child-term");
    on_term.after = Some(AfterSpec::pinned_run(
        orphan_root.job_id.clone(),
        orphan_root.run_id.clone(),
        Trigger::Terminal,
    ));
    let ok_j = store.start(on_ok).await.unwrap();
    let fail_j = store.start(on_fail).await.unwrap();
    let term_j = store.start(on_term).await.unwrap();

    store
        .finish(
            orphan_root.job_id.clone(),
            "orphaned",
            None,
            None,
            "observation deadline reached".into(),
        )
        .await
        .unwrap();

    let ok_after = store.status(ok_j.job_id).await.unwrap();
    let fail_after = store.status(fail_j.job_id).await.unwrap();
    let term_after = store.status(term_j.job_id).await.unwrap();
    assert_eq!(ok_after.status, JobState::Cancelled);
    assert_eq!(ok_after.chain.as_ref().unwrap().state, LinkState::Skipped);
    assert_eq!(
        ok_after
            .chain
            .as_ref()
            .unwrap()
            .root_cause
            .as_ref()
            .unwrap()
            .status,
        JobState::Orphaned
    );
    assert_eq!(fail_after.status, JobState::Cancelled);
    assert_eq!(fail_after.chain.as_ref().unwrap().state, LinkState::Skipped);
    assert_eq!(term_after.status, JobState::Queued);
    assert_eq!(
        term_after.chain.as_ref().unwrap().state,
        LinkState::Satisfied
    );
}

#[tokio::test]
async fn manual_stop_isolation_silent_stop_batch_archive_and_backup_restore_fencing() {
    let dir = tempfile::Builder::new()
        .prefix("chain-life-")
        .tempdir_in(common::root())
        .unwrap();
    let config = Config::new(Some(dir.path().join("state"))).unwrap();
    config.prepare().unwrap();
    let store = Store::new(config);
    store.init().await.unwrap();

    let session = store
        .register(Registration {
            agent_kind: "codex_cli".into(),
            session_id: "life-session".into(),
            instance_id: "inst".into(),
            host_id: "host".into(),
            adapter: Adapter::Inbox,
            endpoint: None,
            caller_thread_id: None,
            experimental: false,
            lease_seconds: 3600,
            renew_on_delivery: false,
        })
        .await
        .unwrap()
        .key;

    let make = |key: &str| StartSpec {
        background_server: false,
        after: None,
        notify_terminal: true,
        title: Some(key.into()),
        command: CommandSpec::Exec {
            program: "never-execute".into(),
            args: vec![],
        },
        cwd: dir.path().to_path_buf(),
        env: BTreeMap::new(),
        timeout_seconds: None,
        queue_timeout_seconds: Some(60),
        session: Some(session.clone()),
        idempotency_key: Some(key.into()),
        monitor_rules: vec![],
    };

    // 1. Stopping middle job B cancels B and skips C while leaving root A untouched.
    let a = store.start(make("iso-a")).await.unwrap();
    let mut b_spec = make("iso-b");
    b_spec.after = Some(AfterSpec::pinned_run(
        a.job_id.clone(),
        a.run_id.clone(),
        Trigger::Completed,
    ));
    let b = store.start(b_spec).await.unwrap();
    let mut c_spec = make("iso-c");
    c_spec.after = Some(AfterSpec::pinned_run(
        b.job_id.clone(),
        b.run_id.clone(),
        Trigger::Completed,
    ));
    let c = store.start(c_spec).await.unwrap();

    store.stop(b.job_id.clone()).await.unwrap();
    assert_eq!(
        store.status(a.job_id.clone()).await.unwrap().status,
        JobState::Queued
    );
    let b_after = store.status(b.job_id.clone()).await.unwrap();
    let c_after = store.status(c.job_id.clone()).await.unwrap();
    assert_eq!(b_after.status, JobState::Cancelled);
    assert_eq!(b_after.chain.as_ref().unwrap().state, LinkState::Cancelled);
    assert_eq!(c_after.status, JobState::Cancelled);
    assert_eq!(c_after.chain.as_ref().unwrap().state, LinkState::Skipped);
    assert_eq!(
        c_after
            .chain
            .as_ref()
            .unwrap()
            .root_cause
            .as_ref()
            .unwrap()
            .job_id,
        b.job_id
    );

    // 2. Silent stop_batch([x, y], notify=false) silences both without leaking a child delivery.
    let x = store.start(make("silent-x")).await.unwrap();
    let mut y_spec = make("silent-y");
    y_spec.after = Some(AfterSpec::pinned_run(
        x.job_id.clone(),
        x.run_id.clone(),
        Trigger::Completed,
    ));
    let y = store.start(y_spec).await.unwrap();
    batch::stop(
        &store,
        vec![
            batch::SelectedRun {
                job_id: x.job_id.clone(),
                run_id: x.run_id.clone(),
            },
            batch::SelectedRun {
                job_id: y.job_id.clone(),
                run_id: y.run_id.clone(),
            },
        ],
        5,
        false,
    )
    .await
    .unwrap();
    assert_eq!(
        store
            .deliveries(Some(x.job_id.clone()), 0, 10)
            .await
            .unwrap()["deliveries"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        store
            .deliveries(Some(y.job_id.clone()), 0, 10)
            .await
            .unwrap()["deliveries"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // 3. Archive completed upstream + satisfied downstream: ready_at queue deadline validates,
    // downstream link stays queryable, and chaining onto archived upstream succeeds.
    store
        .finish(a.job_id.clone(), "completed", Some(0), None, "done".into())
        .await
        .unwrap();
    let mut d_spec = make("arch-d");
    d_spec.session = None;
    d_spec.after = Some(AfterSpec::pinned_run(
        a.job_id.clone(),
        a.run_id.clone(),
        Trigger::Completed,
    ));
    let d = store.start(d_spec).await.unwrap();
    store
        .finish(d.job_id.clone(), "completed", Some(0), None, "done".into())
        .await
        .unwrap();
    // Clear deliveries on `a` so `a` qualifies for archival, then archive both.
    let aid = a.job_id.clone();
    store
        .call(move |db| {
            db.execute(
                "UPDATE deliveries SET status='accepted_by_host' WHERE target_id IN (SELECT id FROM targets WHERE job_id=?)",
                [aid],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let p = maintenance::Policy {
        archive_after_days: 0,
        ..Default::default()
    };
    store.data_policy(Some(p), true).await.unwrap();
    store.maintain(true).await.unwrap();

    // Both `a` and `d` archived; inspect still preserves chain & downstream links.
    let inspect_a = store
        .inspect(Some(a.job_id.clone()), None, 1)
        .await
        .unwrap();
    assert!(
        inspect_a["downstream"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["job_id"] == d.job_id)
    );
    let inspect_d = store
        .inspect(Some(d.job_id.clone()), None, 1)
        .await
        .unwrap();
    assert_eq!(inspect_d["job"]["chain"]["after_job_id"], a.job_id);
    assert_eq!(inspect_d["job"]["chain"]["state"], "satisfied");

    // 4. Backup & restore fences waiting chains: even an `on: terminal` child becomes orphaned, not ready!
    let r1 = store.start(make("restore-root")).await.unwrap();
    let mut r2_spec = make("restore-child");
    r2_spec.after = Some(AfterSpec::pinned_run(
        r1.job_id.clone(),
        r1.run_id.clone(),
        Trigger::Terminal,
    ));
    let r2 = store.start(r2_spec).await.unwrap();
    let backup = store.backup().await.unwrap();
    let restored_dir = dir.path().join("restored-profile");
    maintenance::restore(
        PathBuf::from(backup["path"].as_str().unwrap()),
        restored_dir.clone(),
    )
    .await
    .unwrap();
    let restored = Store::new(Config::new(Some(restored_dir)).unwrap());
    restored.init().await.unwrap();
    let r1_restored = restored.status(r1.job_id).await.unwrap();
    let r2_restored = restored.status(r2.job_id.clone()).await.unwrap();
    assert_eq!(r1_restored.status, JobState::Orphaned);
    assert_eq!(r2_restored.status, JobState::Orphaned);
    assert_eq!(
        r2_restored.chain.as_ref().unwrap().state,
        LinkState::Cancelled
    );
    let events = restored.events(r2.job_id, 0, 20).await.unwrap();
    assert!(
        !events.iter().any(|e| e.kind == "chain_ready"),
        "backup restore must never emit chain_ready: {events:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn cli_start_after_and_no_notify_flags_chain_end_to_end() {
    let rig = Rig::new().await;
    let out = rig.dir.path().join("cli-chain.txt");

    let step1 = Command::new(EXE)
        .args(["--state-dir"])
        .arg(&rig.config.root)
        .args(["start", "--no-notify", "--shell"])
        .arg(format!("printf 'one-' > '{}'", out.display()))
        .output()
        .unwrap();
    assert!(
        step1.status.success(),
        "step1 failed: {}",
        String::from_utf8_lossy(&step1.stderr)
    );
    let j1: Value = serde_json::from_slice(&step1.stdout).unwrap();
    let id1 = j1["job"]["job_id"].as_str().unwrap();
    let run1 = j1["job"]["run_id"].as_str().unwrap();
    assert_eq!(j1["job"]["notify_terminal"], false);

    let step2 = Command::new(EXE)
        .args(["--state-dir"])
        .arg(&rig.config.root)
        .args([
            "start",
            "--after",
            &format!("{id1}:{run1}"),
            "--after-on",
            "completed",
            "--shell",
        ])
        .arg(format!("printf 'two' >> '{}'", out.display()))
        .output()
        .unwrap();
    assert!(
        step2.status.success(),
        "step2 failed: {}",
        String::from_utf8_lossy(&step2.stderr)
    );
    let j2: Value = serde_json::from_slice(&step2.stdout).unwrap();
    let id2 = j2["job"]["job_id"].as_str().unwrap();
    assert_eq!(j2["job"]["chain"]["after_job_id"], id1);

    let done = rig.wait_terminal(id2).await;
    assert_eq!(done.status, JobState::Completed);
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "one-two");

    // Doctor advertises job_chaining and max_chain_depth.
    let doc = rig.call(Request::Doctor).await;
    assert_eq!(doc["job_chaining"], true);
    assert_eq!(doc["max_chain_depth"], MAX_DEPTH);
}
