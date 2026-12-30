#![cfg(target_os = "linux")]
mod common;
use agent_job_relay::{
    ai::{self, Mode, Target, Task},
    core::*,
    ipc::{self, Request},
};
use common::runtime::Rig;
use serde_json::Value;
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

async fn fixture() -> (Rig, StartSpec) {
    let r = Rig::new().await;
    let cwd = r.dir.path().join("repo");
    fs::create_dir(&cwd).unwrap();
    for args in [
        vec!["init", "-q"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "test: start",
        ],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&cwd)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let cli = r.dir.path().join("agy");
    fs::write(&cli,r#"#!/bin/sh
case "$1" in
--version) echo fixture; exit;;
models) printf 'tiny-low\tTiny (Low)\n'; exit;;
esac
test "$AJR_AI_CHILD" = 1 && test -z "$CODEX_THREAD_ID" || exit 23
echo 1 >> ../launches
printf '%s\n' "$@" > ../arguments
IFS= read -r data
case "$data" in
*tool-denied*) echo '{"event":"init","init":{"permission_mode":"request-review"}}'
echo '{"event":"result","result":{"status":"SUCCESS","response":"","denied_actions":[{"action":"command","display_name":"Bash"}]}}'; exit;;
*false-receipt*) echo '{"event":"result","result":{"status":"SUCCESS","response":"ok","conversation_id":"wrong"}}'; exit;;
*simulate-delay*) sleep 40;;
*bad*) echo '{"event":"result","result":{"status":"ERROR","error":"denied"}}'; exit;;
*long-answer*) echo bad > unexpected
echo '{"event":"step_update","step_update":{"tool_info":{"output":"private"}}}'
printf '{"event":"result","result":{"status":"SUCCESS","response":"'
printf '%030000d' 0 | sed 's/0/文/g'
printf '最后"}}\n'; exit;;
*unexpected-file*) echo bad > unexpected;;
esac
echo '{"event":"result","result":{"status":"SUCCESS","response":"done","conversation_id":"00000000-0000-4000-8000-000000000123","usage":{"output_tokens":3}}}'
"#).unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    ai::configure(
        &r.config,
        "agy",
        ai::Settings {
            path: Some(cli),
            ..Default::default()
        },
    )
    .unwrap();
    let task = Task {
        target: Target {
            tool: "agy".into(),
            model: "tiny-low".into(),
            ..Default::default()
        },
        user_authorized: true,
        prompt: "hello $(touch leak)".into(),
        ..Default::default()
    };
    (r, task.spec(cwd, "one".into(), 10))
}
fn task(spec: &mut StartSpec) -> &mut Task {
    let CommandSpec::Agent { task } = &mut spec.command else {
        panic!()
    };
    task
}
async fn start(r: &Rig, spec: &StartSpec) -> Value {
    r.call(Request::Start { spec: spec.clone() }).await["job"].clone()
}
async fn rejected(r: &Rig, spec: &StartSpec, reason: &str) {
    let err = ipc::call(&r.config, Request::Start { spec: spec.clone() })
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains(reason), "{err}");
}
#[tokio::test]
async fn authorized_stdin_exact_model_and_budget_survive_daemon_loss() {
    let (mut r, mut spec) = fixture().await;
    task(&mut spec).user_authorized = false;
    rejected(&r, &spec, "authorization").await;
    task(&mut spec).user_authorized = true;
    task(&mut spec).target.effort = Some("high".into());
    rejected(&r, &spec, "model").await;
    task(&mut spec).target.effort = Some("low".into());
    task(&mut spec).request_id = Some("request".into());
    let job = start(&r, &spec).await;
    let id = job["job_id"].as_str().unwrap();
    let result = r.state(id, &["completed"]).await;
    assert_eq!(result["ai"]["result"]["usage"]["output_tokens"], 3);
    r.crash();
    r.boot().await;
    assert_eq!(start(&r, &spec).await["run_id"], job["run_id"]);
    spec.idempotency_key = Some("two".into());
    rejected(&r, &spec, "budget").await;
    assert_eq!(
        fs::read_to_string(r.dir.path().join("launches")).unwrap(),
        "1\n"
    );
    assert!(!spec.cwd.join("leak").exists());
}
#[tokio::test]
async fn zero_exit_business_failure_and_unexpected_changes_fail_closed() {
    let (r, mut spec) = fixture().await;
    task(&mut spec).context = Some("文".repeat(6000));
    rejected(&r, &spec, "18000 UTF-8 bytes").await;
    task(&mut spec).context = None;
    task(&mut spec).prompt = "tool-denied".into();
    let job = start(&r, &spec).await;
    let result = r.state(job["job_id"].as_str().unwrap(), &["failed"]).await;
    assert_eq!(result["ai"]["result"]["denied_actions"][0], "Bash");
    assert_eq!(result["ai"]["result"]["permission_mode"], "request-review");
    assert!(result["ai"]["result"]["error"].is_string());
    spec.idempotency_key = Some("bad".into());
    task(&mut spec).prompt = "bad".into();
    let job = start(&r, &spec).await;
    let result = r.state(job["job_id"].as_str().unwrap(), &["failed"]).await;
    assert_eq!(result["exit_code"], 0);
    assert_eq!(result["ai"]["result"]["summary"], "denied");
    task(&mut spec).prompt = "unexpected-file".into();
    spec.idempotency_key = Some("write".into());
    let job = start(&r, &spec).await;
    let result = r.state(job["job_id"].as_str().unwrap(), &["failed"]).await;
    assert_eq!(result["ai"]["result"]["changed_files"][0], "unexpected");
    assert_eq!(result["ai"]["result"]["cli_success"], true);
    assert_eq!(result["ai"]["result"]["success"], false);
}

#[tokio::test]
async fn configured_defaults_are_pinned_and_explicit_scope_wins() {
    let (r, mut spec) = fixture().await;
    let mut policy = ai::Settings {
        path: Some(r.dir.path().join("agy")),
        default_model: Some("tiny-low".into()),
        default_effort: Some("low".into()),
        default_permission: ai::Permission::SandboxEdit,
        ..Default::default()
    };
    assert!(ai::configure(&r.config, "codex", policy.clone()).is_err());
    ai::configure(&r.config, "agy", policy.clone()).unwrap();
    task(&mut spec).mode = Mode::Configured;
    task(&mut spec).target.model.clear();
    let job = start(&r, &spec).await;
    let id = job["job_id"].as_str().unwrap();
    let result = r.state(id, &["completed"]).await;
    let plan = &result["ai"]["target"];
    assert_eq!(plan["mode"], "workspace-edit");
    assert_eq!(plan["model"], "tiny-low");
    assert_eq!(plan["effort"], "low");
    assert_eq!(plan["permission"], "sandbox-edit");
    assert_eq!(result["command"]["task"]["target"]["model"], "");
    let args = || fs::read_to_string(r.dir.path().join("arguments")).unwrap();
    assert!(args().contains("--sandbox\n--settings\n{\"toolPermission\":\"proceed-in-sandbox\"}"));
    assert!(args().contains("--disable-slash-commands"));
    assert!(!args().contains("dangerously-skip"));
    let mut review = spec.clone();
    review.idempotency_key = Some("readonly".into());
    task(&mut review).mode = Mode::IsolatedReadOnly;
    task(&mut review).permission = Some(ai::Permission::SandboxEdit);
    rejected(&r, &review, "permission conflicts").await;
    task(&mut review).permission = None;
    let other = start(&r, &review).await;
    let completed = r
        .state(other["job_id"].as_str().unwrap(), &["completed"])
        .await;
    assert!(completed["ai"]["target"]["worktree"].is_string());
    let review_args = args();
    assert!(review_args.contains("--mode\nplan\n"));
    assert!(!review_args.contains("--disable-slash-commands"));
    assert!(!review_args.contains("--sandbox"));
    policy.default_permission = ai::Permission::ReadOnly;
    policy.default_effort = Some("high".into());
    ai::configure(&r.config, "agy", policy).unwrap();
    assert_eq!(start(&r, &spec).await["ai"]["target"], *plan);
    spec.idempotency_key = Some("new".into());
    rejected(&r, &spec, "model/effort").await;
    task(&mut spec).target.effort = Some("low".into());
    assert_eq!(start(&r, &spec).await["ai"]["target"]["mode"], "read-only");
}
#[tokio::test]
async fn conflicting_edits_are_rejected_and_stop_terminates_the_tree() {
    let (r, mut spec) = fixture().await;
    task(&mut spec).prompt = "simulate-delay".into();
    task(&mut spec).mode = Mode::WorkspaceEdit;
    let job = start(&r, &spec).await;
    let id = job["job_id"].as_str().unwrap();
    r.state(id, &["running"]).await;
    spec.idempotency_key = Some("other".into());
    rejected(&r, &spec, "overlapping").await;
    r.call(Request::Stop {
        job_id: id.into(),
        grace_seconds: 0,
        wait_seconds: 1,
        notify: true,
    })
    .await;
    r.state(id, &["cancelled"]).await;
}

#[tokio::test]
async fn isolated_edits_remain_in_the_pinned_worktree() {
    let (r, mut spec) = fixture().await;
    task(&mut spec).mode = Mode::Isolated;
    task(&mut spec).prompt = "unexpected-file".into();
    task(&mut spec).write_paths = vec!["unexpected".into()];
    let job = start(&r, &spec).await;
    let result = r
        .state(job["job_id"].as_str().unwrap(), &["completed"])
        .await;
    let path = std::path::Path::new(result["ai"]["target"]["worktree"].as_str().unwrap());
    assert!(path.join("unexpected").exists());
    assert!(!spec.cwd.join("unexpected").exists());
}

#[tokio::test]
async fn follow_up_pins_the_previous_session_and_rejects_false_receipts() {
    let (r, mut spec) = fixture().await;
    let job = start(&r, &spec).await;
    let id = job["job_id"].as_str().unwrap();
    r.state(id, &["completed"]).await;
    task(&mut spec).previous_job = Some(id.to_owned());
    spec.idempotency_key = Some("follow".into());
    rejected(&r, &spec, "cannot replace").await;
    task(&mut spec).target = Default::default();
    let follow = start(&r, &spec).await;
    let result = r
        .state(follow["job_id"].as_str().unwrap(), &["completed"])
        .await;
    assert_eq!(
        result["ai"]["target"]["session_id"],
        "00000000-0000-4000-8000-000000000123"
    );
    spec.idempotency_key = Some("third".into());
    task(&mut spec).prompt = "false-receipt".into();
    let follow = start(&r, &spec).await;
    let failed = r
        .state(follow["job_id"].as_str().unwrap(), &["failed"])
        .await;
    assert_eq!(
        failed["ai"]["result"]["error"],
        "target session receipt mismatch"
    );
}

#[tokio::test]
async fn parallel_reviews_resolve_only_authorized_candidates_and_keep_pinned_retries() {
    let (r, mut spec) = fixture().await;
    let mut settings = ai::Settings {
        path: Some(r.dir.path().join("agy")),
        ..Default::default()
    };
    settings
        .preferences
        .insert("review".into(), "tiny-low".into());
    ai::configure(&r.config, "agy", settings.clone()).unwrap();
    let mut peer = spec.clone();
    peer.idempotency_key = Some("peer".into());
    let target = task(&mut peer).target.clone();
    task(&mut peer).target.model = "unlisted".into();
    rejected(&r, &peer, "model").await;
    task(&mut peer).alternatives.push(target);
    task(&mut peer).prompt = "bad".into();
    task(&mut spec).preference = Some("review".into());
    task(&mut spec).target.model.clear();
    let response = r
        .call(Request::StartBatch {
            specs: vec![spec.clone(), peer],
            workflow: None,
        })
        .await;
    assert_eq!(response["accepted"], 2);
    let first = &response["results"][0]["result"]["job"];
    let second = &response["results"][1]["result"]["job"];
    r.state(first["job_id"].as_str().unwrap(), &["completed"])
        .await;
    r.state(second["job_id"].as_str().unwrap(), &["failed"])
        .await;
    settings.disabled = true;
    ai::configure(&r.config, "agy", settings).unwrap();
    assert_eq!(start(&r, &spec).await["run_id"], first["run_id"]);
    spec.idempotency_key = Some("next".into());
    rejected(&r, &spec, "disabled").await;
}

#[tokio::test]
async fn turbo_is_a_per_task_grant_even_when_preselected() {
    let (r, mut spec) = fixture().await;
    let policy = ai::Settings {
        path: Some(r.dir.path().join("agy")),
        default_permission: ai::Permission::Turbo,
        ..Default::default()
    };
    ai::configure(&r.config, "agy", policy).unwrap();
    task(&mut spec).mode = Mode::Configured;
    rejected(&r, &spec, "Explicitly authorize").await;
    task(&mut spec).permission = Some(ai::Permission::FullAccess);
    rejected(&r, &spec, "unsupported permission").await;
    assert!(!r.dir.path().join("launches").exists());
    task(&mut spec).permission = Some(ai::Permission::Turbo);
    let j = start(&r, &spec).await;
    let id = j["job_id"].as_str().unwrap();
    r.state(id, &["completed"]).await;
    let args = fs::read_to_string(r.dir.path().join("arguments")).unwrap();
    assert!(args.contains("--dangerously-skip-permissions"));
    spec.idempotency_key = Some("follow".into());
    task(&mut spec).mode = Mode::WorkspaceEdit;
    task(&mut spec).previous_job = Some(id.into());
    task(&mut spec).target = Target::default();
    task(&mut spec).permission = None;
    rejected(&r, &spec, "permission must match").await;
}

#[tokio::test]
async fn transcript_recovers_a_long_answer_across_pages_after_a_failed_audit() {
    let (r, mut spec) = fixture().await;
    task(&mut spec).prompt = "long-answer".into();
    task(&mut spec).context = Some("input context".into());
    let job = start(&r, &spec).await;
    let id = job["job_id"].as_str().unwrap();
    let result = r.state(id, &["failed"]).await;
    assert_eq!(result["ai"]["result"]["summary_truncated"], true);
    let store = agent_job_relay::storage::Store::readonly(r.config.clone());
    let read = |run, input, cursor| ai::transcript(&store, id.into(), run, input, cursor);
    assert!(read(Some("another-run".into()), false, None).await.is_err());
    let page = read(None, true, None).await.unwrap();
    assert_eq!(page["input"]["context"], "input context");
    assert!(page["audit_error"].is_string());
    let answer = "文".repeat(30000) + "最后";
    assert_eq!(page["response"], answer);
    assert!(!page.to_string().contains("private"));
    let mut text = String::new();
    loop {
        let page = read(None, false, Some(text.len())).await.unwrap();
        assert!(page.get("input").is_none());
        text.push_str(page["response"].as_str().unwrap());
        if page["next_cursor"].is_null() {
            break;
        }
        assert_eq!(text.len(), page["next_cursor"].as_u64().unwrap() as usize);
    }
    assert_eq!(answer, text);
    let path = r
        .config
        .run_dir(job["run_id"].as_str().unwrap())
        .join("stdout.log");
    let raw = fs::read_to_string(&path).unwrap();
    fs::write(path, raw.replace("最后", "改写")).unwrap();
    assert!(read(None, true, None).await.is_err());
}

#[tokio::test]
async fn obsolete_pinned_codex_is_rejected_before_model_discovery_or_admission() {
    let (r, mut spec) = fixture().await;
    let cli = r.dir.path().join("codex");
    fs::write(
        &cli,
        "#!/bin/sh\ntest \"$1\" = --version || exit 17\necho codex-cli 0.179.1\n",
    )
    .unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    ai::configure(
        &r.config,
        "codex",
        ai::Settings {
            path: Some(cli),
            ..Default::default()
        },
    )
    .unwrap();
    task(&mut spec).target.tool = "codex".into();
    rejected(&r, &spec, "codex update").await;
    task(&mut spec).target.tool = "agy".into();
    let job = start(&r, &spec).await;
    r.state(job["job_id"].as_str().unwrap(), &["completed"])
        .await;
}
