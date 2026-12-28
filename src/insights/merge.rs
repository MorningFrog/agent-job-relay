//! Explicit user-triggered Merge/Apply from an isolated Git worktree back into
//! the target repository working tree. Fails closed if the target repo is dirty,
//! if an active Codex turn holds that workspace, or if patch application conflicts.
use super::*;
use crate::storage::Store;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::io::AsyncWriteExt;

async fn run_git(cwd: &Path, args: &[&str], stdin_bytes: Option<&[u8]>) -> Result<String> {
    let mut cmd = tokio::process::Command::new("git");
    cmd.args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
        .args(args)
        .current_dir(cwd)
        .stdin(if stdin_bytes.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        cmd.env_remove(var);
    }
    tokio::time::timeout(Duration::from_secs(15), async {
        let mut child = cmd.spawn().context("cannot spawn git")?;
        if let Some(bytes) = stdin_bytes
            && let Some(mut stdin) = child.stdin.take()
        {
            stdin.write_all(bytes).await?;
            stdin.shutdown().await?;
        }
        let out = child.wait_with_output().await?;
        ensure!(
            out.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok::<_, anyhow::Error>(String::from_utf8_lossy(&out.stdout).into_owned())
    })
    .await?
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    a == b || a.starts_with(b) || b.starts_with(a)
}

async fn ensure_no_active_codex_turn(store: &Store, target_root: &Path) -> Result<()> {
    let target = target_root.to_path_buf();
    store
        .read(move |db| {
            let mut stmt = db.prepare(
                "SELECT thread_id, cwd, state FROM codex_sessions WHERE state='active' OR last_turn_status='inProgress'",
            )?;
            for row in stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })? {
                let (tid, cwd, st) = row?;
                if cwd.is_empty() {
                    continue;
                }
                let session_path = Path::new(&cwd)
                    .canonicalize()
                    .map(crate::platform::normalized_path)
                    .unwrap_or_else(|_| PathBuf::from(&cwd));
                ensure!(
                    !paths_overlap(&target, &session_path),
                    "refusing merge: active Codex session {tid} ({st}) currently holds overlapping workspace {cwd}"
                );
            }
            Ok(())
        })
        .await
}

/// Apply changes produced in an isolated AI delegation worktree into the clean,
/// idle main repository working tree, and optionally remove the detached worktree.
pub async fn merge_from_worktree(
    store: &Store,
    proposal_or_dispatch_id: &str,
    keep_worktree: bool,
) -> Result<Value> {
    crate::core::validate_id(proposal_or_dispatch_id)?;
    let lookup = proposal_or_dispatch_id.to_owned();
    let (target_root, worktree_path, base_commit, apply_job_id, allowed_paths) = store
        .read(move |db| {
            let prop = if let Some(p) = store::get_proposal(db, &lookup)? {
                p
            } else if let Some(d) = store::get_dispatch(db, &lookup)? {
                d.group_jobs
                    .iter()
                    .find_map(|g| {
                        g.proposal_ids.first().and_then(|pid| {
                            store::get_proposal(db, pid)
                                .ok()
                                .flatten()
                                .filter(|p| p.status == ProposalStatus::AppliedInWorktree)
                        })
                    })
                    .context("no applied_in_worktree proposal found in this dispatch")?
            } else {
                anyhow::bail!("proposal or dispatch {lookup} not found");
            };
            ensure!(
                prop.status == ProposalStatus::AppliedInWorktree,
                "proposal {} is in status {}; expected applied_in_worktree",
                prop.id,
                prop.status.as_str()
            );
            let wt = prop
                .worktree_path
                .clone()
                .context("proposal has no recorded worktree_path")?;
            let job_id = prop
                .apply_job_id
                .clone()
                .context("proposal has no recorded apply_job_id")?;
            let job = crate::storage::read_job(db, &job_id)?;
            let base = job
                .ai
                .as_ref()
                .and_then(|a| a["result"]["base_commit"].as_str())
                .map(String::from)
                .context("missing recorded base_commit on apply job")?;
            let mut all_paths = Vec::new();
            let mut stmt = db.prepare(
                "SELECT target_paths_json FROM insight_proposals WHERE worktree_path=? AND status='applied_in_worktree'",
            )?;
            for row in stmt.query_map([&wt], |r| r.get::<_, String>(0))? {
                let ps: Vec<String> = serde_json::from_str(&row?)?;
                for p in ps {
                    if !all_paths.contains(&p) {
                        all_paths.push(p);
                    }
                }
            }
            Ok((prop.target_root, wt, base, job_id, all_paths))
        })
        .await?;

    let root_path = normalize_root_path(Path::new(&target_root))?;
    let wt_path = normalize_root_path(Path::new(&worktree_path))?;
    ensure!(
        root_path != wt_path,
        "worktree path cannot equal target root"
    );

    // 1. Verify common Git repository identity.
    let root_common = run_git(
        &root_path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        None,
    )
    .await?;
    let wt_common = run_git(
        &wt_path,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        None,
    )
    .await?;
    ensure!(
        root_common.trim() == wt_common.trim(),
        "worktree does not belong to target repository"
    );

    // 2. Refuse if target working tree is dirty.
    let porcelain = run_git(&root_path, &["status", "--porcelain"], None).await?;
    ensure!(
        porcelain.trim().is_empty(),
        "refusing merge: target repository {} has uncommitted changes",
        root_path.display()
    );

    // 3. Refuse if any active Codex session holds an overlapping workspace.
    ensure_no_active_codex_turn(store, &root_path).await?;

    // 4. Compute exact diff from base_commit inside the worktree (covering committed + uncommitted edits).
    let wt_head = run_git(&wt_path, &["rev-parse", "--verify", "HEAD"], None).await?;
    let wt_head = wt_head.trim().to_owned();

    // Check untracked files in worktree within allowed_paths as well.
    let untracked_raw = run_git(
        &wt_path,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        None,
    )
    .await?;
    let untracked: Vec<String> = untracked_raw
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    for u in &untracked {
        ensure!(
            allowed_paths.contains(u),
            "worktree contains unauthorized untracked file: {u}"
        );
    }

    let mut diff_args: Vec<&str> = vec!["diff", "--binary", &base_commit, "--"];
    for p in &allowed_paths {
        diff_args.push(p.as_str());
    }
    let patch = run_git(&wt_path, &diff_args, None).await?;
    ensure!(
        !patch.trim().is_empty() || !untracked.is_empty(),
        "worktree contains no changes to merge for authorized paths"
    );

    // 5. Dry-run patch check first, then apply cleanly to target_root.
    if !patch.trim().is_empty() {
        run_git(&root_path, &["apply", "--check"], Some(patch.as_bytes())).await?;
        run_git(&root_path, &["apply"], Some(patch.as_bytes())).await?;
    }
    for rel in &untracked {
        let src = wt_path.join(rel);
        let dst = root_path.join(rel);
        ensure!(
            !dst.exists(),
            "refusing to overwrite existing untracked file: {rel}"
        );
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&src, &dst)?;
    }

    // 6. Optionally remove the detached worktree after successful application.
    let mut worktree_removed = false;
    if !keep_worktree {
        let wt_str = wt_path.to_string_lossy().into_owned();
        if run_git(
            &root_path,
            &["worktree", "remove", "--force", &wt_str],
            None,
        )
        .await
        .is_ok()
        {
            worktree_removed = true;
        }
    }

    // 7. Transition all proposals bound to this worktree to `merged`.
    let wt_key = worktree_path.clone();
    let merged_ids = store
        .call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let ids = store::mark_proposals_merged_for_worktree(&tx, &wt_key)?;
            tx.commit()?;
            Ok(ids)
        })
        .await?;

    Ok(json!({
        "merged_proposal_ids": merged_ids,
        "target_root": root_path,
        "worktree_path": wt_path,
        "worktree_removed": worktree_removed,
        "apply_job_id": apply_job_id,
        "worktree_head": wt_head,
        "applied_paths": allowed_paths,
        "untracked_copied": untracked,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, core::*, insights::store::UpsertOutcome};

    async fn git_ok(cwd: &Path, args: &[&str]) {
        run_git(cwd, args, None).await.unwrap();
    }

    #[tokio::test]
    async fn merge_refuses_dirty_tree_and_active_codex_then_applies_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git_ok(&repo, &["init"]).await;
        git_ok(&repo, &["config", "user.email", "test@example.com"]).await;
        git_ok(&repo, &["config", "user.name", "Test"]).await;
        std::fs::write(repo.join("AGENTS.md"), "# Rules\n").unwrap();
        git_ok(&repo, &["add", "AGENTS.md"]).await;
        git_ok(&repo, &["commit", "-m", "init"]).await;
        let base = run_git(&repo, &["rev-parse", "HEAD"], None)
            .await
            .unwrap()
            .trim()
            .to_owned();

        // Create detached worktree simulating isolated AI delegation output.
        let wt = dir.path().join("ajr-worktree-test");
        git_ok(
            &repo,
            &["worktree", "add", "--detach", wt.to_str().unwrap(), &base],
        )
        .await;
        std::fs::write(
            wt.join("AGENTS.md"),
            "# Rules\n\n- Commit each verifiable stage.\n",
        )
        .unwrap();

        let cfg = Config::new(Some(dir.path().join("state"))).unwrap();
        cfg.prepare().unwrap();
        let store = Store::new(cfg);
        store.init().await.unwrap();

        let repo_norm = normalize_root_path(&repo).unwrap();
        let wt_norm = normalize_root_path(&wt).unwrap();
        let prop_id = store
            .call({
                let repo_s = repo_norm.to_string_lossy().into_owned();
                let wt_s = wt_norm.to_string_lossy().into_owned();
                let base_c = base.clone();
                move |db| -> Result<String> {
                    let tx =
                        db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    let jid = id();
                    let rid = id();
                    let spec = StartSpec {
                        command: CommandSpec::Agent {
                            task: Box::new(crate::ai::Task {
                                user_authorized: true,
                                target: crate::ai::Target {
                                    tool: "agy".into(),
                                    instance: None,
                                    model: "gemini-4-neon-high".into(),
                                    effort: None,
                                },
                                prompt: "Apply approved rule".into(),
                                mode: crate::ai::Mode::Isolated,
                                permission: Some(crate::ai::Permission::Edit),
                                write_paths: vec!["AGENTS.md".into()],
                                ..Default::default()
                            }),
                        },
                        cwd: PathBuf::from(&repo_s),
                        env: Default::default(),
                        timeout_seconds: Some(60),
                        queue_timeout_seconds: None,
                        session: None,
                        idempotency_key: Some("test-merge-1".into()),
                        monitor_rules: vec![],
                        background_server: false,
                        title: None,
                    };
                    let t = now();
                    tx.execute(
                        "INSERT INTO jobs(id,run_id,spec,idem,status,created,updated,budget_key) VALUES(?,?,?,NULL,'completed',?,?,'ai')",
                        rusqlite::params![jid, rid, serde_json::to_string(&spec)?, t, t],
                    )?;
                    tx.execute(
                        "INSERT INTO runs(id,job_id,attempt,nonce,status) VALUES(?,?,1,'n','completed')",
                        rusqlite::params![rid, jid],
                    )?;
                    crate::storage::insert_event(
                        &tx,
                        &jid,
                        &rid,
                        "ai_result",
                        json!({"success": true, "base_commit": base_c, "changed_files": ["AGENTS.md"]}),
                    )?;
                    let cand = ValidatedCandidate {
                        dedupe_key: compute_dedupe_key(&repo_s, &["AGENTS.md".into()], "stage-git"),
                        target_id: None,
                        target_kind: ProposalTargetKind::ProjectDoc,
                        target_root: repo_s.clone(),
                        target_paths: vec!["AGENTS.md".into()],
                        category: ProposalCategory::Convention,
                        severity: ProposalSeverity::Medium,
                        title: "Stage commits".into(),
                        summary: "Commit per stage".into(),
                        proposed_change: "Add rule".into(),
                        evidence: EvidenceItem {
                            digest_id: "d1".into(),
                            thread_id: "t1".into(),
                            turn_id: None,
                            item_ids: vec![],
                            excerpt: "stage git".into(),
                            observed_at: t,
                            distill_tool: None,
                            distill_model: None,
                        },
                    };
                    let UpsertOutcome::Created(pid) = store::upsert_proposal(&tx, &cand)? else {
                        unreachable!();
                    };
                    tx.execute(
                        "UPDATE insight_proposals SET status='applied_in_worktree', apply_job_id=?, worktree_path=? WHERE id=?",
                        rusqlite::params![jid, wt_s, pid],
                    )?;
                    tx.commit()?;
                    Ok(pid)
                }
            })
            .await
            .unwrap();

        // 1. Dirty tree must be refused.
        std::fs::write(repo.join("AGENTS.md"), "# Dirty\n").unwrap();
        let err = merge_from_worktree(&store, &prop_id, false)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("uncommitted changes"));
        git_ok(&repo, &["checkout", "--", "AGENTS.md"]).await;

        // 2. Active Codex session holding overlapping cwd must be refused.
        store
            .call({
                let repo_s = repo_norm.to_string_lossy().into_owned();
                move |db| {
                    let t = now();
                    db.execute(
                        "INSERT INTO codex_sessions(thread_id,session_id,name,cwd,originator,source,mode,state,state_basis,last_turn_id,last_turn_status,last_error_kind,goal_status,goal_updated_at,created_at,updated_at,discovered_at,auto_resume,policy_source) VALUES('th-busy','s1','busy',?,'desktop','vscode','normal','active','live','turn-1','inProgress',NULL,NULL,NULL,?,?,?,0,'default')",
                        rusqlite::params![repo_s, t, t, t],
                    )?;
                    Ok(())
                }
            })
            .await
            .unwrap();
        let err = merge_from_worktree(&store, &prop_id, false)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("active Codex session"));

        // 3. Clear active session -> merge succeeds cleanly and removes detached worktree.
        store
            .call(|db| {
                db.execute(
                    "UPDATE codex_sessions SET state='idle', last_turn_status='completed' WHERE thread_id='th-busy'",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let res = merge_from_worktree(&store, &prop_id, false).await.unwrap();
        assert_eq!(res["worktree_removed"], json!(true));
        let content = std::fs::read_to_string(repo.join("AGENTS.md")).unwrap();
        assert!(content.contains("Commit each verifiable stage."));
        assert!(!wt.exists());
    }
}
