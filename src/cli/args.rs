//! Command-line syntax; execution and side effects live in the parent module.

use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    version,
    about = "Durable background jobs for local AI agents",
    long_about = "Run commands independently of MCP clients. The daemon starts automatically on task submission. Commands run with your OS permissions, not in a sandbox. JSON output is bounded; host acceptance is not confirmed Agent execution."
)]
pub(super) struct Cli {
    #[arg(
        long,
        global = true,
        env = "AJR_STATE_DIR",
        help = "Private state directory (default: installed profile or XDG state)"
    )]
    pub(super) state_dir: Option<PathBuf>,
    #[command(subcommand)]
    pub(super) command: Commands,
}
#[derive(clap::Args)]
pub(super) struct SessionFilter {
    /// Match the original submission's session key
    #[arg(long = "session", value_name = "KEY")]
    pub(super) session_key: Option<String>,
    /// Include all registrations for the same agent, host and chat
    #[arg(long, requires = "session_key")]
    pub(super) same_chat: bool,
}

#[derive(Subcommand)]
pub(super) enum Commands {
    /// Discover and manage local AI tools
    Ai {
        #[command(subcommand)]
        command: super::ai::Action,
    },
    /// Doc and skill improvements from Codex sessions. Review suggestions before editing files
    Insights {
        #[command(subcommand)]
        command: super::insights::Action,
    },
    /// Update the global npm CLI and matching ChatGPT Desktop/Codex plugin
    #[command(after_help = format!("For Codex below {}, run `codex update` first.", agent_job_relay::tool_version::CODEX.minimum))]
    Update {
        /// Preview the resolved version and changes without applying them
        #[arg(long)]
        dry_run: bool,
        /// Update only the global CLI, without changing host plugins
        #[arg(long)]
        cli_only: bool,
        /// Select an exact published version (x.y.z or x.y.z-rcN) instead of latest (no downgrades)
        #[arg(long, conflicts_with = "pre_release")]
        to: Option<String>,
        /// Include pre-release candidates (x.y.z-rcN from the npm next channel)
        #[arg(long)]
        pre_release: bool,
    },
    #[command(hide = true)]
    UpdateGuard {
        #[arg(long)]
        installation: PathBuf,
        #[arg(long, required = true)]
        profile: Vec<PathBuf>,
        #[arg(long)]
        target_version: String,
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        remove: bool,
        #[arg(long, requires = "remove")]
        force: bool,
        #[arg(long, conflicts_with = "remove")]
        allow_active: bool,
        #[arg(long)]
        original_version: Option<String>,
    },
    /// Read the agent guide in the JSON workflow field without starting a daemon
    Instructions {
        /// delegate, manage, ai, panel, goal, feedback, remote or recovery
        topic: Option<String>,
    },
    /// Provision a remote identity or handle an authenticated stdio request
    Remote {
        #[command(subcommand)]
        command: RemoteCommand,
    },
    /// Submit one JSON StartSpec, including remote launch/attach or workflow observation
    StartSpec {
        /// JSON file, or - for stdin (at most 64 KiB)
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        wake: bool,
        #[arg(long, requires = "wake")]
        wait_goal: bool,
    },
    /// Inspect automatic archiving, configure budgets, back up or restore data
    Data {
        #[command(subcommand)]
        command: DataCommand,
    },
    /// Bind this chat/workspace; optionally preview or apply its notification recovery
    Connect {
        #[arg(long)]
        cwd: Option<PathBuf>,
        #[arg(long)]
        recover: bool,
        #[arg(long, requires = "recover")]
        apply: bool,
        #[arg(long, default_value_t = 0, requires = "recover")]
        after: i64,
        #[arg(long, default_value_t = 20, requires = "recover")]
        limit: u32,
        /// Include complete host registration and recovery audit records
        #[arg(long)]
        full: bool,
        /// Use the native-pause protocol only for an independently requested goal pause
        #[arg(long, conflicts_with = "recover")]
        wait_goal: bool,
        /// Continue the same scoped goal-consent request returned by connect
        #[arg(long, conflicts_with = "recover")]
        request_id: Option<String>,
        /// Brief user-visible description of this request
        #[arg(long, conflicts_with = "recover")]
        request_label: Option<String>,
        /// Optional bounded approval (1..16 jobs over 24 hours). Default: reuse for the original goal
        #[arg(long, conflicts_with = "recover")]
        job_count: Option<u32>,
    },
    /// Inspect, confirm an originating-host pause, or cancel future goal waiting
    GoalWait {
        goal_wait_id: String,
        #[arg(
            long,
            requires = "expected_revision",
            conflicts_with = "confirm_paused"
        )]
        cancel: bool,
        /// Confirm only after this chat's native goal tool acknowledged pause
        #[arg(long, requires = "expected_revision")]
        confirm_paused: bool,
        #[arg(long)]
        expected_revision: Option<i64>,
        /// Verify a final delivery against native history in the original chat
        #[arg(long,requires="expected_revision",conflicts_with_all=["cancel","confirm_paused"])]
        reconcile_delivery: Option<String>,
        /// Recover an acknowledged initial pause after its confirmation deadline
        #[arg(long,requires_all=["expected_revision","turn_id"],conflicts_with_all=["confirm_paused","cancel","reconcile_delivery"])]
        recover_paused: bool,
        /// Apply the checked pause only if automatic restoration is still wanted
        #[arg(long, requires = "recover_paused", conflicts_with = "check_only")]
        pause_proof: Option<String>,
        /// Original native confirmation or delegation turn
        #[arg(long)]
        turn_id: Option<String>,
        /// Verify native evidence without starting a daemon or writing the Relay profile
        #[arg(long)]
        check_only: bool,
        /// Return control audits and delivery diagnostics
        #[arg(long)]
        full: bool,
    },
    /// Export, bootstrap or update a plugin runtime and explicitly refresh caches
    Plugin {
        #[command(subcommand)]
        command: PluginCommand,
    },
    /// Run in foreground, explicitly start, or stop the selected daemon
    Daemon {
        #[command(subcommand)]
        command: Option<DaemonCommand>,
    },
    /// Serve MCP on stdio; submissions automatically start the daemon
    Mcp {
        /// Ignore inherited chat identity; use a current-terminal session binding
        #[arg(long)]
        shared_host: bool,
        #[arg(long, hide = true)]
        worker: bool,
    },
    #[cfg(windows)]
    #[command(hide = true)]
    WindowsBridge {
        #[command(subcommand)]
        command: WindowsBridgeCommand,
    },
    #[cfg(windows)]
    #[command(hide = true)]
    WindowsBootstrap {
        endpoint: PathBuf,
        parent_identity: String,
    },
    #[cfg(windows)]
    #[command(hide = true)]
    WindowsWorkload { job_id: String, job_name: String },
    /// Preview/install a stable native executable and local Desktop plugin
    Install {
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long)]
        apply: bool,
    },
    /// Remove the online npm CLI/plugin, or preview/remove an owned native root
    Uninstall {
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long)]
        apply: bool,
        /// Remove only the global npm CLI, retaining host plugin registrations
        #[arg(long, conflicts_with = "root")]
        cli_only: bool,
        /// Stop active tasks before removing the online CLI/plugin; preserve data
        #[arg(long, conflicts_with = "root")]
        force: bool,
    },
    /// Register, refresh, probe or invalidate an exact Agent session
    Session {
        #[command(subcommand)]
        command: SessionCommand,
    },
    /// Inspect durable notifications for one explicitly registered session
    Inbox {
        session_key: String,
        #[arg(long, default_value_t = 0)]
        after: i64,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Inspect deliveries, attempt history or explicitly retry failed delivery
    Delivery {
        #[command(subcommand)]
        command: DeliveryCommand,
    },
    /// Bind jobs to exact session registrations; no latest-session routing
    Target {
        #[command(subcommand)]
        command: TargetCommand,
    },
    /// Preview MCP or local plugin marketplace configuration; write only with --apply
    Setup {
        client: agent_job_relay::integration::Client,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long)]
        apply: bool,
    },
    /// Remove only an unchanged, owned integration entry; job history is preserved
    Integration {
        #[command(subcommand)]
        command: IntegrationCommand,
    },
    /// Send a JSON IPC request; useful for explicit session and delivery operations
    Request { json: String },
    /// Execute explicit argv, or opt into a shell with --shell
    Start {
        /// Short task purpose shown in the task manager (1..80 characters)
        #[arg(long)]
        title: Option<String>,
        /// Label this local task as a background server in the Web UI
        #[arg(long)]
        background_server: bool,
        #[arg(long, conflicts_with = "command")]
        shell: Option<String>,
        #[arg(long, default_value = agent_job_relay::platform::DEFAULT_SHELL)]
        interpreter: String,
        #[arg(long)]
        cwd: Option<PathBuf>,
        #[arg(long)]
        timeout: Option<u64>,
        /// Maximum queue wait from admission (e.g. 30m); defaults to 24h
        #[arg(long, value_parser = parse_seconds)]
        queue_timeout: Option<u64>,
        /// Reject instead of waiting when all execution slots are occupied
        #[arg(long, conflicts_with = "queue_timeout")]
        no_queue: bool,
        #[arg(long)]
        session: Option<String>,
        #[arg(
            long,
            conflicts_with = "session",
            help = "Opt into experimental Desktop wake; bind the current host session automatically"
        )]
        wake: bool,
        #[arg(long)]
        idempotency_key: Option<String>,
        #[arg(long, requires = "wake")]
        wait_goal: bool,
        /// Wait for one or more exact upstream runs before starting (repeatable JOB_ID:RUN_ID)
        #[arg(long, value_name = "JOB_ID:RUN_ID", value_parser = parse_run)]
        after: Vec<agent_job_relay::batch::SelectedRun>,
        /// Upstream outcome required by --after: completed, failed or terminal
        #[arg(long, requires = "after", default_value = "completed", value_parser = parse_chain_trigger)]
        after_on: agent_job_relay::workflow::Trigger,
        /// How multiple --after dependencies combine: all (default) or any
        #[arg(long, requires = "after", default_value = "all", value_parser = parse_join_mode)]
        after_join: agent_job_relay::workflow::JoinMode,
        /// Suppress terminal session notification for this job (useful on upstream chained steps)
        #[arg(long)]
        no_notify: bool,
        #[command(flatten)]
        monitor: RuleArgs,
        #[arg(last = true, required_unless_present = "shell")]
        command: Vec<String>,
    },
    /// Submit 1..16 specs (JSON array or {"workflow":{...},"specs":[...]}) with distinct keys
    StartBatch {
        /// JSON file, or - to read at most 128 KiB from stdin
        #[arg(long)]
        file: PathBuf,
        /// Bind every item to the current Desktop caller (experimental)
        #[arg(long)]
        wake: bool,
        #[arg(long, requires = "wake")]
        wait_goal: bool,
        /// Submit atomically as a workflow group with one merged completion notification
        #[arg(long)]
        workflow: bool,
        /// Optional workflow title (implies --workflow)
        #[arg(long)]
        workflow_title: Option<String>,
        /// Cancel remaining workflow steps if any step fails, times out or orphans (implies --workflow)
        #[arg(long)]
        fail_fast: bool,
    },
    /// Show durable job/run state, exit outcome and process identity
    Status { job_id: String },
    /// Show queue capacity, set a scope's limits, or --reset one or all scopes
    Budgets {
        /// local, background_server, ai, github_actions, remote, remote_default or remote:<target_id>
        scope: Option<String>,
        /// Execution slots (at least 1)
        #[arg(long, requires = "scope", conflicts_with = "reset")]
        parallel: Option<u32>,
        /// Extra waiting slots (0 disables queueing)
        #[arg(long, requires = "scope", conflicts_with = "reset")]
        waiting: Option<u32>,
        /// Restore defaults for this scope (or all scopes when omitted)
        #[arg(long)]
        reset: bool,
    },
    /// Search all hot/archived history; continue with next_cursor even on an empty page
    Search {
        /// Find jobs from this Desktop chat without registering or starting work
        #[arg(long, conflicts_with_all = ["session_key", "same_chat"])]
        current_chat: bool,
        #[command(flatten)]
        session: SessionFilter,
        #[arg(long, default_value = "")]
        text: String,
        /// active (queued, launching or running) or an exact job status
        #[arg(long)]
        status: Option<String>,
        /// local, background_server, remote, github_actions, ai or retired_observation
        #[arg(long, value_parser = parse_task_type)]
        task_type: Option<agent_job_relay::core::TaskType>,
        #[arg(long)]
        cwd: Option<String>,
        /// Inclusive Unix timestamp in milliseconds
        #[arg(long)]
        created_after: Option<i64>,
        #[arg(long)]
        created_before: Option<i64>,
        #[arg(long)]
        before: Option<i64>,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Locate literal text in retained logs, with original byte offsets and context
    SearchLogs {
        job_id: String,
        #[arg(long)]
        text: String,
        #[arg(long, default_value = "stdout")]
        stream: String,
        #[arg(long, default_value_t = 0)]
        cursor: u64,
        #[arg(long)]
        end: Option<u64>,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// List jobs with a bounded page and continuation cursor
    List {
        #[command(flatten)]
        session: SessionFilter,
        #[arg(long, default_value_t = 0)]
        after: i64,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Read bounded stdout/stderr bytes or follow output
    Logs {
        job_id: String,
        #[arg(
            long,
            help = "Follow output until terminal state; Ctrl-C stops only the viewer"
        )]
        follow: bool,
        /// Export retained UTF-8-lossy text with explicit gap markers to a new file
        #[arg(long, conflicts_with_all = ["follow", "cursor", "limit"])]
        export: Option<PathBuf>,
        /// Read the last `limit` retained bytes instead of starting at `cursor`
        #[arg(long, conflicts_with_all = ["follow", "export", "cursor"])]
        tail: bool,
        #[arg(long, default_value = "stdout")]
        stream: String,
        #[arg(long, default_value_t = 0)]
        cursor: u64,
        #[arg(long, default_value_t = 4096)]
        limit: u32,
    },
    /// Read durable events after a monotonic cursor
    Events {
        job_id: String,
        #[arg(long, default_value_t = 0)]
        after: i64,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Wait at most 30 seconds for new events or terminal state
    Wait {
        job_id: String,
        #[arg(long, default_value_t = 0)]
        after: i64,
        #[arg(long, default_value_t = 10)]
        seconds: u32,
    },
    /// Request a stop for one job, a workflow, or end read-only observation
    Stop {
        #[arg(required_unless_present = "workflow", conflicts_with = "workflow")]
        job_id: Option<String>,
        /// Stop every unfinished member of this workflow in one transaction
        #[arg(long, value_name = "WORKFLOW_ID")]
        workflow: Option<String>,
        #[arg(long, default_value_t = 5, value_parser=parse_grace)]
        grace: u32,
        #[arg(long, default_value_t = 0, value_parser=parse_grace, conflicts_with = "workflow")]
        wait: u32,
        /// Stop without notifying bound sessions
        #[arg(long)]
        no_notify: bool,
    },
    /// Stop up to 100 reviewed runs together. Read-only targets keep running.
    StopBatch {
        /// Use exact pairs from search. A mismatch rejects the whole selection.
        #[arg(required = true, value_name = "JOB_ID:RUN_ID", value_parser = parse_run)]
        runs: Vec<agent_job_relay::batch::SelectedRun>,
        #[arg(long, default_value_t = 5, value_parser=parse_grace)]
        grace: u32,
        /// Stop without notifying bound sessions
        #[arg(long)]
        no_notify: bool,
    },
    /// Inspect jobs, workflows, output tails and monitor evidence; watching never owns a job
    Inspect {
        #[arg(conflicts_with = "workflow")]
        job_id: Option<String>,
        /// Inspect all steps and summary of one workflow group
        #[arg(long, value_name = "WORKFLOW_ID", conflicts_with = "job_id")]
        workflow: Option<String>,
        #[arg(long)]
        watch: bool,
        #[arg(long)]
        json: bool,
        /// Return the bounded Agent result summary (same as default MCP inspection)
        #[arg(long)]
        compact: bool,
        /// Include bounded stdout/stderr excerpts with --compact even on completed/active runs
        #[arg(long, requires = "compact")]
        include_output: bool,
        #[arg(long)]
        before: Option<i64>,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Open the bundled local Web UI for this exact profile
    Ui {
        job_id: Option<String>,
        #[arg(long)]
        no_open: bool,
        #[arg(long)]
        install_root: Option<PathBuf>,
    },
    /// Configure durable runner-owned monitoring
    Monitor {
        #[command(subcommand)]
        command: MonitorCommand,
    },
    /// Diagnose connectivity and persistent store health
    Doctor {
        #[arg(long)]
        client: Option<agent_job_relay::integration::Client>,
        #[arg(long, requires = "client")]
        config: Option<PathBuf>,
        /// Exercise stdio initialize/tools discovery without contacting a Desktop host
        #[arg(long)]
        check_mcp: bool,
    },
    #[command(hide = true)]
    Runner { job_id: String, nonce: String },
}
#[derive(Subcommand)]
pub(super) enum RemoteCommand {
    /// Explicitly create/read a stable identity for this remote profile
    Init,
    /// Handle one bounded JSON request; intended for SSH/custom transports
    Serve,
}
#[derive(Subcommand)]
pub(super) enum DataCommand {
    /// Show capacity, policy, latest automatic scan and backup health
    Status,
    /// Check SQLite integrity and foreign keys without contacting a host
    Check,
    /// Show or preview policy changes; defaults archive and back up automatically
    Policy {
        #[arg(long)]
        hot_jobs: Option<u32>,
        #[arg(long)]
        archive_after_days: Option<u32>,
        #[arg(long)]
        hot_log_mib: Option<u32>,
        #[arg(long)]
        backup_hours: Option<u32>,
        #[arg(long)]
        backup_keep: Option<u32>,
        /// Warn below this free-space threshold; 0 disables the warning
        #[arg(long)]
        disk_warn_mib: Option<u32>,
        /// Refuse new jobs below this free-space threshold; 0 disables refusal
        #[arg(long)]
        disk_stop_new_jobs_mib: Option<u32>,
        #[arg(long)]
        apply: bool,
    },
    /// Preview one automatic-maintenance batch; --apply also runs due backups
    Maintain {
        #[arg(long)]
        apply: bool,
    },
    /// Create an additional consistent database/log snapshot in this profile
    Backup,
    /// Restore a verified snapshot to a new profile; never replay commands
    Restore {
        #[arg(long)]
        from: PathBuf,
        #[arg(long)]
        to: PathBuf,
    },
}
#[derive(Subcommand)]
pub(super) enum PluginCommand {
    /// Install or update a checked bundle and its marketplace entry; preserve history
    Install {
        #[arg(long)]
        root: Option<PathBuf>,
        /// Omit when running from the exported bundle's launcher
        #[arg(long = "from")]
        bundle: Option<PathBuf>,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        cache: Vec<PathBuf>,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        full: bool,
    },
    /// Inspect/finish one interrupted installation or cache replacement
    Repair {
        /// Exact installation or cache directory with a pending operation
        #[arg(long)]
        path: PathBuf,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long)]
        apply: bool,
    },
    /// Export an offline native-platform bundle with native runtime; no recipient Rust toolchain
    Pack {
        #[arg(long)]
        output: PathBuf,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long)]
        apply: bool,
    },
    /// From a bundle's relay: install runtime and register the local marketplace
    Bootstrap {
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long)]
        apply: bool,
    },
    /// Import a checked bundle; keep the installed profile and refuse downgrades
    Update {
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long = "from")]
        bundle: PathBuf,
        /// Explicit host cache directory; repeat for multiple caches
        #[arg(long)]
        cache: Vec<PathBuf>,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long)]
        apply: bool,
    },
    /// Inspect the managed installation and caller-specified cache snapshots
    Status {
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        cache: Vec<PathBuf>,
    },
    /// Manage only explicitly selected cache directories, never scan host storage
    Cache {
        #[command(subcommand)]
        command: CacheCommand,
    },
}
#[cfg(windows)]
#[derive(Subcommand)]
pub(super) enum WindowsBridgeCommand {
    Prepare,
    Secure { endpoint: PathBuf, server_pid: u32 },
}
#[derive(Subcommand)]
pub(super) enum CacheCommand {
    /// Replace an unchanged cache snapshot from the installed plugin; retain a backup
    Refresh {
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        path: PathBuf,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long)]
        apply: bool,
    },
}
#[derive(Subcommand)]
pub(super) enum IntegrationCommand {
    Remove {
        client: agent_job_relay::integration::Client,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long)]
        apply: bool,
    },
}
#[derive(Subcommand)]
pub(super) enum SessionCommand {
    /// Preview recovery for this exact chat; --apply rebinds unexpired notifications
    Recover {
        #[arg(long)]
        apply: bool,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long, default_value_t = 0)]
        after: i64,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Register and probe the current Desktop context (experimental opt-in)
    Connect {
        /// Return only the binding key and capability, without private host paths
        #[arg(long)]
        brief: bool,
    },
    Register {
        #[arg(long)]
        agent: String,
        #[arg(long)]
        session_id: String,
        #[arg(long)]
        instance_id: String,
        #[arg(long)]
        host_id: String,
        #[arg(long)]
        endpoint: Option<PathBuf>,
        #[arg(long)]
        caller_thread_id: Option<String>,
        #[arg(long)]
        experimental: bool,
        #[arg(long, default_value_t = 3600)]
        lease_seconds: u32,
        /// Renew this owned Desktop binding after a same-endpoint probe at delivery
        #[arg(long)]
        renew_on_delivery: bool,
    },
    List {
        #[arg(long, default_value_t = 0)]
        after: i64,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    Probe {
        session_key: String,
    },
    Invalidate {
        session_key: String,
    },
}
#[derive(Subcommand)]
pub(super) enum DaemonCommand {
    /// Start independently without submitting a job; use outside restrictive host jobs
    Start {
        /// Use this install's recorded state, overriding --state-dir/AJR_STATE_DIR
        #[arg(long)]
        install_root: Option<PathBuf>,
    },
    /// Stop only this daemon; independent runners continue and data is retained
    Stop {
        /// Use this install's recorded state, overriding --state-dir/AJR_STATE_DIR
        #[arg(long)]
        install_root: Option<PathBuf>,
    },
}
#[derive(Subcommand)]
pub(super) enum DeliveryCommand {
    List {
        #[arg(long)]
        job_id: Option<String>,
        #[arg(long, default_value_t = 0)]
        after: i64,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    Attempts {
        delivery_id: String,
        #[arg(long, default_value_t = 0)]
        after: u32,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    Retry {
        delivery_id: String,
    },
}
#[derive(Subcommand)]
pub(super) enum TargetCommand {
    Add {
        job_id: String,
        session_key: String,
        #[arg(long)]
        replay: bool,
    },
    Rebind {
        target_id: String,
        session_key: String,
    },
}

#[derive(Subcommand)]
pub(super) enum MonitorCommand {
    List {
        job_id: String,
    },
    Add {
        job_id: String,
        #[command(flatten)]
        rule: RuleArgs,
    },
    Update {
        job_id: String,
        rule_id: String,
        #[arg(long)]
        revision: i64,
        #[command(flatten)]
        rule: RuleArgs,
    },
    Enable {
        job_id: String,
        rule_id: String,
        #[arg(long)]
        revision: i64,
    },
    Disable {
        job_id: String,
        rule_id: String,
        #[arg(long)]
        revision: i64,
    },
    Remove {
        job_id: String,
        rule_id: String,
        #[arg(long)]
        revision: i64,
    },
}
#[derive(clap::Args)]
#[group(id = "rule_options", multiple = true)]
pub(super) struct RuleArgs {
    #[arg(long, group = "condition", value_parser=parse_seconds)]
    pub no_output: Option<u64>,
    #[arg(long, group = "condition", value_parser=parse_seconds)]
    pub elapsed: Option<u64>,
    #[arg(long, group = "condition")]
    pub contains: Option<String>,
    /// JSON object with source, trigger and cooldown_seconds (unreleased)
    #[arg(long, group = "condition")]
    pub progress: Option<String>,
    /// JSON object with optional rule_id and required cooldown_seconds
    #[arg(long, group = "condition")]
    pub remote_alert: Option<String>,
    #[arg(long, default_value = "both")]
    pub stream: String,
    #[arg(long, default_value = "alert")]
    pub action: String,
    #[arg(long)]
    pub notify_agent: bool,
    #[arg(long, default_value_t = 5, value_parser=parse_grace)]
    pub grace: u32,
}

fn parse_seconds(value: &str) -> Result<u64, String> {
    let (number, multiplier) = match value.as_bytes().last() {
        Some(b's') => (&value[..value.len() - 1], 1),
        Some(b'm') => (&value[..value.len() - 1], 60),
        Some(b'h') => (&value[..value.len() - 1], 3600),
        Some(b'd') => (&value[..value.len() - 1], 86400),
        _ => (value, 1),
    };
    number
        .parse::<u64>()
        .ok()
        .and_then(|v| v.checked_mul(multiplier))
        .ok_or_else(|| "use seconds or a duration such as 30s, 10m or 2h".into())
}
fn parse_grace(value: &str) -> Result<u32, String> {
    u32::try_from(parse_seconds(value)?).map_err(|_| "duration is too large".into())
}

fn parse_task_type(value: &str) -> Result<agent_job_relay::core::TaskType, String> {
    serde_json::from_value(serde_json::json!(value)).map_err(|e| e.to_string())
}

fn parse_chain_trigger(value: &str) -> Result<agent_job_relay::workflow::Trigger, String> {
    value.parse().map_err(|e: anyhow::Error| e.to_string())
}

fn parse_join_mode(value: &str) -> Result<agent_job_relay::workflow::JoinMode, String> {
    value.parse().map_err(|e: anyhow::Error| e.to_string())
}

fn parse_run(value: &str) -> Result<agent_job_relay::batch::SelectedRun, String> {
    let (job_id, run_id) = value.split_once(':').ok_or("expected JOB_ID:RUN_ID")?;
    for id in [job_id, run_id] {
        agent_job_relay::core::validate_id(id).map_err(|e| e.to_string())?;
    }
    Ok(agent_job_relay::batch::SelectedRun {
        job_id: job_id.into(),
        run_id: run_id.into(),
    })
}
