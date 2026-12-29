//! Build a fixed argv. The prompt crosses only the supervised child's stdin.
use super::{delegation::pinned, *};
use crate::{
    config::Config,
    core::{CommandSpec, Job, JobState},
    storage::Store,
};
use serde_json::{Value, json};
use sha2::{Digest as Sha2Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::Path,
    process::{Command, Stdio},
};
use tokio::io::AsyncReadExt;

fn task(job: &Job) -> Result<&Task> {
    let CommandSpec::Agent { task } = &job.command else {
        anyhow::bail!("expected AI task")
    };
    Ok(task)
}

fn prompt(t: &Task, plan: &super::delegation::Plan) -> String {
    let scope = if plan.mode.read_only() {
        "Read only. Do not change any files."
    } else {
        "Edit only the authorized files."
    };
    let commands = match (plan.binary.tool.as_str(), plan.permission()) {
        ("agy", Permission::ReadOnly | Permission::Edit) => {
            "Use built-in file tools only. Do not call run_command, Bash, git or any terminal tool. There is no interactive approval. Return the requested text directly if edits are unavailable."
        }
        ("agy", Permission::SandboxEdit) => {
            "Use only sandboxed commands when necessary. No interactive approval is available."
        }
        _ => "",
    };
    format!(
        "Complete only the following delegated task. Never delegate, push, publish, or change configuration. Respect project instructions. {scope} {commands} {} Return the requested deliverable in the specified format. Report any failure or incomplete work.\nHandoff: {}\nTask: {}",
        if t.git_commit {
            "A local commit is authorized."
        } else {
            "Do not commit."
        },
        json!({"context":t.context,"files":t.files,"only_write_these_files_if_nonempty":t.write_paths,"base_commit":t.base_commit}),
        t.prompt
    )
}
pub(crate) fn input(job: &Job) -> Result<Vec<u8>> {
    let plan = pinned(job)?;
    let text = prompt(task(job)?, &plan);
    let data = if plan.binary.tool == "agy" {
        json!({"event":"user","message":{"content":text}}).to_string()
    } else {
        text
    };
    Ok(format!("{data}\n").into_bytes())
}

fn codex_exec(
    cmd: &mut Command,
    permission: Permission,
    model: &str,
    effort: Option<&str>,
    session: Option<&str>,
    snapshot_audit: bool,
) -> Result<()> {
    cmd.args(["exec", "--json"]);
    match permission {
        // The top-level approval flag can leave exec at on-request even with
        // danger-full-access. Use exec's combined, explicit permission switch.
        Permission::FullAccess => cmd.arg("--dangerously-bypass-approvals-and-sandbox"),
        Permission::ReadOnly => cmd.args(["--sandbox", "read-only"]),
        Permission::Edit => cmd.args(["--sandbox", "workspace-write"]),
        _ => anyhow::bail!("invalid Codex permission"),
    };
    // Keep sandboxed runs from inheriting automatic approval review. Local
    // exec declines interactive requests when there is no human reviewer.
    if permission != Permission::FullAccess {
        cmd.args(["--approvals-reviewer", "user"]);
    }
    // Snapshot-audited jobs run in a private staging directory or an explicitly
    // authorized non-Git folder. Permit this invocation without saving trust.
    if snapshot_audit {
        cmd.arg("--skip-git-repo-check");
    }
    cmd.args(["--model", model]);
    if let Some(effort) = effort {
        cmd.args(["--effort", effort]);
    }
    if let Some(id) = session {
        cmd.args(["resume", id]);
    } else {
        cmd.args(["--no-subagents", "--no-read-memories"]);
    }
    cmd.arg("-");
    Ok(())
}

pub(crate) fn command(config: &Config, job: &Job) -> Result<Command> {
    let plan = pinned(job)?;
    plan.verify(config)?;
    let read = plan.mode.read_only();
    ensure!(
        Permission::supported(&plan.binary.tool).contains(&plan.permission())
            && read == (plan.permission() == Permission::ReadOnly)
            && plan.mode != Mode::Configured,
        "invalid pinned permission"
    );
    let mut cmd = Command::new(&plan.binary.path);
    let tool = plan.binary.tool.as_str();
    environment(&mut cmd, tool);
    match tool {
        "codex" => {
            codex_exec(
                &mut cmd,
                plan.permission(),
                &plan.model,
                plan.effort.as_deref(),
                plan.session_id.as_deref(),
                task(job)?.snapshot_audit,
            )?;
        }
        "agy" => {
            if plan.permission() == Permission::Turbo {
                cmd.arg("--dangerously-skip-permissions");
            } else if plan.permission() == Permission::SandboxEdit {
                ensure!(!read, "sandbox command approval requires edit mode");
                cmd.args([
                    "--sandbox",
                    "--settings",
                    r#"{"toolPermission":"proceed-in-sandbox"}"#,
                ]);
            }
            if let Some(id) = &plan.session_id {
                cmd.args(["--conversation", id]);
            }
            // agy implements plan via slash expansion. The delegated message
            // always begins with Relay's fixed instructions, never user text.
            if !read {
                cmd.arg("--disable-slash-commands");
            }
            cmd.args([
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--model",
                &plan.model,
                "--mode",
                if read { "plan" } else { "accept-edits" },
            ]);
        }
        "custom" => {
            cmd.args([
                "run",
                "--model",
                &plan.model,
                "--mode",
                if read { "read-only" } else { "workspace-edit" },
            ]);
            if let Some(e) = &plan.effort {
                cmd.args(["--effort", e]);
            }
            if let Some(id) = &plan.session_id {
                cmd.args(["--session", id]);
            }
        }
        "claude" => {
            if let Some(id) = &plan.session_id {
                cmd.args(["--resume", id]);
            }
            cmd.args([
                "-p",
                "--output-format",
                "json",
                "--model",
                &plan.model,
                "--permission-mode",
                if read { "dontAsk" } else { "acceptEdits" },
                "--disable-slash-commands",
                "--tools",
                if read {
                    "Read,Glob,Grep"
                } else if task(job)?.git_commit {
                    "Read,Glob,Grep,Write,Edit,Bash"
                } else {
                    "Read,Glob,Grep,Write,Edit"
                },
                "--disallowedTools",
                "mcp__*",
                "Agent",
            ]);
            if let Some(e) = &plan.effort {
                cmd.args(["--effort", e]);
            }
        }
        _ => anyhow::bail!("unsupported AI execution adapter"),
    }
    cmd.current_dir(plan.worktree.as_ref().unwrap_or(&job.cwd));
    Ok(cmd)
}

async fn git(cwd: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = tokio::process::Command::new("git");
    cmd.args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        cmd.env_remove(var);
    }
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let mut child = cmd.spawn()?;
        let mut bytes = vec![];
        child
            .stdout
            .take()
            .unwrap()
            .take(65537)
            .read_to_end(&mut bytes)
            .await?;
        ensure!(
            bytes.len() <= 65536 && child.wait().await?.success(),
            "Git check failed or too large; use a committed repository root"
        );
        Ok::<_, anyhow::Error>(String::from_utf8(bytes)?)
    })
    .await?
}
async fn head(cwd: &Path) -> Result<String> {
    Ok(git(cwd, &["rev-parse", "--verify", "HEAD"])
        .await?
        .trim()
        .to_owned())
}
async fn changes(cwd: &Path, base: &str) -> Result<Vec<String>> {
    let mut changed = Vec::new();
    for args in [
        vec![
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--name-only",
            "-z",
            base,
            "--",
        ],
        vec![
            "diff",
            "--cached",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--name-only",
            "-z",
            base,
            "--",
        ],
        vec!["ls-files", "--others", "--exclude-standard", "-z"],
    ] {
        changed.extend(
            git(cwd, &args)
                .await?
                .split_terminator('\0')
                .map(String::from),
        );
    }
    changed.sort();
    changed.dedup();
    Ok(changed)
}
const SNAPSHOT_PREFIX: &str = "snapshot:";

fn walk_snapshot(
    root: &Path,
    dir: &Path,
    depth: usize,
    out: &mut BTreeMap<String, String>,
) -> Result<()> {
    if depth > 4 || out.len() >= 512 {
        return Ok(());
    }
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        if out.len() >= 512 {
            break;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(
            name_str.as_ref(),
            ".git" | "node_modules" | "target" | ".venv" | "__pycache__" | ".pytest_cache"
        ) {
            continue;
        }
        let path = entry.path();
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if crate::platform::is_link(&meta) {
            continue;
        }
        if meta.is_dir() {
            walk_snapshot(root, &path, depth + 1, out)?;
        } else if meta.is_file() && meta.len() <= 4 * 1024 * 1024 {
            let rel = path
                .strip_prefix(root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if !rel.is_empty() {
                let bytes = std::fs::read(&path)?;
                let hash = format!("{:x}", Sha256::digest(&bytes));
                out.insert(rel, hash);
            }
        }
    }
    Ok(())
}

fn capture_snapshot(cwd: &Path, write_paths: &[String]) -> Result<BTreeMap<String, String>> {
    ensure!(cwd.is_dir(), "snapshot workspace does not exist");
    let mut map = BTreeMap::new();
    walk_snapshot(cwd, cwd, 0, &mut map)?;
    for rel in write_paths {
        let p = cwd.join(rel);
        if let Ok(meta) = std::fs::symlink_metadata(&p)
            && meta.is_file()
            && !crate::platform::is_link(&meta)
        {
            let bytes = std::fs::read(&p)?;
            map.insert(rel.clone(), format!("{:x}", Sha256::digest(&bytes)));
        }
    }
    Ok(map)
}

pub(crate) async fn before(job: &Job) -> Result<String> {
    let t = task(job)?;
    let plan = pinned(job)?;
    for path in &t.write_paths {
        ensure!(
            !plan
                .worktree
                .as_ref()
                .filter(|_| plan.session_id.is_some())
                .unwrap_or(&job.cwd)
                .join(path)
                .is_dir(),
            "write_paths needs exact file names, not directories. List the files to edit."
        );
    }
    if t.snapshot_audit {
        let cwd = job.cwd.clone();
        let write_paths = t.write_paths.clone();
        let snap =
            tokio::task::spawn_blocking(move || capture_snapshot(&cwd, &write_paths)).await??;
        return Ok(format!(
            "{SNAPSHOT_PREFIX}{}",
            serde_json::to_string(&snap)?
        ));
    }
    if let Some(path) = &plan.worktree
        && plan.session_id.is_some()
    {
        ensure!(
            crate::platform::normalized_path(path.canonicalize()?) == *path,
            "worktree identity changed"
        );
        let original = git(
            &job.cwd,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .await?;
        let current = git(
            path,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .await?;
        ensure!(original == current, "worktree repository changed");
        let base = head(path).await?;
        ensure!(
            t.base_commit.as_ref().is_none_or(|b| *b == base)
                && changes(path, &base).await?.is_empty(),
            "review and commit worktree edits before following up"
        );
        return Ok(base);
    }
    let cwd = &job.cwd;
    ensure!(
        git(cwd, &["rev-parse", "--show-prefix"])
            .await?
            .trim()
            .is_empty(),
        "use the repository root"
    );
    let base = head(cwd).await?;
    ensure!(
        t.base_commit.as_ref().is_none_or(|b| *b == base),
        "Git base changed"
    );
    if let Some(path) = plan.worktree {
        ensure!(!path.try_exists()?, "worktree path already exists");
        let name = path
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("invalid worktree path"))?;
        git(cwd, &["worktree", "add", "--detach", name, &base]).await?;
        ensure!(head(&path).await? == base, "worktree base changed");
        return Ok(base);
    }
    ensure!(
        changes(cwd, &base).await?.is_empty(),
        "delegate from a clean Git workspace"
    );
    Ok(base)
}
async fn audit(job: &Job, base: &str, result: &mut Value) -> Result<()> {
    let t = task(job)?;
    let plan = pinned(job)?;
    if let Some(raw_before) = base.strip_prefix(SNAPSHOT_PREFIX) {
        let before_map: BTreeMap<String, String> = serde_json::from_str(raw_before)?;
        let cwd = job.cwd.clone();
        let write_paths = t.write_paths.clone();
        let after_map =
            tokio::task::spawn_blocking(move || capture_snapshot(&cwd, &write_paths)).await??;
        let mut paths = Vec::new();
        for (k, v) in &after_map {
            if before_map.get(k) != Some(v) {
                paths.push(k.clone());
            }
        }
        for k in before_map.keys() {
            if !after_map.contains_key(k) {
                paths.push(k.clone());
            }
        }
        paths.sort();
        paths.dedup();
        result["audit_mode"] = json!("snapshot");
        result["changed_files"] = json!(
            paths
                .iter()
                .take(32)
                .map(|p| p.chars().take(128).collect::<String>())
                .collect::<Vec<_>>()
        );
        result["changed_count"] = json!(paths.len());
        ensure!(
            paths.is_empty() || !plan.mode.read_only(),
            "Read-only snapshot directory changed during execution."
        );
        ensure!(
            t.write_paths.is_empty() || paths.iter().all(|p| t.write_paths.contains(p)),
            "changes outside authorized file list"
        );
        return Ok(());
    }
    let cwd = plan.worktree.as_ref().unwrap_or(&job.cwd);
    let after = head(cwd).await?;
    let paths = changes(cwd, base).await?;
    result["base_commit"] = json!(base);
    result["head"] = json!(after);
    result["changed_files"] = json!(
        paths
            .iter()
            .take(32)
            .map(|p| p.chars().take(128).collect::<String>())
            .collect::<Vec<_>>()
    );
    result["changed_count"] = json!(paths.len());
    ensure!(
        after == base || t.git_commit,
        "unauthorized Git HEAD change"
    );
    ensure!(
        paths.is_empty() || !plan.mode.read_only(),
        "Workspace changed during read-only execution. Git cannot identify the writer. Review the diff before using the response."
    );
    ensure!(
        t.write_paths.is_empty() || paths.iter().all(|p| t.write_paths.contains(p)),
        "changes outside authorized file list"
    );
    Ok(())
}

pub(crate) async fn finish(
    store: &Store,
    job: &Job,
    base: &str,
    mut state: JobState,
    exit: std::process::ExitStatus,
    mut detail: String,
) -> Result<()> {
    let plan = pinned(job)?;
    let path = store.config.run_dir(&job.run_id).join("stdout.log");
    let parsed = async {
        let bytes = tokio::fs::read(path).await?;
        super::result::parse(&plan, &bytes)
    }
    .await;
    let mut result = parsed.unwrap_or_else(|e| json!({"success":false,"error":e.to_string()}));
    result["cli_success"] = json!(result["success"] == true);
    if state != JobState::Completed {
        result["success"] = json!(false);
    }
    if let Err(e) = audit(job, base, &mut result).await {
        result["audit_error"] = json!(e.to_string());
        result["success"] = json!(false);
    }
    if state == JobState::Completed && result["success"] != true {
        state = JobState::Failed;
        detail = "AI result or workspace audit failed; inspect ai.result".into();
    }
    if serde_json::to_vec(&result)?.len() > 8000 {
        result["changed_files"] = Value::Null;
    }
    let (id, run) = (job.job_id.clone(), job.run_id.clone());
    store
        .call(move |db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            if !crate::storage::read_job(&tx, &id)?.status.is_terminal() {
                crate::storage::insert_event(&tx, &id, &run, "ai_result", result)?;
                crate::storage::finish_tx(
                    &tx,
                    &id,
                    state,
                    exit.code(),
                    crate::platform::exit_signal(&exit),
                    &detail,
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    store.insights_wake.notify_one();
    Ok(())
}

pub(crate) fn environment(cmd: &mut Command, tool: &str) {
    cmd.env_clear();
    for (key, value) in std::env::vars_os() {
        let k = key.to_string_lossy().to_ascii_uppercase();
        let common = matches!(
            k.as_str(),
            "PATH"
                | "PATHEXT"
                | "SHELL"
                | "HOME"
                | "USER"
                | "LOGNAME"
                | "USERPROFILE"
                | "APPDATA"
                | "LOCALAPPDATA"
                | "PROGRAMDATA"
                | "PROGRAMFILES"
                | "SYSTEMROOT"
                | "WINDIR"
                | "COMSPEC"
                | "TEMP"
                | "TMP"
                | "TMPDIR"
                | "LANG"
                | "LC_ALL"
                | "HTTPS_PROXY"
                | "HTTP_PROXY"
                | "NO_PROXY"
                | "ALL_PROXY"
                | "SSL_CERT_FILE"
                | "SSL_CERT_DIR"
                | "NODE_EXTRA_CA_CERTS"
                | "XDG_CONFIG_HOME"
                | "XDG_DATA_HOME"
                | "XDG_CACHE_HOME"
                | "XDG_RUNTIME_DIR"
                | "XDG_STATE_HOME"
        );
        let native = match tool {
            "codex" => matches!(
                k.as_str(),
                "CODEX_HOME" | "OPENAI_API_KEY" | "CODEX_API_KEY" | "OPENAI_BASE_URL"
            ),
            "agy" => matches!(
                k.as_str(),
                "GEMINI_CLI_HOME"
                    | "ANTIGRAVITY_CLI_HOME"
                    | "GEMINI_API_KEY"
                    | "GOOGLE_API_KEY"
                    | "GOOGLE_APPLICATION_CREDENTIALS"
            ),
            "claude" => matches!(
                k.as_str(),
                "CLAUDE_CONFIG_DIR"
                    | "ANTHROPIC_API_KEY"
                    | "ANTHROPIC_AUTH_TOKEN"
                    | "ANTHROPIC_BASE_URL"
                    | "CLAUDE_CODE_OAUTH_TOKEN"
            ),
            _ => false,
        };
        if common || native {
            cmd.env(key, value);
        }
    }
    cmd.env("AJR_AI_CHILD", "1");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_full_access_requires_the_matching_native_policy() {
        for (permission, policy) in [
            (Permission::ReadOnly, &["--sandbox", "read-only"][..]),
            (Permission::Edit, &["--sandbox", "workspace-write"]),
            (
                Permission::FullAccess,
                &["--dangerously-bypass-approvals-and-sandbox"],
            ),
        ] {
            for session in [None, Some("pinned-id")] {
                let mut cmd = Command::new("codex");
                codex_exec(&mut cmd, permission, "model", Some("high"), session, false).unwrap();
                let args: Vec<_> = cmd.get_args().filter_map(|s| s.to_str()).collect();
                let mut expected = vec!["exec", "--json"];
                expected.extend_from_slice(policy);
                if permission != Permission::FullAccess {
                    expected.extend(["--approvals-reviewer", "user"]);
                }
                expected.extend(["--model", "model", "--effort", "high"]);
                if let Some(id) = session {
                    expected.extend(["resume", id]);
                } else {
                    expected.extend(["--no-subagents", "--no-read-memories"]);
                }
                expected.push("-");
                assert_eq!(args, expected);
            }
        }
        assert!(
            codex_exec(
                &mut Command::new("codex"),
                Permission::Turbo,
                "model",
                None,
                None,
                false,
            )
            .is_err()
        );
    }

    #[test]
    fn codex_snapshot_tasks_allow_non_git_folders_without_changing_sandbox_or_trust() {
        for (permission, sandbox) in [
            (Permission::ReadOnly, "read-only"),
            (Permission::Edit, "workspace-write"),
        ] {
            let mut cmd = Command::new("codex");
            codex_exec(&mut cmd, permission, "model", None, None, true).unwrap();
            let args: Vec<_> = cmd.get_args().filter_map(|s| s.to_str()).collect();
            assert!(args.contains(&"--skip-git-repo-check"));
            assert!(args.windows(2).any(|a| a == ["--sandbox", sandbox]));
            assert!(!args.contains(&"--trust"));
            assert!(!args.contains(&"--dangerously-bypass-approvals-and-sandbox"));
        }
    }
}
