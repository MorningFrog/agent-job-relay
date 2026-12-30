#![cfg(target_os = "linux")]
mod common;
use agent_job_relay::{
    adapters,
    config::Config,
    core::*,
    ipc,
    session::{Adapter, Registration},
    storage::Store,
};
use serde_json::json;
use std::{path::PathBuf, time::Duration};
async fn store() -> (tempfile::TempDir, Store) {
    agent_job_relay::platform::initialize();
    let d = tempfile::tempdir_in(common::root()).unwrap();
    let c = Config::new(Some(d.path().join("state"))).unwrap();
    c.prepare().unwrap();
    let s = Store::new(c);
    s.init().await.unwrap();
    (d, s)
}
fn registration(endpoint: PathBuf, session: &str, instance: &str) -> Registration {
    Registration {
        agent_kind: "codex_desktop".into(),
        session_id: session.into(),
        instance_id: instance.into(),
        host_id: "fake-host".into(),
        adapter: Adapter::DesktopExperimental,
        endpoint: Some(endpoint),
        caller_thread_id: Some("explicit-caller".into()),
        lease_seconds: 3600,
        experimental: true,
        renew_on_delivery: false,
    }
}
async fn claim(s: &Store, key: String, cwd: PathBuf) -> agent_job_relay::delivery::Claim {
    let j = s
        .start(StartSpec {
            background_server: false,
            after: vec![],
            after_join: Default::default(),
            notify_terminal: true,
            title: None,
            command: CommandSpec::Exec {
                program: "true".into(),
                args: vec![],
            },
            cwd,
            env: Default::default(),
            timeout_seconds: None,
            queue_timeout_seconds: None,
            session: Some(key),
            idempotency_key: None,
            monitor_rules: vec![],
        })
        .await
        .unwrap();
    s.finish(j.job_id, "completed", Some(0), None, "done".into())
        .await
        .unwrap();
    s.claim().await.unwrap().unwrap()
}
#[tokio::test]
async fn dispatcher_runs_four_chats_concurrently_without_overlapping_one_chat() {
    let (dir, store) = store().await;
    let endpoint = dir.path().join("parallel.sock");
    let listener = tokio::net::UnixListener::bind(&endpoint).unwrap();
    let mut jobs = Vec::new();
    for (chat, instance) in [
        ("slow", "one"),
        ("slow", "two"),
        ("fast-1", "one"),
        ("fast-2", "one"),
        ("fast-3", "one"),
        ("fast-4", "one"),
    ] {
        let session = store
            .register(registration(endpoint.clone(), chat, instance))
            .await
            .unwrap();
        let job = store
            .start(StartSpec {
                background_server: false,
                after: vec![],
                after_join: Default::default(),
                notify_terminal: true,
                title: None,
                command: CommandSpec::Exec {
                    program: "true".into(),
                    args: vec![],
                },
                cwd: dir.path().into(),
                env: Default::default(),
                timeout_seconds: None,
                queue_timeout_seconds: None,
                session: Some(session.key),
                idempotency_key: None,
                monitor_rules: vec![],
            })
            .await
            .unwrap();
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
        jobs.push(job.job_id);
    }
    let rows = store.deliveries(None, 0, 100).await.unwrap();
    let ids: Vec<_> = rows["deliveries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap().to_owned())
        .collect();
    let (sent, mut received) = tokio::sync::mpsc::channel(8);
    // Dropping either JoinSet aborts its children, including on assertion failure.
    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                result=listener.accept()=>{
                    let (mut stream, _)=result.unwrap();
                    let sent=sent.clone();
                    connections.spawn(async move {
                        let list=ipc::read_frame(&mut stream,65536).await.unwrap();
                        ipc::write_frame(&mut stream,&json!({"jsonrpc":"2.0","id":list["id"],
                            "result":{"tools":[{"namespace":"codex_app","name":"send_message_to_thread"}]}})).await.unwrap();
                        let request=ipc::read_frame(&mut stream,65536).await.unwrap();
                        let (release, wait)=tokio::sync::oneshot::channel::<()>();
                        sent.send((request["params"]["callId"].as_str().unwrap().to_owned(),release)).await.unwrap();
                        wait.await.unwrap();
                        ipc::write_frame(&mut stream,&json!({"jsonrpc":"2.0","id":request["id"],"result":{"success":true}})).await.unwrap();
                    });
                },
                Some(result)=connections.join_next()=>{result.unwrap();},
            }
        }
    });
    tasks.spawn(agent_job_relay::delivery::worker(store.clone()));
    let mut held = std::collections::HashMap::new();
    for _ in 0..4 {
        let (id, release) = tokio::time::timeout(Duration::from_secs(2), received.recv())
            .await
            .unwrap()
            .unwrap();
        held.insert(id, release);
    }
    for index in [0, 2, 3, 4] {
        assert!(held.contains_key(&ids[index]));
    }
    let rows = store.deliveries(None, 0, 100).await.unwrap();
    assert_eq!(rows["deliveries"][1]["status"], "pending");
    assert_eq!(rows["deliveries"][5]["status"], "pending");
    assert!(received.try_recv().is_err());
    // A fast destination frees a slot for another chat while the first is held.
    held.remove(&ids[2]).unwrap().send(()).unwrap();
    let (id, release) = tokio::time::timeout(Duration::from_secs(2), received.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(id, ids[5]);
    held.insert(id, release);
    // The second registration of the slow chat starts only after its first ack.
    held.remove(&ids[0]).unwrap().send(()).unwrap();
    let (id, release) = tokio::time::timeout(Duration::from_secs(2), received.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(id, ids[1]);
    held.insert(id, release);
    for (_, release) in held {
        release.send(()).unwrap();
    }
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let rows = store.deliveries(None, 0, 100).await.unwrap();
            if rows["deliveries"]
                .as_array()
                .unwrap()
                .iter()
                .all(|d| d["status"] == "accepted_by_host")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    tasks.shutdown().await;
}

#[tokio::test]
async fn fake_desktop_fragmented_catalog_fields_routing_and_acceptance_only() {
    let (d, s) = store().await;
    let ep = d.path().join("host.sock");
    let listener = tokio::net::UnixListener::bind(&ep).unwrap();
    let a = s
        .register(registration(ep.clone(), "thread-a", "instance-a"))
        .await
        .unwrap();
    let b = s
        .register(registration(ep, "thread-b", "instance-b"))
        .await
        .unwrap();
    assert_ne!(a.key, b.key);
    let c = claim(&s, a.key.clone(), d.path().into()).await;
    let expected = c.delivery.id.clone();
    let fake = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let list = ipc::read_frame(&mut stream, 65536).await.unwrap();
        assert_eq!(list["method"], "tools/list");
        let raw=serde_json::to_vec(&json!({"jsonrpc":"2.0","id":list["id"],"result":{"tools":[{"namespace":"codex_app","name":"send_message_to_thread"}]}})).unwrap();
        use tokio::io::AsyncWriteExt;
        stream.write_u32_le(raw.len() as u32).await.unwrap();
        for chunk in raw.chunks(3) {
            stream.write_all(chunk).await.unwrap();
            tokio::task::yield_now().await;
        }
        let request = ipc::read_frame(&mut stream, 65536).await.unwrap();
        assert_eq!(request["params"]["callerSource"], "codex");
        assert_eq!(request["params"]["threadId"], "explicit-caller");
        assert_eq!(request["params"]["arguments"]["threadId"], "thread-a");
        assert_eq!(request["params"]["callId"], expected);
        assert!(
            !request["params"]["arguments"]["prompt"]
                .as_str()
                .unwrap()
                .contains("done")
        );
        ipc::write_frame(
            &mut stream,
            &json!({"jsonrpc":"2.0","id":request["id"],"result":{"success":true}}),
        )
        .await
        .unwrap();
    });
    let outcome = adapters::deliver(&s.config, &c).await;
    assert_eq!(outcome.as_ref().unwrap(), &"accepted_by_host");
    s.complete_claim(c, outcome).await.unwrap();
    fake.await.unwrap();
    let rows = s.deliveries(None, 0, 100).await.unwrap();
    assert_eq!(rows["deliveries"][0]["status"], "accepted_by_host");
    assert!(
        !agent_job_relay::session::capabilities(&Adapter::DesktopExperimental).can_confirm_resume
    );
}
#[tokio::test]
async fn host_replacement_requires_refresh_and_never_routes_to_cli() {
    let (d, s) = store().await;
    let ep = d.path().join("host.sock");
    let listener = tokio::net::UnixListener::bind(&ep).unwrap();
    let a = s
        .register(registration(ep.clone(), "thread-a", "old"))
        .await
        .unwrap();
    let c = claim(&s, a.key, d.path().into()).await;
    drop(listener);
    std::fs::remove_file(&ep).unwrap();
    let replacement = tokio::net::UnixListener::bind(&ep).unwrap();
    assert!(
        adapters::deliver(&s.config, &c)
            .await
            .unwrap_err()
            .to_string()
            .contains("instance changed")
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), replacement.accept())
            .await
            .is_err()
    );
    assert!(!s.config.root.join("inbox").exists());
    let refreshed = s
        .register(registration(ep, "thread-a", "old"))
        .await
        .unwrap();
    assert_ne!(refreshed.endpoint_identity, c.session.endpoint_identity);
}
#[tokio::test]
async fn catalog_rejection_and_oversized_frame_fail_closed() {
    for large in [false, true] {
        let (d, s) = store().await;
        let ep = d.path().join("host.sock");
        let listener = tokio::net::UnixListener::bind(&ep).unwrap();
        let a = s.register(registration(ep, "thread", "i")).await.unwrap();
        let c = claim(&s, a.key, d.path().into()).await;
        let fake = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let v = ipc::read_frame(&mut stream, 65536).await.unwrap();
            if large {
                use tokio::io::AsyncWriteExt;
                stream.write_u32_le(1048577).await.unwrap();
            } else {
                ipc::write_frame(
                    &mut stream,
                    &json!({"jsonrpc":"2.0","id":v["id"],"result":{"tools":[]}}),
                )
                .await
                .unwrap();
            }
        });
        assert!(adapters::deliver(&s.config, &c).await.is_err());
        fake.await.unwrap();
        assert!(!s.config.root.join("inbox").exists());
    }
}
#[tokio::test]
async fn opt_in_and_caller_identity_are_required() {
    let (d, s) = store().await;
    let ep = d.path().join("host.sock");
    let _listener = tokio::net::UnixListener::bind(&ep).unwrap();
    let mut r = registration(ep, "thread", "i");
    r.experimental = false;
    assert!(s.register(r.clone()).await.is_err());
    r.experimental = true;
    r.caller_thread_id = None;
    assert!(s.register(r).await.is_err());
}

#[tokio::test]
async fn expired_owned_binding_renews_after_probe_then_delivers_with_original_id() {
    let (d, s) = store().await;
    let ep = d.path().join("host.sock");
    let listener = tokio::net::UnixListener::bind(&ep).unwrap();
    let mut r = registration(ep, "thread-a", "original");
    r.caller_thread_id = Some(r.session_id.clone());
    r.renew_on_delivery = true;
    let a = s.register(r).await.unwrap();
    let mut c = claim(&s, a.key.clone(), d.path().into()).await;
    s.call(|db| {
        db.execute("UPDATE sessions SET expires=0", [])?;
        Ok(())
    })
    .await
    .unwrap();
    c.session = s.session(a.key.clone()).await.unwrap();
    let expected = c.delivery.id.clone();
    let fake = tokio::spawn(async move {
        for renewal in [true, false] {
            let (mut stream, _) = listener.accept().await.unwrap();
            let v = ipc::read_frame(&mut stream, 65536).await.unwrap();
            assert_eq!(v["method"], "tools/list");
            ipc::write_frame(&mut stream,&json!({"jsonrpc":"2.0","id":v["id"],"result":{"tools":[{"namespace":"codex_app","name":"send_message_to_thread"}]}})).await.unwrap();
            if renewal {
                assert!(ipc::read_frame(&mut stream, 65536).await.is_err());
            } else {
                let v = ipc::read_frame(&mut stream, 65536).await.unwrap();
                assert_eq!(v["params"]["callId"], expected);
                ipc::write_frame(
                    &mut stream,
                    &json!({"jsonrpc":"2.0","id":v["id"],"result":{"success":true}}),
                )
                .await
                .unwrap();
            }
        }
    });
    s.renew_delivery_session(&mut c).await.unwrap();
    assert_eq!(c.session.key, a.key);
    assert_eq!(c.session.endpoint_identity, a.endpoint_identity);
    assert!(c.session.expires_at > now());
    let outcome = adapters::deliver(&s.config, &c).await;
    s.complete_claim(c, outcome).await.unwrap();
    fake.await.unwrap();
    assert_eq!(
        s.deliveries(None, 0, 100).await.unwrap()["deliveries"][0]["status"],
        "accepted_by_host"
    );
    let audits = s
        .call(|db| {
            Ok(
                db.query_row("SELECT count(*) FROM target_recoveries", [], |r| {
                    r.get::<_, i64>(0)
                })?,
            )
        })
        .await
        .unwrap();
    assert_eq!(audits, 1);
}

#[tokio::test]
async fn renewal_never_revives_opted_out_invalidated_or_replaced_bindings() {
    for mode in ["opted_out", "invalidated", "replaced"] {
        let (d, s) = store().await;
        let ep = d.path().join("host.sock");
        let listener = tokio::net::UnixListener::bind(&ep).unwrap();
        let mut r = registration(ep.clone(), "thread-a", "original");
        r.caller_thread_id = Some(r.session_id.clone());
        r.renew_on_delivery = mode != "opted_out";
        let a = s.register(r).await.unwrap();
        let mut c = claim(&s, a.key.clone(), d.path().into()).await;
        s.call(|db| {
            db.execute("UPDATE sessions SET expires=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
        if mode == "invalidated" {
            s.invalidate(a.key.clone()).await.unwrap();
        }
        c.session = s.session(a.key.clone()).await.unwrap();
        drop(listener);
        std::fs::remove_file(&ep).unwrap();
        let replacement = tokio::net::UnixListener::bind(ep).unwrap();
        let result = s.renew_delivery_session(&mut c).await;
        if mode == "opted_out" {
            result.unwrap();
            assert!(adapters::deliver(&s.config, &c).await.is_err());
        } else {
            assert!(result.is_err());
        }
        assert_eq!(s.session(a.key).await.unwrap().expires_at, 0);
        assert!(
            tokio::time::timeout(Duration::from_millis(30), replacement.accept())
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn renewal_fences_changes_during_probe_and_rolls_back_if_audit_fails() {
    for mode in ["invalidate", "revoke_claim", "audit_failure"] {
        let (d, s) = store().await;
        let ep = d.path().join("host.sock");
        let listener = tokio::net::UnixListener::bind(&ep).unwrap();
        let mut r = registration(ep, "thread-a", "original");
        r.caller_thread_id = Some(r.session_id.clone());
        r.renew_on_delivery = true;
        let a = s.register(r).await.unwrap();
        let mut c = claim(&s, a.key.clone(), d.path().into()).await;
        s.call(|db| {
            db.execute("UPDATE sessions SET expires=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
        c.session = s.session(a.key.clone()).await.unwrap();
        let store = s.clone();
        let key = a.key.clone();
        let fake = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let v = ipc::read_frame(&mut stream, 65536).await.unwrap();
            if mode == "invalidate" {
                store.invalidate(key).await.unwrap();
            } else {
                store.call(move|db| {
                if mode=="revoke_claim" {db.execute("UPDATE deliveries SET status='cancelled',token=NULL",[])?;}
                else {db.execute_batch("CREATE TRIGGER fail_renewal BEFORE INSERT ON target_recoveries BEGIN SELECT RAISE(ABORT,'audit failure'); END;")?;}
                Ok(())
            }).await.unwrap();
            }
            ipc::write_frame(&mut stream,&json!({"jsonrpc":"2.0","id":v["id"],"result":{"tools":[{"namespace":"codex_app","name":"send_message_to_thread"}]}})).await.unwrap();
            assert!(ipc::read_frame(&mut stream, 65536).await.is_err());
        });
        assert!(s.renew_delivery_session(&mut c).await.is_err());
        fake.await.unwrap();
        assert_eq!(s.session(a.key).await.unwrap().expires_at, 0);
        assert_eq!(
            s.call(|db| Ok(db
                .query_row("SELECT count(*) FROM target_recoveries", [], |r| r
                    .get::<_, i64>(0))?))
                .await
                .unwrap(),
            0
        );
    }
}

fn desktop_tools_dir(root: &std::path::Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = root.join(format!("codex-app-tools-{}", unsafe { libc::geteuid() }));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

fn spawn_restarted_host(
    listener: tokio::net::UnixListener,
    reported_thread: &'static str,
    status: &'static str,
    sent: std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let sent = sent.clone();
            tokio::spawn(async move {
                loop {
                    let Ok(req) = ipc::read_frame(&mut stream, 65536).await else {
                        break;
                    };
                    let id = req["id"].clone();
                    let response = if req["method"] == "tools/list" {
                        json!({"jsonrpc":"2.0","id":id,"result":{"tools":[
                            {"namespace":"codex_app","name":"send_message_to_thread"},
                            {"namespace":"codex_app","name":"read_thread"}
                        ]}})
                    } else if req["params"]["tool"] == "read_thread" {
                        let snapshot = json!({
                            "schemaVersion": 1,
                            "thread": {"id": reported_thread, "status": {"type": status}},
                            "turns": [{"id": "turn-1", "status": "completed"}]
                        });
                        json!({"jsonrpc":"2.0","id":id,"result":{"success":true,"contentItems":[{"type":"inputText","text":snapshot.to_string()}]}})
                    } else {
                        sent.lock().unwrap().push(req.clone());
                        json!({"jsonrpc":"2.0","id":id,"result":{"success":true}})
                    };
                    if ipc::write_frame(&mut stream, &response).await.is_err() {
                        break;
                    }
                }
            });
        }
    })
}

#[tokio::test]
async fn ordinary_delivery_and_renewal_follow_restarted_desktop_socket_after_thread_verification() {
    for leave_stale_socket in [true, false] {
        let (d, s) = store().await;
        let tools_dir = desktop_tools_dir(d.path());
        let old_ep = tools_dir.join("old.sock");
        let old_listener = tokio::net::UnixListener::bind(&old_ep).unwrap();
        let mut r = registration(old_ep.clone(), "thread-a", "old");
        r.caller_thread_id = Some("thread-a".into());
        r.renew_on_delivery = true;
        let a = s.register(r).await.unwrap();
        let mut c = claim(&s, a.key.clone(), d.path().into()).await;
        let expected_delivery = c.delivery.id.clone();

        // Simulate Desktop closing for update; optionally leave a stale dead socket file.
        drop(old_listener);
        if !leave_stale_socket {
            std::fs::remove_file(&old_ep).unwrap();
        }
        // Sibling *.sock.mcp file must be ignored.
        let _mcp_sibling = tokio::net::UnixListener::bind(tools_dir.join("old.sock.mcp")).unwrap();

        // During the update gap, delivery stays temporary/retryable (not rebind_required).
        let gap_err = adapters::deliver(&s.config, &c).await.unwrap_err();
        let kind = gap_err
            .downcast_ref::<agent_job_relay::delivery::DeliveryError>()
            .map(|e| e.0);
        assert_eq!(
            kind,
            Some(agent_job_relay::delivery::FailureKind::Temporary)
        );

        // Force lease expiry so renewal is also exercised across the restart.
        s.call(|db| {
            db.execute("UPDATE sessions SET expires=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
        c.session = s.session(a.key.clone()).await.unwrap();

        // Restarted Desktop opens a brand-new socket in the same tools directory.
        let new_ep = tools_dir.join("new.sock");
        let new_listener = tokio::net::UnixListener::bind(&new_ep).unwrap();
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let host = spawn_restarted_host(new_listener, "thread-a", "notLoaded", sent.clone());

        s.renew_delivery_session(&mut c).await.unwrap();
        assert!(c.session.expires_at > now());
        let outcome = adapters::deliver(&s.config, &c).await;
        assert_eq!(outcome.as_ref().unwrap(), &"accepted_by_host");
        s.complete_claim(c, outcome).await.unwrap();
        host.abort();

        {
            let delivered = sent.lock().unwrap();
            assert_eq!(delivered.len(), 1);
            assert_eq!(delivered[0]["params"]["callId"], expected_delivery);
            assert_eq!(delivered[0]["params"]["arguments"]["threadId"], "thread-a");
        }
        let evidence: String = s
            .call(|db| {
                Ok(db.query_row(
                    "SELECT details FROM target_recoveries ORDER BY rowid DESC LIMIT 1",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await
            .unwrap();
        assert!(evidence.contains("verified restarted Desktop endpoint"));
    }
}

#[tokio::test]
async fn desktop_restart_follow_fences_wrong_thread_invalidated_ambiguous_and_unsafe_dir() {
    use std::os::unix::fs::PermissionsExt;

    // 1. Wrong thread reported by read_thread -> refused without sending.
    {
        let (d, s) = store().await;
        let tools_dir = desktop_tools_dir(d.path());
        let old_ep = tools_dir.join("old.sock");
        let old_listener = tokio::net::UnixListener::bind(&old_ep).unwrap();
        let mut r = registration(old_ep.clone(), "thread-a", "old");
        r.caller_thread_id = Some("thread-a".into());
        r.renew_on_delivery = true;
        let a = s.register(r).await.unwrap();
        let c = claim(&s, a.key, d.path().into()).await;
        drop(old_listener);
        let new_ep = tools_dir.join("new.sock");
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let host = spawn_restarted_host(
            tokio::net::UnixListener::bind(&new_ep).unwrap(),
            "different-thread",
            "idle",
            sent.clone(),
        );
        assert!(adapters::deliver(&s.config, &c).await.is_err());
        host.abort();
        assert!(sent.lock().unwrap().is_empty());
    }

    // 2. Explicitly invalidated session -> never follows a restarted Desktop socket.
    {
        let (d, s) = store().await;
        let tools_dir = desktop_tools_dir(d.path());
        let old_ep = tools_dir.join("old.sock");
        let old_listener = tokio::net::UnixListener::bind(&old_ep).unwrap();
        let mut r = registration(old_ep.clone(), "thread-a", "old");
        r.caller_thread_id = Some("thread-a".into());
        r.renew_on_delivery = true;
        let a = s.register(r).await.unwrap();
        let mut c = claim(&s, a.key.clone(), d.path().into()).await;
        s.invalidate(a.key.clone()).await.unwrap();
        c.session = s.session(a.key).await.unwrap();
        drop(old_listener);
        let new_ep = tools_dir.join("new.sock");
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let host = spawn_restarted_host(
            tokio::net::UnixListener::bind(&new_ep).unwrap(),
            "thread-a",
            "idle",
            sent.clone(),
        );
        let err = adapters::deliver(&s.config, &c).await.unwrap_err();
        let kind = err
            .downcast_ref::<agent_job_relay::delivery::DeliveryError>()
            .map(|e| e.0);
        assert_eq!(
            kind,
            Some(agent_job_relay::delivery::FailureKind::RebindRequired)
        );
        host.abort();
        assert!(sent.lock().unwrap().is_empty());
    }

    // 3. Ambiguous dual notLoaded hosts -> refused; unique loaded host -> selected.
    {
        let (d, s) = store().await;
        let tools_dir = desktop_tools_dir(d.path());
        let old_ep = tools_dir.join("old.sock");
        let old_listener = tokio::net::UnixListener::bind(&old_ep).unwrap();
        let mut r = registration(old_ep.clone(), "thread-a", "old");
        r.caller_thread_id = Some("thread-a".into());
        r.renew_on_delivery = true;
        let a = s.register(r).await.unwrap();
        let c = claim(&s, a.key, d.path().into()).await;
        drop(old_listener);
        std::fs::remove_file(&old_ep).unwrap();

        let sent_a = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sent_b = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ep_a = tools_dir.join("a.sock");
        let ep_b = tools_dir.join("b.sock");
        let host_a = spawn_restarted_host(
            tokio::net::UnixListener::bind(&ep_a).unwrap(),
            "thread-a",
            "notLoaded",
            sent_a.clone(),
        );
        let host_b = spawn_restarted_host(
            tokio::net::UnixListener::bind(&ep_b).unwrap(),
            "thread-a",
            "notLoaded",
            sent_b.clone(),
        );
        let err = adapters::deliver(&s.config, &c).await.unwrap_err();
        assert!(err.to_string().contains("multiple live Desktop endpoints"));
        assert!(sent_a.lock().unwrap().is_empty() && sent_b.lock().unwrap().is_empty());
        host_b.abort();
        std::fs::remove_file(&ep_b).unwrap();

        // Replace host_b with a host that actually has thread-a loaded (`idle`).
        let host_b = spawn_restarted_host(
            tokio::net::UnixListener::bind(&ep_b).unwrap(),
            "thread-a",
            "idle",
            sent_b.clone(),
        );
        assert_eq!(
            adapters::deliver(&s.config, &c).await.unwrap(),
            "accepted_by_host"
        );
        host_a.abort();
        host_b.abort();
        assert!(sent_a.lock().unwrap().is_empty());
        assert_eq!(sent_b.lock().unwrap().len(), 1);
    }

    // 4. Non-private tools directory (mode 0770) -> refused without contacting replacement.
    {
        let (d, s) = store().await;
        let tools_dir = desktop_tools_dir(d.path());
        let old_ep = tools_dir.join("old.sock");
        let old_listener = tokio::net::UnixListener::bind(&old_ep).unwrap();
        let mut r = registration(old_ep.clone(), "thread-a", "old");
        r.caller_thread_id = Some("thread-a".into());
        r.renew_on_delivery = true;
        let a = s.register(r).await.unwrap();
        let c = claim(&s, a.key, d.path().into()).await;
        drop(old_listener);
        std::fs::set_permissions(&tools_dir, std::fs::Permissions::from_mode(0o770)).unwrap();
        let new_ep = tools_dir.join("new.sock");
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let host = spawn_restarted_host(
            tokio::net::UnixListener::bind(&new_ep).unwrap(),
            "thread-a",
            "idle",
            sent.clone(),
        );
        assert!(adapters::deliver(&s.config, &c).await.is_err());
        host.abort();
        assert!(sent.lock().unwrap().is_empty());
    }
}

async fn desktop_call(
    listener: &tokio::net::UnixListener,
) -> (tokio::net::UnixStream, serde_json::Value) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let list = ipc::read_frame(&mut stream, 65536).await.unwrap();
    assert_eq!(list["method"], "tools/list");
    ipc::write_frame(
        &mut stream,
        &json!({"jsonrpc":"2.0","id":list["id"],"result":{"tools":[
            {"namespace":"codex_app","name":"send_message_to_thread"},
            {"namespace":"codex_app","name":"read_thread"}
        ]}}),
    )
    .await
    .unwrap();
    let request = ipc::read_frame(&mut stream, 65536).await.unwrap();
    (stream, request)
}

#[tokio::test]
async fn ordinary_desktop_reclaims_an_uncertain_send_only_with_exact_chat_evidence() {
    for scenario in [
        "matched",
        "busy",
        "untrusted",
        "malformed",
        "missing_items",
        "wrong_chat",
        "invalidated",
        "stale_claim",
    ] {
        tokio::time::timeout(Duration::from_secs(8), async {
            let (dir, s) = store().await;
            let ep = dir.path().join("receipt.sock");
            let listener = tokio::net::UnixListener::bind(&ep).unwrap();
            let mut r = registration(ep, "chat", "owner");
            r.caller_thread_id = Some(r.session_id.clone());
            let session = s.register(r).await.unwrap();
            let c = claim(&s, session.key.clone(), dir.path().into()).await;
            let job = c.event["job_id"].as_str().unwrap().to_owned();
            let (lost, send) = tokio::join!(adapters::deliver(&s.config, &c), async {
                let (stream, request) = desktop_call(&listener).await;
                drop(stream);
                request
            });
            assert!(lost.is_err());
            assert_eq!(send["params"]["callId"], c.delivery.id);
            let prompt = send["params"]["arguments"]["prompt"].as_str().unwrap();
            assert!(!prompt.contains(&c.delivery.id));
            // Abandon the leased attempt as if the daemon exited after transmission.
            s.call(|db| {
                db.execute("UPDATE deliveries SET lease_until=0", [])?;
                Ok(())
            }).await.unwrap();
            let mut tasks = tokio::task::JoinSet::new();
            tasks.spawn(agent_job_relay::delivery::worker(s.clone()));
            let (mut stream, read) = desktop_call(&listener).await;
            assert_eq!(read["params"]["tool"], "read_thread");
            assert_eq!(read["params"]["arguments"]["threadId"], "chat");
            assert_eq!(read["params"]["arguments"]["includeOutputs"], true);
            let envelope = format!("<codex_delegation>\n  <source_thread_id>chat</source_thread_id>\n  <input>{prompt}</input>\n</codex_delegation>");
            let matched = json!({"type":"functionCallOutput","id":"steer","namespace":"codex_app",
                "name":"send_message_to_thread","output":{"text":envelope,"truncated":false}});
            let mut copied = matched.clone();
            copied["type"] = json!("agentMessage");
            let mut clipped = matched.clone();
            clipped["output"]["truncated"] = json!(true);
            let mut unrelated = matched.clone();
            unrelated["output"]["text"] = json!(envelope.replace(&job, &id()));
            let mut items = vec![copied, clipped, unrelated];
            if !matches!(scenario, "untrusted" | "busy") {
                items.push(matched);
            }
            let thread = if scenario == "wrong_chat" { "other" } else { "chat" };
            let (status, phase) = if scenario == "untrusted" { ("idle", "completed") } else { ("active", "inProgress") };
            let snapshot = match scenario {
                "malformed" => serde_json::Value::Null,
                "missing_items" => json!({"schemaVersion":1,"thread":{"id":thread,"status":{"type":"idle"}},
                    "turns":[{"id":"previous","status":"completed"}]}),
                _ => json!({"schemaVersion":1,"thread":{"id":thread,"status":{"type":status}},
                    "turns":[{"id":"active-turn","status":phase,"items":items}]}),
            };
            if scenario == "invalidated" {
                s.invalidate(session.key.clone()).await.unwrap();
            } else if scenario == "stale_claim" {
                s.call(|db| {
                    db.execute("UPDATE deliveries SET status='cancelled',token=NULL", [])?;
                    Ok(())
                }).await.unwrap();
            }
            ipc::write_frame(&mut stream,&json!({"jsonrpc":"2.0","id":read["id"],"result":{"success":true,
                "contentItems":[{"type":"inputText","text":snapshot.to_string()}]}})).await.unwrap();
            drop(stream);
            if scenario == "untrusted" {
                let (mut socket, retry) = desktop_call(&listener).await;
                assert_eq!(retry["params"], send["params"]);
                ipc::write_frame(&mut socket, &json!({"jsonrpc":"2.0","id":retry["id"],"result":{"success":true}})).await.unwrap();
            }
            let detail = loop {
                let detail = s.inspect(Some(job.clone()), None, 20).await.unwrap();
                if detail["notifications"]["status"] != "pending" { break detail }
                tokio::time::sleep(Duration::from_millis(10)).await;
            };
            let expected = match scenario {
                "matched" => "delivery_observed",
                "untrusted" => "accepted_by_host",
                "stale_claim" => "cancelled",
                _ => "retry_wait",
            };
            assert_eq!(detail["notifications"]["status"], expected, "{scenario}");
            assert_eq!(detail["notifications"]["agent_execution"], "unconfirmed");
            assert_eq!(detail["deliveries"]["deliveries"][0]["expires_at"], c.delivery.expires_at);
            assert!(!s.complete_claim(c.clone(), Ok("accepted_by_host")).await.unwrap());
            tasks.shutdown().await;
            if scenario == "matched" {
                let audit = s.read(|db| Ok(db.query_row("SELECT details FROM target_recoveries", [], |r| r.get::<_,String>(0))?)).await.unwrap();
                assert!(!audit.contains(prompt));
                let evidence: serde_json::Value = serde_json::from_str(&audit).unwrap();
                assert_eq!(evidence[0]["turn_id"], "active-turn");
                assert_eq!(evidence[0]["item_id"], "steer");
                s.data_policy(Some(agent_job_relay::maintenance::Policy {archive_after_days:0,..Default::default()}), true).await.unwrap();
                s.maintain(true).await.unwrap();
                let cold = s.inspect(Some(job), None, 20).await.unwrap();
                assert_eq!(cold["notifications"], detail["notifications"]);
                let history = s.attempts(c.delivery.id, 0, 10).await.unwrap();
                assert_eq!(history["attempts"][0]["outcome"], "lease_expired");
                assert_eq!(history["attempts"][1]["outcome"], "delivery_observed");
            }
        }).await.unwrap_or_else(|_| panic!("Desktop receipt scenario timed out: {scenario}"));
    }
}
