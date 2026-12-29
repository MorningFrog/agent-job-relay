#![cfg(target_os = "linux")]
mod common;
use agent_job_relay::{
    ai::{self, Permission, Target as AiTarget},
    insights::{
        DigestStatus, DistillTarget, NewTargetInput, ProposalStatus, TargetKind,
        api::{self, DigestQuery, Operation, PolicyQuery},
        dispatch::DispatchRequest,
        store::{self, ProposalFilter},
    },
    ipc::Request,
    maintenance,
    storage::Store,
};
use common::runtime::Rig;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command, time::Duration};

async fn call_insights(r: &Rig, op: Operation) -> Value {
    let payload = serde_json::to_value(op).unwrap();
    r.call(Request::Insights { payload }).await
}

async fn panel(r: &Rig, payload: Value) -> Value {
    r.call(Request::Insights { payload }).await
}

fn git_init(dir: &Path) {
    for args in [
        vec!["init", "-q"],
        vec!["config", "user.name", "Fixture"],
        vec!["config", "user.email", "fixture@example.invalid"],
        vec!["add", "."],
        vec!["commit", "-m", "test: init"],
    ] {
        let out = Command::new("git")
            .args(&args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[tokio::test]
async fn end_to_end_distillation_grouped_dispatch_snapshot_audit_and_worktree_merge() {
    let r = Rig::new().await;

    // 1. Create a Git skills repo and a non-Git parent doc root.
    let skills_root = r.dir.path().join("skills");
    fs::create_dir_all(skills_root.join("adaptive-planning")).unwrap();
    fs::write(
        skills_root.join("adaptive-planning/SKILL.md"),
        "# Adaptive Planning\n\nRevise plans in place.\n",
    )
    .unwrap();
    git_init(&skills_root);

    let docs_root = r.dir.path().join("workspace-docs");
    fs::create_dir_all(&docs_root).unwrap();
    fs::write(docs_root.join("AGENTS.md"), "# Workspace Rules\n").unwrap();

    let skills_canon = fs::canonicalize(&skills_root).unwrap();
    let docs_canon = fs::canonicalize(&docs_root).unwrap();

    // 2. Install a simulated agy CLI that handles:
    //    - Stage-2 read-only distillation (reads targets.json & returns strict JSON proposals)
    //    - Stage-3 unified edits (edits SKILL.md in Git worktree & AGENTS.md in non-Git root)
    let cli = r.dir.path().join("agy-insights-fixture");
    let script = format!(
        r#"#!/bin/sh
case "$1" in
--version) echo fixture; exit 0;;
models) printf 'tiny-low\tTiny (Low)\n'; exit 0;;
esac
IFS= read -r data
if [ -f digest.json ] && [ -f targets.json ]; then
  resp='{{"proposals":[{{"target_kind":"skill","target_root":"{skills}","target_paths":["adaptive-planning/SKILL.md"],"category":"planning","severity":"high","topic_slug":"todo-compaction","title":"Compact completed TODO entries","summary":"TODO grew unbounded across compactions.","proposed_change":"Roll completed items into milestones periodically.","evidence_excerpt":"TODO.md reached 149KB"}},{{"target_kind":"workspace_doc","target_root":"{docs}","target_paths":["AGENTS.md"],"category":"operational","severity":"medium","topic_slug":"hdd-stagger","title":"Stagger archive HDD writes","summary":"Concurrent archive writes degraded throughput.","proposed_change":"Stagger cold-archive copy and readback passes.","evidence_excerpt":"HDD contention observed"}}]}}'
  printf '{{"event":"result","result":{{"status":"SUCCESS","response":"%s","conversation_id":"00000000-0000-4000-8000-000000000201","usage":{{"output_tokens":42}}}}}}\n' "$(printf '%s' "$resp" | sed 's/\\/\\\\/g; s/"/\\"/g')"
  exit 0
fi
if [ -f adaptive-planning/SKILL.md ]; then
  printf '\n- Periodically archive completed TODO entries.\n' >> adaptive-planning/SKILL.md
fi
if [ -f AGENTS.md ]; then
  printf '\n- Stagger concurrent HDD archive writes and readbacks.\n' >> AGENTS.md
fi
echo '{{"event":"result","result":{{"status":"SUCCESS","response":"applied","conversation_id":"00000000-0000-4000-8000-000000000202","usage":{{"output_tokens":12}}}}}}'
"#,
        skills = skills_canon.display(),
        docs = docs_canon.display()
    );
    fs::write(&cli, script).unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();

    ai::configure(
        &r.config,
        "agy",
        ai::Settings {
            path: Some(cli),
            default_model: Some("tiny-low".into()),
            ..Default::default()
        },
    )
    .unwrap();

    // 3. Register both targets via daemon IPC (same handler as CLI & Web).
    call_insights(
        &r,
        Operation::AddTarget {
            target: NewTargetInput {
                kind: TargetKind::SkillRoot,
                name: Some("skills".into()),
                root_path: skills_canon.clone(),
                include_globs: vec![],
                enabled: true,
            },
        },
    )
    .await;
    call_insights(
        &r,
        Operation::AddTarget {
            target: NewTargetInput {
                kind: TargetKind::DocRoot,
                name: Some("workspace-docs".into()),
                root_path: docs_canon.clone(),
                include_globs: vec![],
                enabled: true,
            },
        },
    )
    .await;

    // 4. Seed one deterministic digest and trigger Stage-2 read-only distillation.
    let store = Store::new(r.config.clone());
    let digest = store
        .call({
            let docs_s = docs_canon.to_string_lossy().into_owned();
            move |db| {
                let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                let d = store::insert_digest(
                    &tx,
                    None,
                    "thread-e2e-1",
                    &docs_s,
                    &["todo_checked>=40".into()],
                    &json!({"todo_checked": 576}),
                    &json!({"thread_id": "thread-e2e-1", "doc_health": {"todo_checked": 576}}),
                    DigestStatus::Created,
                    None,
                )?;
                tx.commit()?;
                Ok(d)
            }
        })
        .await
        .unwrap();

    let distill = call_insights(
        &r,
        Operation::DistillDigest {
            digest_id: digest.id.clone(),
            distill_target: DistillTarget {
                target: AiTarget {
                    tool: "agy".into(),
                    instance: None,
                    model: "tiny-low".into(),
                    effort: None,
                },
                preference: None,
                timeout_seconds: 60,
            },
            target_ids: vec![],
        },
    )
    .await;
    assert_eq!(distill["status"], "distilling");

    // Wait for Stage-2 distillation job to finish and reconcile into proposals.
    let mut overview = Value::Null;
    for _ in 0..80 {
        overview = call_insights(&r, Operation::Overview).await;
        if overview["proposals"]
            .as_array()
            .is_some_and(|a| a.len() == 2)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let proposals = overview["proposals"].as_array().unwrap();
    assert_eq!(
        proposals.len(),
        2,
        "expected 2 distilled proposals, got overview: {overview}"
    );
    assert_eq!(overview["digests"][0]["status"], "distilled");
    assert_eq!(overview["digests"][0]["distill_tool"], "agy");
    assert_eq!(overview["digests"][0]["distill_model"], "tiny-low");
    for p in proposals {
        assert_eq!(p["distill_tool"], "agy");
        assert_eq!(p["distill_model"], "tiny-low");
        assert_eq!(p["evidence"][0]["distill_tool"], "agy");
        assert_eq!(p["evidence"][0]["distill_model"], "tiny-low");
    }

    // 5. Verify read-only MCP queries read the exact state without mutations.
    let ro = Store::readonly(r.config.clone());
    let mcp_p = api::mcp_proposals(&ro, ProposalFilter::default())
        .await
        .unwrap();
    assert_eq!(mcp_p["count"], 2);
    let mcp_d = api::mcp_digests(&ro, DigestQuery::default()).await.unwrap();
    assert_eq!(mcp_d["count"], 1);
    let mcp_pol = api::mcp_policies(&ro, PolicyQuery::default())
        .await
        .unwrap();
    assert_eq!(mcp_pol["count"], 0);

    let analyses = panel(
        &r,
        json!({"op":"browse","page":{"section":"analyses","id":digest.id}}),
    )
    .await;
    assert_eq!(
        analyses["items"][0]["outcome"]["created"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let first = panel(
        &r,
        json!({"op":"browse","page":{"section":"suggestions","status":"pending"},"limit":1}),
    )
    .await;
    assert_eq!(first["total"], 2);
    let second = panel(&r, json!({"op":"browse","page":{"section":"suggestions","status":"pending"},"offset":1,"limit":1})).await;
    assert_ne!(first["items"][0]["id"], second["items"][0]["id"]);
    call_insights(
        &r,
        Operation::SetProposalStatus {
            id: first["items"][0]["id"].as_str().unwrap().to_owned(),
            status: ProposalStatus::Approved,
            reason: None,
            suppress_days: None,
        },
    )
    .await;
    assert_eq!(
        call_insights(&r, Operation::Summary).await["pending_count"],
        1
    );
    let pending = panel(
        &r,
        json!({"op":"browse","page":{"section":"suggestions","status":"pending"}}),
    )
    .await;
    assert_eq!(pending["total"], 1);
    assert_eq!(pending["items"][0]["id"], second["items"][0]["id"]);
    assert_eq!(
        fs::read_to_string(docs_canon.join("AGENTS.md")).unwrap(),
        "# Workspace Rules\n"
    );

    // 6. Preview unified dispatch grouping across Git skill root + non-Git doc root.
    let pids: Vec<String> = proposals
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect();
    let preview = call_insights(
        &r,
        Operation::PreviewDispatch {
            proposal_ids: pids.clone(),
        },
    )
    .await;
    let groups = preview["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert!(
        groups
            .iter()
            .any(|g| g["is_git_repo"] == true && g["verification"] == "git_worktree")
    );
    assert!(
        groups
            .iter()
            .any(|g| g["is_git_repo"] == false && g["verification"] == "snapshot_hash")
    );

    // 7. Approve and dispatch both proposals in one unified action.
    let dispatched = call_insights(
        &r,
        Operation::Dispatch {
            request: DispatchRequest {
                proposal_ids: pids.clone(),
                target: AiTarget {
                    tool: "agy".into(),
                    instance: None,
                    model: "tiny-low".into(),
                    effort: None,
                },
                preference: None,
                mode: None,
                permission: Some(Permission::Edit),
                git_commit: false,
                reviewer_note: Some("Keep formatting concise.".into()),
                timeout_seconds: 60,
                user_authorized: true,
            },
        },
    )
    .await;
    assert_eq!(
        dispatched["dispatch"]["group_jobs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Wait for both grouped AI delegation jobs to complete and reconcile.
    let mut final_props = Vec::new();
    for _ in 0..100 {
        overview = call_insights(&r, Operation::Overview).await;
        final_props = overview["proposals"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if final_props
            .iter()
            .all(|p| p["status"] != "dispatched" && p["status"] != "pending")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let skill_prop = final_props
        .iter()
        .find(|p| p["target_kind"] == "skill")
        .unwrap();
    let doc_prop = final_props
        .iter()
        .find(|p| p["target_kind"] == "workspace_doc")
        .unwrap();

    assert_eq!(
        skill_prop["status"], "applied_in_worktree",
        "skill proposal: {skill_prop}"
    );
    assert_eq!(
        doc_prop["status"], "applied",
        "non-Git doc proposal: {doc_prop}"
    );

    // Non-Git doc root was updated in-place and verified by SHA-256 snapshot audit.
    let docs_text = fs::read_to_string(docs_canon.join("AGENTS.md")).unwrap();
    assert!(docs_text.contains("Stagger concurrent HDD archive writes"));

    // Main Git skills repo is STILL untouched before user-triggered merge!
    let skills_before =
        fs::read_to_string(skills_canon.join("adaptive-planning/SKILL.md")).unwrap();
    assert!(!skills_before.contains("Periodically archive completed TODO entries."));

    let inbox = panel(&r, json!({"op":"workspace"})).await;
    let changes = panel(&r, json!({"op":"browse","page":{"section":"changes"}})).await;
    assert_eq!(changes["total"], 2);
    let waiting = panel(
        &r,
        json!({"op":"browse","page":{"section":"changes","state":"ready"}}),
    )
    .await;
    assert_eq!(waiting["total"], 1);
    assert_eq!(waiting["total"], inbox["ready_count"]);
    assert_eq!(waiting["items"][0]["target_root"], json!(skills_canon));
    assert_eq!(
        waiting["items"][0]["changed_files"],
        json!(["adaptive-planning/SKILL.md"])
    );

    // 8. Explicitly merge from isolated worktree back into skills repo.
    let merge_res = call_insights(
        &r,
        Operation::MergeWorktree {
            id: skill_prop["id"].as_str().unwrap().to_owned(),
            keep_worktree: false,
        },
    )
    .await;
    assert_eq!(merge_res["worktree_removed"], true);
    let skills_after = fs::read_to_string(skills_canon.join("adaptive-planning/SKILL.md")).unwrap();
    assert!(skills_after.contains("Periodically archive completed TODO entries."));

    let after_prop = call_insights(
        &r,
        Operation::GetProposal {
            id: skill_prop["id"].as_str().unwrap().to_owned(),
        },
    )
    .await;
    assert_eq!(
        after_prop["proposal"]["status"],
        ProposalStatus::Merged.as_str()
    );

    let merged = panel(
        &r,
        json!({"op":"browse","page":{"section":"changes","state":"merged"}}),
    )
    .await;
    assert_eq!(merged["total"], 1);
    assert_eq!(panel(&r, json!({"op":"workspace"})).await["ready_count"], 0);

    // 9. Verify backup restore fences any in-flight distilling digest.
    let in_flight = store
        .call({
            let docs_s = docs_canon.to_string_lossy().into_owned();
            move |db| {
                let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                let d = store::insert_digest(
                    &tx,
                    None,
                    "thread-restore",
                    &docs_s,
                    &["manual_scan".into()],
                    &json!({}),
                    &json!({}),
                    DigestStatus::Distilling,
                    None,
                )?;
                tx.commit()?;
                Ok(d)
            }
        })
        .await
        .unwrap();

    let backup = store.backup().await.unwrap();
    let from = std::path::PathBuf::from(backup["path"].as_str().unwrap());
    let restored_dir = r.dir.path().join("restored-insights");
    maintenance::restore(from, restored_dir.clone())
        .await
        .unwrap();
    let restored_store =
        Store::readonly(agent_job_relay::config::Config::new(Some(restored_dir)).unwrap());
    let fenced = restored_store
        .read({
            let did = in_flight.id.clone();
            move |db| store::get_digest(db, &did)
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fenced.status, DigestStatus::DistillFailed);
}

#[tokio::test]
async fn reviewed_analysis_pins_material_and_rejects_other_registered_directories() {
    let r = Rig::new().await;
    let project = r.dir.path().join("app");
    let other = r.dir.path().join("other");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&other).unwrap();
    fs::write(project.join("AGENTS.md"), "run tests here").unwrap();
    fs::write(other.join("README.md"), "PRIVATE OTHER DOCUMENT").unwrap();
    std::os::unix::fs::symlink(&other, project.join("docs")).unwrap();
    let outside = call_insights(
        &r,
        Operation::AddTarget {
            target: NewTargetInput {
                kind: TargetKind::DocRoot,
                root_path: other.clone(),
                name: None,
                include_globs: vec![],
                enabled: true,
            },
        },
    )
    .await["target"]
        .clone();
    let store = Store::new(r.config.clone());
    let did = store
        .call({
            let project = project.clone();
            move |db| {
                Ok(store::insert_digest(
                    db,
                    None,
                    "one",
                    &project.to_string_lossy(),
                    &["manual_scan".into()],
                    &json!({}),
                    &json!({"user_messages":[{"excerpt":"record the test command"}]}),
                    DigestStatus::Created,
                    None,
                )?
                .id)
            }
        })
        .await
        .unwrap();
    let preview = || {
        r.call(Request::Insights {
            payload: json!({"op":"preview_analysis","digest_id":did}),
        })
    };
    let first = preview().await;
    assert_eq!(first["targets"].as_array().unwrap().len(), 1);
    assert_eq!(first["targets"][0]["root_path"], json!(project));
    assert_eq!(first["documents"][0]["text"], "run tests here");
    assert!(!first.to_string().contains("PRIVATE OTHER DOCUMENT"));
    let submit = |review: &Value| Request::Insights {
        payload: json!({
            "op":"start_analysis","digest_id":did,"review":review["review"],
            "target_ids":[review["targets"][0]["id"]],
            "distill_target":{"target":{"tool":"agy","model":"tiny-low"},"timeout_seconds":60},
        }),
    };
    fs::write(project.join("AGENTS.md"), "changed").unwrap();
    let stale = agent_job_relay::ipc::call(&r.config, submit(&first))
        .await
        .unwrap_err();
    assert!(stale.to_string().contains("review"), "{stale}");
    assert!(store.list(0, 10).await.unwrap().is_empty());

    let cli = r.dir.path().join("agy-scope-fixture");
    fs::write(&cli, format!(r#"#!/bin/sh
case "$1" in
--version) echo fixture; exit 0;;
models) printf 'tiny-low\tTiny (Low)\n'; exit 0;;
esac
IFS= read -r data
if grep -Rq 'PRIVATE OTHER DOCUMENT' . || grep -qF '{other}' targets.json existing_proposals.json; then exit 31; fi
resp='{{"proposals":[{{"target_kind":"workspace_doc","target_root":"{other}","target_paths":["README.md"],"category":"operational","severity":"medium","topic_slug":"test","title":"Wrong project","summary":"Test command","proposed_change":"Run tests","evidence_excerpt":"record the test command"}}]}}'
printf '{{"event":"result","result":{{"status":"SUCCESS","response":"%s","conversation_id":"00000000-0000-4000-8000-000000000201"}}}}\n' "$(printf '%s' "$resp" | sed 's/"/\\"/g')"
"#, other=other.display())).unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    ai::configure(
        &r.config,
        "agy",
        ai::Settings {
            path: Some(cli),
            default_model: Some("tiny-low".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let reviewed = preview().await;
    assert_ne!(first["review"], reviewed["review"]);
    let started = r.call(submit(&reviewed)).await;
    let job_id = started["distill_job_id"].as_str().unwrap();
    assert_ne!(outside["id"], reviewed["targets"][0]["id"]);
    r.state(job_id, &["completed"]).await;
    let overview = call_insights(&r, Operation::Overview).await;
    assert_eq!(overview["digests"][0]["status"], "distill_failed");
    assert!(
        overview["digests"][0]["error"]
            .as_str()
            .unwrap()
            .contains("unauthorized target_root")
    );
    assert_eq!(overview["proposals"], json!([]));
    assert!(
        agent_job_relay::ipc::call(&r.config, submit(&reviewed))
            .await
            .is_err()
    );
    assert_eq!(store.list(0, 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn v19_history_and_disabled_rules_survive_upgrade_and_restore() {
    let dir = tempfile::tempdir_in(common::root()).unwrap();
    let config = agent_job_relay::config::Config::new(Some(dir.path().join("profile"))).unwrap();
    config.prepare().unwrap();
    let store = Store::new(config.clone());
    store.init().await.unwrap();
    let rule = api::handle(
        &store,
        Operation::SavePolicy {
            policy: agent_job_relay::insights::starter_presets()
                .remove(0)
                .policy,
        },
    )
    .await
    .unwrap();
    let summary = store
        .call(move |db| {
            let digest = store::insert_digest(
                db,
                None,
                "prior-chat",
                "",
                &["manual_scan".into()],
                &json!({"new_items": 2}),
                &json!({"user_messages":[{"excerpt":"review later"}]}),
                DigestStatus::Created,
                None,
            )?;
            db.execute_batch(
                "DROP TABLE insight_analyses; DROP TABLE insight_rule_progress;
            DROP TABLE insight_rule_settings; PRAGMA user_version=19;",
            )?;
            Ok(digest)
        })
        .await
        .unwrap();
    let backup = store.backup().await.unwrap();
    let copy = dir.path().join("copy");
    maintenance::restore(backup["path"].as_str().unwrap().into(), copy.clone())
        .await
        .unwrap();
    store.init().await.unwrap();
    for cfg in [
        config,
        agent_job_relay::config::Config::new(Some(copy)).unwrap(),
    ] {
        let reader = Store::readonly(cfg);
        let policies = api::mcp_policies(&reader, PolicyQuery::default())
            .await
            .unwrap();
        assert_eq!(policies["policies"][0], rule["policy"]);
        assert_eq!(policies["policies"][0]["enabled"], false);
        let digests = api::mcp_digests(&reader, DigestQuery::default())
            .await
            .unwrap();
        assert_eq!(digests["digests"][0], json!(summary));
        assert!(reader.list(0, 10).await.unwrap().is_empty());
    }
}
