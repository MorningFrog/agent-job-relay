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
        allow: Vec<String>,
        #[arg(long)]
        concurrency: Option<u32>,
    },
}
pub(super) async fn run(config: &Config, command: Action) -> Result<()> {
    let refresh = matches!(command, Action::Refresh(_) | Action::Doctor(_));
    let models = matches!(command, Action::Models(_));
    let value = match command {
        Action::Configure {
            tool,
            path,
            disabled,
            allow,
            concurrency,
        } => serde_json::to_value(ai::configure(
            config,
            &tool,
            ai::Settings {
                path,
                disabled,
                allow,
                concurrency,
                ..Default::default()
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
    Ok(())
}
