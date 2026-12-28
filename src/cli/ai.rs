use agent_job_relay::{
    ai::{self, Query},
    config::Config,
};
use anyhow::Result;
use clap::{Args, Subcommand};
use std::path::PathBuf;

#[derive(Args)]
pub(super) struct Filter {
    #[arg(long)]
    tool: Option<String>,
    #[arg(long)]
    instance: Option<String>,
    #[arg(long)]
    model: Option<String>,
    #[arg(long)]
    effort: Option<String>,
    #[arg(long)]
    refresh: bool,
}
#[derive(Subcommand)]
pub(super) enum Action {
    /// Read a task's submitted input and retained final answer, including failed audits
    Transcript { job_id: String },
    /// Submit an authorized task, optionally waiting for its terminal result
    Delegate(Box<Delegate>),
    /// Send an authorized follow-up to the exact session of --previous-job
    Continue(Box<Delegate>),
    /// List detected installations without starting them
    List(Filter),
    /// List model IDs and supported reasoning efforts
    Models(Filter),
    /// Probe installed tools and refresh cached model directories
    Refresh(Filter),
    /// Check CLI model discovery and report errors
    Doctor(Filter),
    /// Replace the local tool policy (omitted fields reset)
    Configure {
        #[arg(long)]
        tool: String,
        #[arg(long)]
        path: Option<PathBuf>,
        #[arg(long)]
        disabled: bool,
        #[arg(long)]
        default_model: Option<String>,
        #[arg(long, requires = "default_model")]
        default_effort: Option<String>,
        #[arg(long, value_enum, default_value = "read-only")]
        default_permission: ai::Permission,
        #[arg(long)]
        allow: Vec<String>,
        #[arg(long)]
        concurrency: Option<u32>,
        /// Task name and preferred model ID as task=model (repeatable)
        #[arg(long)]
        prefer: Vec<String>,
    },
}
pub(super) async fn run(config: &Config, command: Action) -> Result<()> {
    let refresh = matches!(command, Action::Refresh(_) | Action::Doctor(_));
    let models = matches!(command, Action::Models(_));
    let value = match command {
        Action::Transcript { job_id } => {
            let store = agent_job_relay::storage::Store::readonly(config.clone());
            let data = ai::transcript(&store, job_id, None, true, None).await?;
            println!("{data}");
            return Ok(());
        }
        Action::Delegate(d) => {
            anyhow::ensure!(d.previous_job.is_none(), "use ai continue");
            delegate(config, *d).await?
        }
        Action::Continue(d) => {
            anyhow::ensure!(d.previous_job.is_some(), "--previous-job is required");
            delegate(config, *d).await?
        }
        Action::Configure {
            tool,
            path,
            disabled,
            default_model,
            default_effort,
            default_permission,
            allow,
            concurrency,
            prefer,
        } => serde_json::to_value(ai::configure(
            config,
            &tool,
            ai::Settings {
                path,
                disabled,
                default_model,
                default_effort,
                default_permission,
                allow,
                concurrency,
                preferences: prefer
                    .iter()
                    .map(|p| {
                        p.split_once('=')
                            .map(|(k, v)| (k.into(), v.into()))
                            .ok_or_else(|| anyhow::anyhow!("use task=model"))
                    })
                    .collect::<Result<_>>()?,
            },
        )?)?,
        Action::List(f) | Action::Models(f) | Action::Refresh(f) | Action::Doctor(f) => {
            ai::discover(
                config,
                Query {
                    tool: f.tool,
                    instance: f.instance,
                    model: f.model,
                    effort: f.effort,
                    refresh: refresh || f.refresh,
                },
                models,
            )
            .await?
        }
    };
    println!("{value}");
    anyhow::ensure!(
        !value["status"]
            .as_str()
            .is_some_and(|s| agent_job_relay::core::terminal(s) && s != "completed"),
        "AI task did not complete successfully"
    );
    Ok(())
}

#[derive(Args)]
pub(super) struct Delegate {
    #[arg(long)]
    previous_job: Option<String>,
    #[arg(long)]
    preference: Option<String>,
    /// Ordered alternative Target in JSON (repeatable)
    #[arg(long)]
    alternative: Vec<String>,
    #[arg(long, default_value = "")]
    tool: String,
    #[arg(long)]
    instance: Option<String>,
    #[arg(long, default_value = "")]
    model: String,
    #[arg(long)]
    effort: Option<String>,
    /// Use - to read from stdin
    #[arg(long)]
    prompt: String,
    #[arg(long)]
    context: Option<String>,
    #[arg(long)]
    base_commit: Option<String>,
    #[arg(long)]
    file: Vec<String>,
    #[arg(long)]
    write_path: Vec<String>,
    #[arg(long)]
    git_commit: bool,
    /// New tasks use the saved permission (initially read-only). Specify the original mode on follow-ups.
    #[arg(long, value_enum)]
    mode: Option<ai::Mode>,
    /// Authorize a specific permission for this task. Turbo and full-access bypass sandbox protection.
    #[arg(long, value_enum)]
    permission: Option<ai::Permission>,
    #[arg(long)]
    cwd: Option<PathBuf>,
    #[arg(long)]
    key: Option<String>,
    #[arg(long)]
    request_id: Option<String>,
    #[arg(long)]
    job_limit: Option<u32>,
    #[arg(long, default_value_t = 1800)]
    timeout_seconds: u64,
    #[arg(long, conflicts_with = "wait")]
    wake: bool,
    #[arg(long)]
    wait: bool,
}

async fn delegate(config: &Config, d: Delegate) -> Result<serde_json::Value> {
    use agent_job_relay::{
        client, core,
        ipc::{self, Request},
    };
    let prompt = if d.prompt == "-" {
        use std::io::Read;
        let mut input = String::new();
        std::io::stdin().take(32769).read_to_string(&mut input)?;
        input
    } else {
        d.prompt
    };
    let mode = d
        .mode
        .unwrap_or(if d.previous_job.is_some() || !d.alternative.is_empty() {
            ai::Mode::ReadOnly
        } else {
            ai::Mode::Configured
        });
    let task = ai::Task {
        user_authorized: true,
        previous_job: d.previous_job,
        alternatives: d
            .alternative
            .iter()
            .map(|s| serde_json::from_str(s))
            .collect::<serde_json::Result<_>>()?,
        preference: d.preference,
        target: ai::Target {
            tool: d.tool,
            model: d.model,
            instance: d.instance,
            effort: d.effort,
        },
        prompt,
        context: d.context,
        mode,
        permission: d.permission,
        files: d.file,
        write_paths: d.write_path,
        base_commit: d.base_commit,
        git_commit: d.git_commit,
        snapshot_audit: false,
        request_id: d.request_id,
        job_limit: d.job_limit,
    };
    let spec = task.spec(
        d.cwd.unwrap_or(std::env::current_dir()?),
        d.key.unwrap_or_else(core::id),
        d.timeout_seconds,
    );
    let receipt = client::start(config, spec, d.wake).await?;
    if !d.wait {
        return Ok(receipt);
    }
    let Some(id) = receipt["job"]["job_id"].as_str() else {
        return Ok(receipt);
    };
    eprintln!("Waiting for job {id}");
    let mut after = 0;
    loop {
        let result = ipc::call(
            config,
            Request::Wait {
                job_id: id.into(),
                after,
                seconds: 25,
            },
        )
        .await?;
        if result["job"]["status"].as_str().is_some_and(core::terminal) {
            return Ok(result["job"].clone());
        }
        after = result["next_cursor"].as_i64().unwrap_or(after);
    }
}
