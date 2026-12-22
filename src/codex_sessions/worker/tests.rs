#[cfg(unix)]
use super::desktop::{desktop_socket_candidates, writer_lock_held};
use super::*;
use std::sync::{Arc, Mutex};

/// Simulated app-server peer: answers the verified protocol methods from
/// mutable state and records every write call for assertions.
struct Fake {
    thread: Value,
    goal: Option<Value>,
    quota: Result<Value, String>,
    hang_turn_start: bool,
    calls: Vec<(String, Value)>,
}

fn usage_thread(id: &str) -> Value {
    json!({
        "id": id, "sessionId": "s", "name": "task", "cwd": "/w",
        "originator": "Codex Desktop", "source": "vscode",
        "createdAt": 1_795_939_730_i64, "updatedAt": 1_796_111_954_i64,
        "status": {"type": "notLoaded"},
        "turns": [{"id": "turn-old", "status": "failed",
            "error": {"codexErrorInfo": "usageLimitExceeded"}}],
    })
}

fn quota_goal(id: &str) -> Value {
    json!({"threadId":id, "status":"usageLimited", "objective":"keep", "tokenBudget":500,
        "tokensUsed":400,"timeUsedSeconds":19,"createdAt":1_795_939_730_i64,"updatedAt":1_796_111_954_i64})
}

fn quota_response(account: &str, exhausted: bool, reset_secs: i64) -> Value {
    json!({
        "accountId": account,
        "ordinaryUsageAllowed": !exhausted,
        "rateLimits": {
            "limitId": "default",
            "rateLimitReachedType": if exhausted { json!("primary") } else { Value::Null },
            "primary": {"usedPercent": if exhausted { 100 } else { 10 },
                "resetsAt": reset_secs, "windowDurationMins": 300},
            "secondary": {"usedPercent": if exhausted { 100 } else { 20 },
                "resetsAt": reset_secs + 3600, "windowDurationMins": 10080},
        },
    })
}

async fn fake_server(stream: tokio::io::DuplexStream, fake: Arc<Mutex<Fake>>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (read, mut write) = tokio::io::split(stream);
    let mut lines = BufReader::new(read).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = request["method"].as_str().unwrap_or("").to_owned();
        let params = request["params"].clone();
        let id = request["id"].clone();
        let result = {
            let mut f = fake.lock().unwrap();
            match method.as_str() {
                "thread/list" => {
                    let mut summary = f.thread.clone();
                    summary["turns"] = json!([]);
                    Ok(json!({"data": [summary], "nextCursor": Value::Null}))
                }
                "thread/turns/list" => {
                    assert_eq!(params["itemsView"], "notLoaded");
                    let limit = params["limit"].as_u64().unwrap() as usize;
                    Ok(
                        json!({"data":f.thread["turns"].as_array().unwrap().iter().rev().take(limit).collect::<Vec<_>>() }),
                    )
                }
                "thread/goal/get" => Ok(json!({"goal": f.goal.clone().unwrap_or(Value::Null)})),
                "thread/read" => {
                    assert_eq!(
                        params["includeTurns"], false,
                        "full transcript would exceed the frame limit"
                    );
                    let mut summary = f.thread.clone();
                    summary["turns"] = json!([]);
                    Ok(json!({"thread":summary}))
                }
                "account/rateLimits/read" => f.quota.clone(),
                "thread/start" | "thread/resume" | "turn/start" | "thread/goal/set" => {
                    f.calls.push((method.clone(), params.clone()));
                    match method.as_str() {
                        "thread/resume" if f.thread["fixtureWriterHeld"] == true => Err(format!(
                            "thread {} already has an active writer",
                            params["threadId"].as_str().unwrap()
                        )),
                        "thread/start" => {
                            Ok(json!({"thread":{"id":crate::core::id(),"cwd":params["cwd"]}}))
                        }
                        "turn/start" => {
                            if f.hang_turn_start {
                                continue;
                            }
                            Ok(json!({"turn": {"id": "turn-new"}}))
                        }
                        "thread/goal/set"
                            if params["threadId"] == f.thread["id"] && f.goal.is_some() =>
                        {
                            // A user pause can reach the original host between its
                            // positive activation receipt and Relay's wake preflight.
                            let paused = f.thread["fixturePauseAfterActivation"] == true;
                            let goal = f.goal.as_mut().unwrap();
                            goal["status"] = params["status"].clone();
                            let receipt = json!({"goal":goal});
                            if paused {
                                goal["status"] = json!("paused");
                            }
                            Ok(receipt)
                        }
                        "thread/goal/set" => Ok(
                            json!({"goal": {"threadId":params["threadId"], "objective":params["objective"], "status": "active"}}),
                        ),
                        _ => Ok(json!({})),
                    }
                }
                _ => Ok(json!({})),
            }
        };
        let frame = match result {
            Ok(value) => json!({"id": id, "result": value}),
            Err(message) => json!({"id": id, "error": {"message": message}}),
        };
        let mut bytes = serde_json::to_vec(&frame).unwrap();
        bytes.push(b'\n');
        if write.write_all(&bytes).await.is_err() {
            return;
        }
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    store: crate::storage::Store,
    client: Client,
    fake: Arc<Mutex<Fake>>,
    rt: Runtime,
}

async fn fixture(thread: Value, goal: Option<Value>) -> Fixture {
    crate::platform::initialize();
    let root = std::path::Path::new(
        &std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo test workspace"),
    )
    .join(".tmp/codex-worker");
    std::fs::create_dir_all(&root).unwrap();
    let dir = tempfile::tempdir_in(root).unwrap();
    let config = crate::config::Config::new(Some(dir.path().join("state"))).unwrap();
    config.prepare().unwrap();
    let store = crate::storage::Store::new(config);
    store.init().await.unwrap();
    let codex_home = dir.path().join("codex-home");
    std::fs::create_dir_all(&codex_home).unwrap();
    let fake = Arc::new(Mutex::new(Fake {
        thread,
        goal,
        quota: Ok(quota_response(
            "acct",
            true,
            crate::core::now() / 1000 + 3600,
        )),
        hang_turn_start: false,
        calls: Vec::new(),
    }));
    let (client_end, server_end) = tokio::io::duplex(1_048_576);
    tokio::spawn(fake_server(server_end, fake.clone()));
    let client = Client::simulated(client_end, codex_home).await;
    store
        .call(move |db| {
            // Install and default recorded before the fixture thread's
            // createdAt so it inherits the enabled default rather than the
            // historical-session default.
            store::ensure_settings(db, 0)?;
            store::set_default(db, true, 1)
        })
        .await
        .unwrap();
    let rt = Runtime {
        interrupts: HashMap::new(),
        last_quota: None,
        quota_backoff: 30_000,
        next_scan: 0,
        scan_cursor: None,
        next_quota: 0,
        next_tick: 0,
        verify_deadline: HashMap::new(),
        desktop_temp_root: dir.path().to_path_buf(),
    };
    Fixture {
        _dir: dir,
        store,
        client,
        fake,
        rt,
    }
}

impl Fixture {
    async fn observe(&mut self) -> Observed {
        let summary = self.fake.lock().unwrap().thread.clone();
        observe(&self.store, &self.client, &mut self.rt, &summary)
            .await
            .unwrap()
    }
    async fn latest(&self) -> store::TaskRow {
        let thread = self.fake.lock().unwrap().thread["id"]
            .as_str()
            .unwrap()
            .to_owned();
        self.store
            .read(move |db| store::latest_task(db, &thread))
            .await
            .unwrap()
            .expect("resume task")
    }
    fn writes(&self, method: &str) -> Vec<Value> {
        self.fake
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|(m, _)| m == method)
            .map(|(_, p)| p.clone())
            .collect()
    }
    fn set_quota(&mut self, account: &str, exhausted: bool) {
        let reset = crate::core::now() / 1000 + if exhausted { 3600 } else { -3600 };
        let response = quota_response(account, exhausted, reset);
        self.fake.lock().unwrap().quota = Ok(response.clone());
        self.rt.last_quota = Some(super::super::parse_quota(&response));
    }
}

#[tokio::test]
async fn usage_limited_discovery_enqueues_and_quota_gates_until_reset_and_new_turn() {
    let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
    f.set_quota("acct", true);
    f.observe().await;
    let task = f.latest().await;
    assert_eq!(task.status, "waiting");
    assert_eq!(
        task.interruption_id,
        "11111111-1111-7111-8111-111111111111:turn:turn-old"
    );
    assert_eq!(task.mode, "normal");
    // Exhausted quota: nothing submits even after the recorded reset time.
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "waiting");
    assert!(f.writes("turn/start").is_empty());
    // A fresh positive quota read supersedes a stale future reset estimate.
    f.set_quota("acct", false);
    let future = crate::core::now() + 3_600_000;
    f.store
        .call(move |db| {
            db.execute(
                "UPDATE codex_resume_tasks SET earliest_resume_at=?1",
                [future],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    let task = f.latest().await;
    assert_eq!(task.status, "verifying");
    assert_eq!(task.resume_turn_id.as_deref(), Some("turn-new"));
    let starts = f.writes("turn/start");
    assert_eq!(starts.len(), 1);
    assert_eq!(
        starts[0]["threadId"],
        "11111111-1111-7111-8111-111111111111"
    );
    assert_eq!(
        starts[0]["input"][0]["text"],
        super::super::CONTINUE_INSTRUCTION
    );
    assert_eq!(
        f.writes("thread/resume")[0]["threadId"],
        "11111111-1111-7111-8111-111111111111"
    );
    // Success requires an observed new turn, not the submission itself.
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "verifying");
    {
        let mut fake = f.fake.lock().unwrap();
        fake.thread["status"] = json!({"type": "active", "activeFlags": []});
        fake.thread["turns"] = json!([
            {"id": "turn-old", "status": "failed", "error": {"codexErrorInfo": "usageLimitExceeded"}},
            {"id": "turn-new", "status": "inProgress"},
        ]);
    }
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "succeeded");
    assert_eq!(f.writes("turn/start").len(), 1);
}

#[tokio::test]
async fn goal_resume_restores_native_lifecycle_and_reschedules_reexhaustion() {
    let goal = quota_goal("22222222-2222-7222-8222-222222222222");
    let mut thread = usage_thread("22222222-2222-7222-8222-222222222222");
    thread["turns"] = json!([{"id":"turn-old","status":"failed"}]);
    let mut f = fixture(thread, Some(goal)).await;
    f.set_quota("acct", false);
    f.observe().await;
    let task = f.latest().await;
    assert_eq!(task.mode, "goal");
    assert_eq!(
        task.interruption_id,
        "22222222-2222-7222-8222-222222222222:goal:1796111954000"
    );
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "verifying");
    let sets = f.writes("thread/goal/set");
    assert_eq!(sets.len(), 1);
    // Status-only restore: objective, budget and usage are never sent.
    assert_eq!(
        sets[0],
        json!({"threadId": "22222222-2222-7222-8222-222222222222", "status": "active", "origin": "automatic"})
    );
    assert_eq!(f.writes("thread/resume")[0]["excludeTurns"], true);
    assert!(f.writes("turn/start").is_empty());
    // Goal active without executor activity is not success.
    assert_eq!(
        f.fake.lock().unwrap().goal.as_ref().unwrap()["status"],
        "active"
    );
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "verifying");
    // Native lifecycle active plus a new turn: verified success.
    {
        let mut fake = f.fake.lock().unwrap();
        fake.thread["status"] = json!({"type": "active", "activeFlags": []});
        fake.thread["turns"] = json!([{"id": "turn-goal", "status": "inProgress"}]);
    }
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "succeeded");
    // A later exhaustion is a new interruption once its turn has stopped.
    {
        let mut fake = f.fake.lock().unwrap();
        fake.thread["status"] = json!({"type":"systemError"});
        fake.thread["turns"] = json!([{"id":"reexhausted","status":"failed","error":{"codexErrorInfo":"usageLimitExceeded"}}]);
    }
    f.fake.lock().unwrap().goal =
        Some(json!({"status": "usageLimited", "updatedAt": 1_796_200_000_i64}));
    f.set_quota("acct", true);
    f.observe().await;
    let again = f.latest().await;
    assert_eq!(again.status, "waiting");
    assert_eq!(
        again.interruption_id,
        "22222222-2222-7222-8222-222222222222:goal:1796200000000"
    );
    assert_ne!(again.id, task.id);
}

#[tokio::test(start_paused = true)]
async fn unknown_turn_start_outcome_reconciles_without_resubmitting() {
    let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
    f.set_quota("acct", false);
    f.observe().await;
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    f.fake.lock().unwrap().hang_turn_start = true;
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    let task = f.latest().await;
    assert_eq!(task.status, "verifying");
    assert!(task.detail.contains("unknown"));
    assert_eq!(f.writes("turn/start").len(), 1);
    // Reconciliation never replays the uncertain request; once the verify
    // deadline (epoch-based) has passed without a new turn the task needs
    // explicit human retry.
    f.rt.verify_deadline
        .insert(task.id.clone(), crate::core::now() - 1);
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "attention");
    assert_eq!(f.writes("turn/start").len(), 1);
    assert_eq!(f.writes("thread/resume").len(), 1);
}

#[tokio::test]
async fn account_and_workspace_changes_fence_submission() {
    let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
    f.set_quota("acct", true);
    f.observe().await;
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    // A different account keeps the recorded account's task waiting.
    f.set_quota("acct-other", false);
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    let task = f.latest().await;
    assert_eq!(task.status, "waiting");
    assert_eq!(task.attempts, 0);
    assert!(f.writes("turn/start").is_empty());
    // Matching account but a moved workspace cancels instead of resuming.
    f.set_quota("acct", false);
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    f.fake.lock().unwrap().thread["cwd"] = json!("/elsewhere");
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    let task = f.latest().await;
    assert_eq!(task.status, "cancelled");
    assert!(task.detail.contains("workspace changed"));
    assert!(f.writes("turn/start").is_empty());
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn unreachable_desktop_owner_keeps_waiting_without_a_competing_writer() {
    let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
    let _owner = hold_writer_lock(&f, "11111111-1111-7111-8111-111111111111");
    let ipc = f.client.codex_home.join("ipc");
    std::fs::create_dir_all(&ipc).unwrap();
    let listener = tokio::net::UnixListener::bind(ipc.join("ipc.sock")).unwrap();
    tokio::spawn(async move {
        // Accept but never answer: the probe must time out, not take over.
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            held.push(stream);
        }
    });
    f.set_quota("acct", false);
    f.observe().await;
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    let task = f.latest().await;
    assert_eq!(task.status, "waiting");
    assert!(task.detail.contains("unreachable"));
    assert!(f.writes("thread/resume").is_empty());
    assert!(f.writes("turn/start").is_empty());
}

#[tokio::test]
async fn manual_pause_completion_and_unknown_interrupts_never_enqueue() {
    let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
    f.set_quota("acct", true);
    f.fake.lock().unwrap().thread["turns"] = json!([{"id": "turn-old", "status": "completed"}]);
    f.observe().await;
    assert!(
        f.store
            .read(|db| store::latest_task(db, "11111111-1111-7111-8111-111111111111"))
            .await
            .unwrap()
            .is_none()
    );
    f.fake.lock().unwrap().thread["turns"] = json!([{"id": "turn-old", "status": "interrupted"}]);
    f.observe().await;
    assert!(
        f.store
            .read(|db| store::latest_task(db, "11111111-1111-7111-8111-111111111111"))
            .await
            .unwrap()
            .is_none()
    );
    f.fake.lock().unwrap().goal = Some(json!({"status": "paused", "updatedAt": 1_796_111_954_i64}));
    f.observe().await;
    assert!(
        f.store
            .read(|db| store::latest_task(db, "11111111-1111-7111-8111-111111111111"))
            .await
            .unwrap()
            .is_none()
    );
    f.fake.lock().unwrap().goal =
        Some(json!({"status": "budgetLimited", "updatedAt": 1_796_111_954_i64}));
    f.observe().await;
    assert!(
        f.store
            .read(|db| store::latest_task(db, "11111111-1111-7111-8111-111111111111"))
            .await
            .unwrap()
            .is_none()
    );
    assert!(f.writes("turn/start").is_empty());
}

#[tokio::test]
async fn quota_failures_keep_the_snapshot_and_back_off_while_account_changes_fence() {
    let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
    f.set_quota("acct", true);
    let before = crate::core::now();
    f.fake.lock().unwrap().quota = Err("network unreachable".into());
    refresh_quota(&f.store, &f.client, &mut f.rt).await;
    assert!(f.rt.next_quota >= before + 30_000);
    assert_eq!(f.rt.quota_backoff, 60_000);
    let saved = f.store.read(|db| store::quota(db)).await.unwrap().unwrap();
    assert_eq!(saved["query_status"], "error");
    assert_eq!(saved["ordinary_usage_allowed"], false);
    assert!(f.rt.last_quota.as_ref().unwrap().windows.len() >= 2);
    // A new account is recorded as changed; waiting tasks keep their account.
    f.fake.lock().unwrap().quota = Ok(quota_response(
        "acct-new",
        true,
        crate::core::now() / 1000 + 3600,
    ));
    refresh_quota(&f.store, &f.client, &mut f.rt).await;
    let saved = f.store.read(|db| store::quota(db)).await.unwrap().unwrap();
    assert_eq!(saved["query_status"], "account_changed");
    assert_eq!(f.rt.quota_backoff, 30_000);
}

/// Simulated Desktop owner endpoint speaking the length-prefixed tools
/// envelope. `mode` selects the continue-message response shape so tests
/// cover current contentItems builds, older {success} builds and silence.
#[cfg(unix)]
async fn fake_desktop(
    listener: tokio::net::UnixListener,
    mode: &'static str,
    sends: Arc<Mutex<Vec<Value>>>,
) {
    while let Ok((mut stream, _)) = listener.accept().await {
        let sends = sends.clone();
        tokio::spawn(async move {
            loop {
                let Ok(request) = crate::ipc::read_frame(&mut stream, 1_048_576).await else {
                    return;
                };
                let id = request["id"].clone();
                let method = request["method"].as_str().unwrap_or("").to_owned();
                let tool = request["params"]["tool"].as_str().unwrap_or("").to_owned();
                let frame = match (method.as_str(), tool.as_str()) {
                    ("tools/list", _) => json!({"id": id, "result": {"tools": [
                        {"name": "read_thread"}, {"name": "send_message_to_thread"}]}}),
                    ("tools/call", "read_thread") => {
                        let snapshot = json!({"schemaVersion":1,"thread":{"id":request["params"]["threadId"],
                            "cwd":"/w","status":{"type":if mode == "unloaded" {"notLoaded"} else {"systemError"}}},
                            "turns":[{"id":"turn-old","status":"failed"}]});
                        json!({"id":id,"result":{"success":true,"contentItems":[{"type":"inputText","text":snapshot.to_string()}]}})
                    }
                    ("tools/call", "send_message_to_thread") => {
                        sends
                            .lock()
                            .unwrap()
                            .push(request["params"]["arguments"].clone());
                        match mode {
                            "send_silent" => continue,
                            "legacy_send" => json!({"id": id, "result": {"success": true}}),
                            _ => json!({"id": id, "result": {"contentItems": [
                                {"type": "text", "text": "{\"ok\":true}"}]}}),
                        }
                    }
                    _ => json!({"id": id, "result": {}}),
                };
                if crate::ipc::write_frame(&mut stream, &frame).await.is_err() {
                    return;
                }
            }
        });
    }
}

#[cfg(unix)]
fn desktop_tools_dir(f: &Fixture) -> std::path::PathBuf {
    let dir =
        f.rt.desktop_temp_root
            .join(format!("codex-app-tools-{}", unsafe { libc::getuid() }));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Hold the target thread's writer lock for the lifetime of the returned
/// file, simulating another process owning the thread. Dropping it releases
/// the flock, exactly like a real owner exiting.
#[cfg(unix)]
fn hold_writer_lock(f: &Fixture, tid: &str) -> std::fs::File {
    use std::os::unix::io::AsRawFd;
    let dir = f.client.codex_home.join("thread-writer-locks");
    std::fs::create_dir_all(&dir).unwrap();
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(format!("{tid}.lock")))
        .unwrap();
    assert_eq!(
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
        0
    );
    file
}

#[cfg(unix)]
#[tokio::test]
async fn desktop_owner_route_uses_content_items_and_verifies_a_new_turn() {
    let tid = "11111111-1111-7111-8111-111111111111";
    let mut f = fixture(usage_thread(tid), None).await;
    let _owner = hold_writer_lock(&f, tid);
    let sock = desktop_tools_dir(&f).join("desktop.sock");
    let listener = tokio::net::UnixListener::bind(&sock).unwrap();
    let sends = Arc::new(Mutex::new(Vec::new()));
    tokio::spawn(fake_desktop(listener, "content", sends.clone()));
    f.set_quota("acct", false);
    f.observe().await;
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    let task = f.latest().await;
    assert_eq!(task.status, "verifying");
    assert!(task.detail.contains("Desktop accepted"));
    // The owner route never starts a competing app-server writer.
    assert!(f.writes("thread/resume").is_empty());
    assert!(f.writes("turn/start").is_empty());
    {
        let sent = sends.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["threadId"], tid);
        assert_eq!(sent[0]["prompt"], super::super::CONTINUE_INSTRUCTION);
    }
    // Acknowledgement alone is not success; an observed new turn is.
    {
        let mut fake = f.fake.lock().unwrap();
        fake.thread["status"] = json!({"type": "active", "activeFlags": []});
        fake.thread["turns"] = json!([
            {"id": "turn-old", "status": "failed", "error": {"codexErrorInfo": "usageLimitExceeded"}},
            {"id": "turn-new", "status": "inProgress"},
        ]);
    }
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "succeeded");
    assert_eq!(sends.lock().unwrap().len(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn desktop_discovery_prefers_the_live_tmp_endpoint_over_a_stale_legacy_file() {
    let tid = "11111111-1111-7111-8111-111111111111";
    let f = fixture(usage_thread(tid), None).await;
    let _owner = hold_writer_lock(&f, tid);
    // A legacy socket file whose listener is gone must not shadow the
    // live per-user endpoint.
    let ipc = f.client.codex_home.join("ipc");
    std::fs::create_dir_all(&ipc).unwrap();
    drop(tokio::net::UnixListener::bind(ipc.join("ipc.sock")).unwrap());
    let sock = desktop_tools_dir(&f).join("desktop.sock");
    let listener = tokio::net::UnixListener::bind(&sock).unwrap();
    tokio::spawn(fake_desktop(
        listener,
        "content",
        Arc::new(Mutex::new(Vec::new())),
    ));
    let candidates = desktop_socket_candidates(&f.client.codex_home, &f.rt.desktop_temp_root);
    assert_eq!(candidates, vec![sock.clone(), ipc.join("ipc.sock")]);
    match desktop_probe(&f.client.codex_home, &f.rt.desktop_temp_root, tid).await {
        DesktopProbe::Owner(path) => assert_eq!(path, sock),
        other => panic!("expected live owner, got {other:?}"),
    }
}

#[cfg(unix)]
#[tokio::test]
async fn free_writer_lock_routes_to_app_server_even_with_desktop_running() {
    let tid = "11111111-1111-7111-8111-111111111111";
    let mut f = fixture(usage_thread(tid), None).await;
    // Desktop is reachable but holds no writer lock for this thread: reading
    // it must not hijack a free (e.g. CLI-created) thread into Desktop.
    let sock = desktop_tools_dir(&f).join("desktop.sock");
    let listener = tokio::net::UnixListener::bind(&sock).unwrap();
    let sends = Arc::new(Mutex::new(Vec::new()));
    tokio::spawn(fake_desktop(listener, "content", sends.clone()));
    assert!(!writer_lock_held(&f.client.codex_home, tid));
    f.set_quota("acct", false);
    f.observe().await;
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "verifying");
    assert_eq!(f.writes("thread/resume").len(), 1);
    assert_eq!(f.writes("turn/start").len(), 1);
    assert!(sends.lock().unwrap().is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn held_lock_without_a_reachable_desktop_waits() {
    let tid = "11111111-1111-7111-8111-111111111111";
    let mut f = fixture(usage_thread(tid), None).await;
    let _owner = hold_writer_lock(&f, tid);
    f.set_quota("acct", false);
    f.observe().await;
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    let task = f.latest().await;
    assert_eq!(task.status, "waiting");
    assert!(task.detail.contains("unreachable"));
    assert!(f.writes("thread/resume").is_empty());
    assert!(f.writes("turn/start").is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn desktop_legacy_success_ack_is_accepted() {
    let tid = "11111111-1111-7111-8111-111111111111";
    let mut f = fixture(usage_thread(tid), None).await;
    let _owner = hold_writer_lock(&f, tid);
    let sock = desktop_tools_dir(&f).join("desktop.sock");
    let listener = tokio::net::UnixListener::bind(&sock).unwrap();
    let sends = Arc::new(Mutex::new(Vec::new()));
    tokio::spawn(fake_desktop(listener, "legacy_send", sends.clone()));
    f.set_quota("acct", false);
    f.observe().await;
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "verifying");
    assert_eq!(sends.lock().unwrap().len(), 1);
    assert!(f.writes("turn/start").is_empty());
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn desktop_send_timeout_is_unknown_and_never_replayed() {
    let tid = "11111111-1111-7111-8111-111111111111";
    let mut f = fixture(usage_thread(tid), None).await;
    let _owner = hold_writer_lock(&f, tid);
    let sock = desktop_tools_dir(&f).join("desktop.sock");
    let listener = tokio::net::UnixListener::bind(&sock).unwrap();
    let sends = Arc::new(Mutex::new(Vec::new()));
    tokio::spawn(fake_desktop(listener, "send_silent", sends.clone()));
    f.set_quota("acct", false);
    f.observe().await;
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    let task = f.latest().await;
    assert_eq!(task.status, "verifying");
    assert!(task.detail.contains("unknown"));
    assert_eq!(sends.lock().unwrap().len(), 1);
    // Reconciliation never resends the uncertain message; an expired
    // verify deadline needs explicit human retry instead.
    f.rt.verify_deadline
        .insert(task.id.clone(), crate::core::now() - 1);
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "attention");
    assert_eq!(sends.lock().unwrap().len(), 1);
    assert!(f.writes("thread/resume").is_empty());
    assert!(f.writes("turn/start").is_empty());
}

/// Exercise the same queue contract used by the Web handler, including replay
/// after losing the enqueue acknowledgement and account changes while offline.
#[tokio::test]
async fn queued_images_reach_one_new_goal_only_after_a_fresh_matching_quota_read() {
    use crate::codex_sessions::messages::{self, Draft};
    let mut f = fixture(usage_thread("11111111-1111-7111-8111-111111111111"), None).await;
    refresh_quota(&f.store, &f.client, &mut f.rt).await;
    let image = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAIAAAD8GO2jAAAALUlEQVR4nGO8FWjEQEvARFPTRy0YtWDUglELRi0YtWDUglELRi0YtWDUAioCABa8AZ1ss4mLAAAAAElFTkSuQmCC";
    let draft = json!({"id":crate::core::id(),"cwd":f._dir.path(),"account_id":"acct","goal":true,"prompt":"Review this image","images":[image]});
    f.store
        .call(move |db| {
            let decode = |value: &Value| serde_json::from_value::<Draft>(value.clone());
            let first = messages::enqueue(db, decode(&draft)?)?;
            assert_eq!(first, messages::enqueue(db, decode(&draft)?)?);
            let mut changed = draft.clone();
            changed["prompt"] = json!("different");
            assert!(messages::enqueue(db, decode(&changed)?).is_err());
            changed["id"] = json!(crate::core::id());
            messages::enqueue(db, decode(&changed)?)?;
            messages::cancel(db, changed["id"].as_str().unwrap())?;
            messages::recover(db)?;
            Ok(())
        })
        .await
        .unwrap();
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    f.set_quota("other-account", false);
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    f.set_quota("acct", false);
    f.fake.lock().unwrap().quota = Err("offline".into());
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert!(f.writes("thread/start").is_empty());
    f.set_quota("acct", false);
    for _ in 0..2 {
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
    }
    assert_eq!(f.writes("thread/start").len(), 1);
    let turn = &f.writes("turn/start")[0];
    assert_eq!(turn["input"][0]["text"], "Review this image");
    assert_eq!(turn["input"][1], json!({"type":"image","url":image}));
    assert_eq!(
        f.writes("thread/goal/set"),
        vec![
            json!({"threadId":turn["threadId"],"origin":"user","status":"active","objective":"Review this image"})
        ]
    );
    let rows = f.store.read(|db| messages::list(db)).await.unwrap();
    assert_eq!(rows.iter().filter(|r| r["status"] == "sent").count(), 1);
    assert_eq!(
        rows.iter().filter(|r| r["status"] == "cancelled").count(),
        1
    );
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn writer_held_goal_requires_its_owner_and_native_progress_after_a_lost_wake_receipt() {
    let tid = "22222222-2222-7222-8222-222222222222";
    let mut thread = usage_thread(tid);
    thread["fixtureWriterHeld"] = json!(true);
    let mut f = fixture(thread, Some(quota_goal(tid))).await;
    let sends = Arc::new(Mutex::new(Vec::new()));
    let dir = desktop_tools_dir(&f);
    tokio::spawn(fake_desktop(
        tokio::net::UnixListener::bind(dir.join("a.sock")).unwrap(),
        "unloaded",
        sends.clone(),
    ));
    f.set_quota("acct", false);
    f.observe().await;
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "waiting");
    assert!(f.writes("thread/goal/set").is_empty());
    assert!(sends.lock().unwrap().is_empty());
    tokio::spawn(fake_desktop(
        tokio::net::UnixListener::bind(dir.join("b.sock")).unwrap(),
        "send_silent",
        sends.clone(),
    ));
    // The retry delay still applies even though account quota is available.
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.writes("thread/resume").len(), 1);
    f.store
        .call(|db| {
            db.execute("UPDATE codex_resume_tasks SET earliest_resume_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "verifying");
    assert_eq!(sends.lock().unwrap().len(), 1);
    assert_eq!(f.writes("thread/goal/set").len(), 1);
    assert!(f.writes("turn/start").is_empty());
    f.store
        .call(|db| store::reconcile_boot(db, crate::core::now()))
        .await
        .unwrap();
    f.rt.verify_deadline.clear();
    let mut turns = f.fake.lock().unwrap().thread["turns"]
        .as_array()
        .unwrap()
        .clone();
    turns.push(json!({"id":"wake","status":"completed"}));
    f.fake.lock().unwrap().thread["turns"] = json!(turns);
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "verifying");
    turns.push(json!({"id":"native","status":"inProgress"}));
    f.fake.lock().unwrap().thread["turns"] = json!(turns);
    // A second process reading ongoing history can see the open tip as interrupted.
    turns[2]["status"] = json!("completed");
    turns.push(json!({"id":"tip", "status":"interrupted"}));
    f.fake.lock().unwrap().thread["turns"] = json!(turns);
    scheduler_tick(&f.store, &f.client, &mut f.rt)
        .await
        .unwrap();
    assert_eq!(f.latest().await.status, "succeeded");
    assert_eq!(sends.lock().unwrap().len(), 1);
    assert_eq!(f.writes("thread/goal/set").len(), 1);
}

#[tokio::test]
async fn active_goal_with_a_quota_failed_turn_only_wakes_the_existing_goal_once() {
    let tid = "22222222-2222-7222-8222-222222222222";
    let mut goal = quota_goal(tid);
    goal["status"] = json!("active");
    let mut thread = usage_thread(tid);
    thread["status"] = json!({"type":"systemError"});
    let mut f = fixture(thread, Some(goal)).await;
    f.set_quota("acct", false);
    f.observe().await;
    for _ in 0..2 {
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
    }
    assert_eq!(f.latest().await.status, "verifying");
    assert_eq!(f.writes("turn/start").len(), 1);
    assert!(f.writes("thread/goal/set").is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn owner_wake_respects_a_user_pause_after_goal_activation() {
    let tid = "22222222-2222-7222-8222-222222222222";
    let mut thread = usage_thread(tid);
    thread["fixtureWriterHeld"] = json!(true);
    thread["fixturePauseAfterActivation"] = json!(true);
    let mut f = fixture(thread, Some(quota_goal(tid))).await;
    let sends = Arc::new(Mutex::new(Vec::new()));
    let socket = tokio::net::UnixListener::bind(desktop_tools_dir(&f).join("owner.sock")).unwrap();
    tokio::spawn(fake_desktop(socket, "content", sends.clone()));
    f.set_quota("acct", false);
    f.observe().await;
    for _ in 0..2 {
        scheduler_tick(&f.store, &f.client, &mut f.rt)
            .await
            .unwrap();
    }
    assert_eq!(
        f.fake.lock().unwrap().goal.as_ref().unwrap()["status"],
        "paused"
    );
    assert_eq!(f.writes("thread/goal/set").len(), 1);
    assert!(sends.lock().unwrap().is_empty());
    assert!(f.writes("turn/start").is_empty());
    assert_ne!(f.latest().await.status, "succeeded");
}

#[tokio::test]
async fn idle_reload_detects_in_place_codex_replacement_and_defers_while_work_is_active() {
    let tid = "22222222-2222-7222-8222-222222222222";
    let mut f = fixture(usage_thread(tid), None).await;
    f.observe().await;
    assert!(can_reload_idle(&f.store).await.unwrap());
    let now = crate::core::now();
    f.store
        .call(move |db| {
            store::set_policy(db, tid, true, now)?;
            let task_id = store::enqueue(
                db,
                store::NewTask {
                    thread_id: tid,
                    interruption_id: "i1",
                    mode: "normal",
                    account_id: Some("acct"),
                    cwd: "/w",
                    interrupted_at: now,
                    earliest_resume_at: Some(now),
                },
                now,
            )?
            .expect("usage-limited opted-in thread should enqueue");
            db.execute(
                "UPDATE codex_resume_tasks SET status='verifying' WHERE id=?",
                [task_id],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(!can_reload_idle(&f.store).await.unwrap());
    f.store
        .call(move |db| {
            db.execute(
                "UPDATE codex_resume_tasks SET status='succeeded' WHERE thread_id=?",
                [tid],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(can_reload_idle(&f.store).await.unwrap());

    let exe = f._dir.path().join("fake-codex-bin");
    std::fs::write(&exe, "v1").unwrap();
    let initial = executable_stamp(&exe).unwrap();
    assert_eq!(executable_stamp(&exe).as_deref(), Some(initial.as_str()));
    let replacement = f._dir.path().join("fake-codex-bin-v2");
    std::fs::write(&replacement, "v2-updated").unwrap();
    std::fs::rename(&replacement, &exe).unwrap();
    assert_ne!(executable_stamp(&exe).as_deref(), Some(initial.as_str()));
}
