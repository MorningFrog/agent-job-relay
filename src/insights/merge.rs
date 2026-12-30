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
use tokio::io::{AsyncReadExt, AsyncWriteExt};

// Serialize merges issued through the daemon, including from other viewers.
pub(super) static MERGE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const REVIEW_BYTES: usize = 512 * 1024;

async fn bounded(mut stream: impl tokio::io::AsyncRead + Unpin) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    (&mut stream)
        .take(REVIEW_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    ensure!(
        bytes.len() <= REVIEW_BYTES,
        "changes exceed the 512 KiB review limit"
    );
    Ok(bytes)
}

async fn run_git(cwd: &Path, args: &[&str], stdin_bytes: Option<&[u8]>) -> Result<String> {
    let mut cmd = tokio::process::Command::new("git");
    cmd.args([
        "--no-optional-locks",
        "--literal-pathspecs",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.quotePath=false",
    ])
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
        let stdout = child.stdout.take().context("Git stdout unavailable")?;
        let stderr = child.stderr.take().context("Git stderr unavailable")?;
        let stdin = child.stdin.take();
        let send = async {
            if let (Some(mut stdin), Some(bytes)) = (stdin, stdin_bytes) {
                stdin.write_all(bytes).await?;
                stdin.shutdown().await?;
            }
            Ok::<_, anyhow::Error>(())
        };
        let (status, stdout, stderr, ()) = tokio::try_join!(
            async { Ok::<_, anyhow::Error>(child.wait().await?) },
            bounded(stdout),
            bounded(stderr),
            send
        )?;
        ensure!(
            status.success() || (args.contains(&"--no-index") && status.code() == Some(1)),
            "git {} failed: {}",
            args[0],
            String::from_utf8_lossy(&stderr)
                .chars()
                .take(600)
                .collect::<String>()
        );
        String::from_utf8(stdout).context("changes contain non-UTF-8 text")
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
                "SELECT thread_id, cwd, state FROM codex_sessions WHERE state IN ('active','running') OR last_turn_status='inProgress'",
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

#[derive(Serialize)]
struct Worktree {
    target_root: String,
    worktree_path: String,
    base: String,
    completed_head: String,
    apply_job_id: String,
    suggestions: Vec<Value>,
    allowed_paths: Vec<String>,
}

fn lookup(db: &rusqlite::Connection, id: &str) -> Result<Worktree> {
    let prop = if let Some(p) = store::get_proposal(db, id)? {
        p
    } else {
        let d = store::get_dispatch(db, id)?.context("suggestion or edit record not found")?;
        d.group_jobs
            .iter()
            .flat_map(|g| &g.proposal_ids)
            .filter_map(|id| store::get_proposal(db, id).ok().flatten())
            .find(|p| p.status == ProposalStatus::AppliedInWorktree)
            .context("no changes awaiting merge in this batch")?
    };
    ensure!(
        prop.status == ProposalStatus::AppliedInWorktree,
        "suggestion is not awaiting merge"
    );
    let worktree_path = prop.worktree_path.context("missing worktree")?;
    let apply_job_id = prop.apply_job_id.context("missing edit task")?;
    let job = crate::storage::read_job(db, &apply_job_id)?;
    let ai = job.ai.context("missing edit result")?;
    let base = ai["result"]["base_commit"]
        .as_str()
        .context("missing Git base")?
        .to_owned();
    let crate::core::CommandSpec::Agent { task } = job.command else {
        anyhow::bail!("missing edit authorization")
    };
    ensure!(
        job.status == crate::core::JobState::Completed
            && ai["result"]["success"] == true
            && task.user_authorized
            && task.mode == crate::ai::Mode::Isolated
            && job.cwd == Path::new(&prop.target_root)
            && ai["target"]["worktree"] == worktree_path
            && matches!(base.len(), 40 | 64)
            && base.bytes().all(|b| b.is_ascii_hexdigit()),
        "could not verify the original worktree"
    );
    let mut allowed_paths = Vec::new();
    let mut suggestions = Vec::new();
    let mut stmt = db.prepare(
        "SELECT id,title,target_paths_json,apply_job_id,target_root FROM insight_proposals
        WHERE worktree_path=? AND status='applied_in_worktree' ORDER BY id",
    )?;
    let mut rows = stmt.query([&worktree_path])?;
    while let Some(row) = rows.next()? {
        ensure!(
            row.get::<_, String>(3)? == apply_job_id
                && row.get::<_, String>(4)? == prop.target_root,
            "inconsistent worktree ownership"
        );
        let paths: Vec<String> = serde_json::from_str(&row.get::<_, String>(2)?)?;
        suggestions.push(
            json!({"id":row.get::<_,String>(0)?, "title":row.get::<_,String>(1)?, "paths":paths}),
        );
        for path in paths {
            ensure!(
                task.write_paths.contains(&path),
                "path was not authorized for this task"
            );
            if !allowed_paths.contains(&path) {
                allowed_paths.push(path);
            }
        }
    }
    Ok(Worktree {
        target_root: prop.target_root,
        worktree_path,
        apply_job_id,
        completed_head: ai["result"]["head"].as_str().unwrap_or(&base).to_owned(),
        base,
        suggestions,
        allowed_paths,
    })
}

#[derive(Serialize, PartialEq)]
struct FileDiff {
    path: String,
    diff: String,
    new_file: bool,
}

async fn changed_paths(dir: &Path, args: &[&str]) -> Result<Vec<String>> {
    Ok(run_git(dir, args, None)
        .await?
        .split_terminator('\0')
        .map(String::from)
        .collect())
}

async fn collect_files(scope: &Worktree) -> Result<Vec<FileDiff>> {
    let wt = Path::new(&scope.worktree_path);
    let root = Path::new(&scope.target_root);
    let mut paths = changed_paths(
        wt,
        &[
            "diff",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--name-only",
            "-z",
            &scope.base,
            "--",
        ],
    )
    .await?;
    let untracked =
        changed_paths(wt, &["ls-files", "--others", "--exclude-standard", "-z"]).await?;
    paths.extend(untracked.iter().cloned());
    paths.sort();
    paths.dedup();
    ensure!(!paths.is_empty(), "worktree contains no changes to merge");
    ensure!(
        paths.iter().all(|p| scope.allowed_paths.contains(p)),
        "worktree contains changes outside the authorized files"
    );
    let mut total = 0;
    let mut files = Vec::new();
    for path in paths {
        validate_edit_path(root, &path)?;
        validate_edit_path(wt, &path)?;
        let new_file = untracked.contains(&path);
        let mut args = vec![
            "diff",
            "--binary",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--full-index",
        ];
        if new_file {
            args.extend(["--no-index", "--", "/dev/null", &path]);
        } else {
            args.extend([&scope.base, "--", &path]);
        }
        let diff = run_git(wt, &args, None).await?;
        ensure!(
            diff.starts_with("diff --git ")
                && !diff.lines().any(|line| line == "GIT binary patch"
                    || line.starts_with("new file mode 12")
                    || line.starts_with("new file mode 16")),
            "cannot preview this binary or special file: {path}"
        );
        total += diff.len();
        ensure!(
            total <= REVIEW_BYTES,
            "changes exceed the 512 KiB review limit"
        );
        files.push(FileDiff {
            path,
            diff,
            new_file,
        });
    }
    Ok(files)
}

#[derive(Serialize)]
struct Review {
    #[serde(flatten)]
    scope: Worktree,
    target_head: String,
    worktree_head: String,
    files: Vec<FileDiff>,
}

impl Review {
    fn patch(&self) -> String {
        self.files.iter().map(|f| f.diff.as_str()).collect()
    }
    fn stamp(&self) -> Result<String> {
        Ok(crate::archive::hash(&serde_json::to_vec(self)?))
    }
}

async fn head(path: &Path) -> Result<String> {
    Ok(run_git(path, &["rev-parse", "--verify", "HEAD"], None)
        .await?
        .trim()
        .to_owned())
}

async fn inspect(store: &Store, id: &str) -> Result<Review> {
    crate::core::validate_id(id)?;
    let id = id.to_owned();
    let scope = store
        .read(move |db| lookup(&*db.transaction()?, &id))
        .await?;
    let root = normalize_root_path(Path::new(&scope.target_root))?;
    let wt = normalize_root_path(Path::new(&scope.worktree_path))?;
    ensure!(
        root != wt
            && root == Path::new(&scope.target_root)
            && wt == Path::new(&scope.worktree_path),
        "worktree or target path changed"
    );
    let common = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    ensure!(
        run_git(&root, &common, None).await?.trim() == run_git(&wt, &common, None).await?.trim(),
        "worktree does not belong to target repository"
    );
    let files = collect_files(&scope).await?;
    let review = Review {
        scope,
        files,
        target_head: head(&root).await?,
        worktree_head: head(&wt).await?,
    };
    Ok(review)
}

// Reviewing an authorized patch is safe even while the destination is busy.
// Only issue a confirmation token for a clean, applicable patch.
async fn check_destination(store: &Store, review: &Review) -> Result<()> {
    let root = Path::new(&review.scope.target_root);
    let wt = Path::new(&review.scope.worktree_path);
    ensure!(
        run_git(
            root,
            &["status", "--porcelain", "--untracked-files=all"],
            None
        )
        .await?
        .is_empty(),
        "refusing merge: target repository has uncommitted changes"
    );
    ensure_no_active_codex_turn(store, root).await?;
    ensure_no_active_codex_turn(store, wt).await?;
    for file in &review.files {
        if file.new_file {
            ensure!(
                !root.join(&file.path).try_exists()?,
                "refusing to overwrite existing untracked file: {}",
                file.path
            );
        }
    }
    run_git(
        root,
        &["apply", "--check", "--whitespace=nowarn"],
        Some(review.patch().as_bytes()),
    )
    .await?;
    Ok(())
}

pub(super) async fn preview(store: &Store, id: &str) -> Result<Value> {
    let review = inspect(store, id).await?;
    let mut value = serde_json::to_value(&review)?;
    match check_destination(store, &review).await {
        Ok(()) => value["review"] = json!(review.stamp()?),
        Err(error) => value["blocking_error"] = json!(format!("{error:#}")),
    }
    Ok(value)
}

pub async fn merge_from_worktree(store: &Store, id: &str, keep_worktree: bool) -> Result<Value> {
    apply(store, id, keep_worktree, None).await
}

async fn removable(review: &Review) -> Result<bool> {
    let wt = Path::new(&review.scope.worktree_path);
    // A user may have staged other work or created ignored files in the copy.
    // Keep it if there is anything the displayed patch does not describe.
    if review.worktree_head != review.scope.completed_head
        || head(wt).await? != review.worktree_head
        || run_git(wt, &["rev-parse", "--abbrev-ref", "HEAD"], None)
            .await?
            .trim()
            != "HEAD"
        || !run_git(
            wt,
            &[
                "ls-files",
                "--others",
                "--ignored",
                "--exclude-standard",
                "-z",
            ],
            None,
        )
        .await?
        .is_empty()
        || !run_git(
            wt,
            &[
                "diff",
                "--cached",
                "--no-ext-diff",
                "--no-textconv",
                "--name-only",
                "-z",
                "HEAD",
            ],
            None,
        )
        .await?
        .is_empty()
    {
        return Ok(false);
    }
    Ok(collect_files(&review.scope).await? == review.files)
}

pub(super) async fn apply(
    store: &Store,
    id: &str,
    keep_worktree: bool,
    expected: Option<&str>,
) -> Result<Value> {
    let _guard = MERGE_LOCK.lock().await;
    let review = inspect(store, id).await?;
    if let Some(stamp) = expected {
        ensure!(
            review.stamp()? == stamp,
            "changes differ from the preview; review again"
        );
    }
    check_destination(store, &review).await?;
    let scope = &review.scope;
    let root = Path::new(&scope.target_root);
    ensure!(
        head(root).await? == review.target_head,
        "project changed; review again"
    );
    ensure_no_active_codex_turn(store, root).await?;
    // New files and edits are one checked patch. Never copy an untracked
    // file after applying the other changes.
    let patch = review.patch();
    run_git(
        root,
        &["apply", "--whitespace=nowarn"],
        Some(patch.as_bytes()),
    )
    .await?;
    let wt_key = scope.worktree_path.clone();
    let merged = store
        .call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let ids = store::mark_proposals_merged_for_worktree(&tx, &wt_key)?;
            tx.commit()?;
            Ok(ids)
        })
        .await
        .context(
            "files applied but recording the merge failed; inspect the project before retrying",
        )?;
    let removed = !keep_worktree
        && removable(&review).await.unwrap_or(false)
        && run_git(
            root,
            &["worktree", "remove", "--force", &scope.worktree_path],
            None,
        )
        .await
        .is_ok();
    Ok(json!({
        "merged_proposal_ids":merged, "target_root":root, "worktree_path":scope.worktree_path,
        "worktree_removed":removed,"apply_job_id":scope.apply_job_id,"worktree_head":review.worktree_head,
        "applied_paths":review.files.iter().map(|f|&f.path).collect::<Vec<_>>(),
        "untracked_copied":review.files.iter().filter(|f|f.new_file).map(|f|&f.path).collect::<Vec<_>>(),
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
                                write_paths: vec!["AGENTS.md".into(), "docs/新 文件.md".into()],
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
                        after: vec![],
                        after_join: Default::default(),
                        notify_terminal: true,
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
                        "ai_target",
                        json!({"worktree":wt_s}),
                    )?;
                    crate::storage::insert_event(
                        &tx, &jid, &rid,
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
                    let mut extra = cand;
                    extra.target_paths = vec!["docs/新 文件.md".into()];
                    extra.title = "Add testing guide".into();
                    extra.dedupe_key = compute_dedupe_key(&repo_s, &extra.target_paths, "guide");
                    let UpsertOutcome::Created(extra_id) = store::upsert_proposal(&tx, &extra)? else { unreachable!() };
                    tx.execute("UPDATE insight_proposals SET status='applied_in_worktree', apply_job_id=?, worktree_path=? WHERE id=?",
                        rusqlite::params![jid,wt_s,extra_id])?;
                    tx.commit()?;
                    Ok(pid)
                }
            })
            .await
            .unwrap();

        // 1. Dirty tree must be refused.
        std::fs::write(repo.join("AGENTS.md"), "# Dirty\n").unwrap();
        let blocked = preview(&store, &prop_id).await.unwrap();
        assert!(blocked["review"].is_null());
        assert!(
            blocked["blocking_error"]
                .as_str()
                .unwrap()
                .contains("uncommitted")
        );
        assert!(
            blocked["files"][0]["diff"]
                .as_str()
                .unwrap()
                .contains("Commit each verifiable stage.")
        );
        let err = merge_from_worktree(&store, &prop_id, false)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("uncommitted changes"));
        git_ok(&repo, &["checkout", "--", "AGENTS.md"]).await;
        // Git may check out CRLF. A refused merge must preserve the exact bytes.
        let original = std::fs::read(repo.join("AGENTS.md")).unwrap();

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
        let blocked = preview(&store, &prop_id).await.unwrap();
        assert!(blocked["review"].is_null());
        assert!(
            blocked["blocking_error"]
                .as_str()
                .unwrap()
                .contains("active Codex session")
        );

        store.call(|db| {
            db.execute("UPDATE codex_sessions SET state='running', last_turn_status=NULL WHERE thread_id='th-busy'", [])?;
            Ok(())
        }).await.unwrap();
        assert!(
            merge_from_worktree(&store, &prop_id, false)
                .await
                .unwrap_err()
                .to_string()
                .contains("active Codex session")
        );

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
        let preview_request = || {
            serde_json::from_value::<api::Operation>(json!({"op":"preview_merge","id":prop_id}))
                .unwrap()
        };
        let confirm = |review: &Value| {
            serde_json::from_value::<api::Operation>(
                json!({"op":"merge_reviewed","id":prop_id,"review":review,"keep_worktree":false}),
            )
            .unwrap()
        };
        std::fs::create_dir(wt.join("docs")).unwrap();
        std::fs::write(wt.join("docs/新 文件.md"), "Run tests.\n").unwrap();
        let preview = api::handle(&store, preview_request()).await.unwrap();
        assert_eq!(preview["suggestions"].as_array().unwrap().len(), 2);
        assert_eq!(preview["files"].as_array().unwrap().len(), 2);
        assert!(
            preview["files"][0]["diff"]
                .as_str()
                .unwrap()
                .contains("+- Commit each verifiable stage.")
        );
        assert!(
            preview["files"][1]["diff"]
                .as_str()
                .unwrap()
                .contains("+Run tests.")
        );
        assert!(!repo.join("docs/新 文件.md").exists());
        std::fs::write(wt.join("docs/新 文件.md"), "Run all tests.\n").unwrap();
        assert!(
            api::handle(&store, confirm(&preview["review"]))
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(repo.join("AGENTS.md")).unwrap(), original);
        assert!(!repo.join("docs/新 文件.md").exists());
        let revised = api::handle(&store, preview_request()).await.unwrap();
        std::fs::write(wt.join("extra.md"), "not approved").unwrap();
        assert!(
            api::handle(&store, confirm(&revised["review"]))
                .await
                .is_err()
        );
        assert!(wt.join("extra.md").exists());
        std::fs::remove_file(wt.join("extra.md")).unwrap();
        let res = api::handle(&store, confirm(&revised["review"]))
            .await
            .unwrap();
        assert_eq!(res["merged_proposal_ids"].as_array().unwrap().len(), 2);
        assert_eq!(
            std::fs::read_to_string(repo.join("docs/新 文件.md"))
                .unwrap()
                .replace("\r\n", "\n"),
            "Run all tests.\n"
        );
        assert_eq!(res["worktree_removed"], json!(true));
        let content = std::fs::read_to_string(repo.join("AGENTS.md")).unwrap();
        assert!(content.contains("Commit each verifiable stage."));
        assert!(!wt.exists());
    }
}
