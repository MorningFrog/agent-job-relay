//! CLI dispatch and profile selection. Runtime behavior stays in the library.

mod ai;
mod args;
mod insights;

use agent_job_relay::{
    config::Config,
    core::{CommandSpec, StartSpec},
    ipc::{self, Request},
};
use anyhow::{Context, Result};
use args::*;
use clap::Parser;
use std::{collections::BTreeMap, path::PathBuf};

pub(super) async fn run() -> Result<()> {
    let cli = Cli::parse();
    let online_remove = matches!(&cli.command, Commands::Uninstall { root: None, .. })
        && std::env::var_os("AJR_NPM_LAUNCHER").is_some();
    let remove_install = matches!(&cli.command, Commands::Uninstall { .. });
    let mut state = cli.state_dir;
    if let Commands::Plugin {
        command: PluginCommand::Bootstrap { root, .. } | PluginCommand::Install { root, .. },
    } = &cli.command
    {
        let root = root
            .clone()
            .map(Ok)
            .unwrap_or_else(agent_job_relay::deployment::plugin_root)?;
        // A lifecycle operation cannot switch an existing profile through an
        // unrelated exported AJR_STATE_DIR. Fresh bootstrap may select a state.
        if let Some(installed) = agent_job_relay::deployment::installation_state(&root)? {
            state = Some(installed);
        }
    }
    if let Commands::Daemon {
        command:
            Some(
                DaemonCommand::Stop {
                    install_root: Some(root),
                }
                | DaemonCommand::Start {
                    install_root: Some(root),
                },
            ),
    } = &cli.command
    {
        state = Some(agent_job_relay::deployment::installation_state(root)?
            .context("no owned installation at --install-root; use an existing installation or an explicit --state-dir")?);
    }
    if state.is_none()
        && !online_remove
        && let Commands::Install { root, .. } | Commands::Uninstall { root, .. } = &cli.command
    {
        let root = root
            .clone()
            .map(Ok)
            .unwrap_or_else(agent_job_relay::deployment::default_root)?;
        state = agent_job_relay::deployment::installation_state(&root)?;
    }
    if let Commands::Ui {
        install_root: Some(root),
        ..
    } = &cli.command
    {
        state = Some(
            agent_job_relay::deployment::installation_state(root)?
                .context("no owned installation at --install-root")?,
        );
    }
    let config = Config::new(state)?;
    if let Commands::Uninstall {
        cli_only, force, ..
    } = &cli.command
    {
        anyhow::ensure!(
            online_remove || (!cli_only && !force),
            "--cli-only/--force require the global npm entry without --root"
        );
    }
    let req = match cli.command {
        Commands::Ai { command } => return ai::run(&config, command).await,
        Commands::Insights { command } => return insights::run(&config, command).await,
        Commands::Update {
            dry_run,
            cli_only,
            to,
            pre_release,
        } => {
            anyhow::ensure!(
                std::env::var_os("AJR_NPM_LAUNCHER").is_some(),
                "Online updates require the npm CLI. Install it once: npm install --global --ignore-scripts --registry=https://registry.npmjs.org agent-job-relay-runtime@latest. Native installations use plugin install --from <bundle>."
            );
            if let Some(version) = &to {
                agent_job_relay::online_update::validate_version(version)?;
            }
            agent_job_relay::tool_version::CODEX
                .check_path(!cli_only)
                .await?;
            println!(
                "{}",
                serde_json::json!({"operation":"online_update","dry_run":dry_run,"cli_only":cli_only,"to":to,"pre_release":pre_release,"state_dir":config.root})
            );
            return Ok(());
        }
        Commands::UpdateGuard {
            installation,
            profile,
            target_version,
            apply,
            remove,
            force,
            allow_active,
            original_version,
        } => {
            return agent_job_relay::online_update::guard(
                installation,
                profile,
                &target_version,
                apply,
                if remove {
                    agent_job_relay::online_update::GuardMode::Remove { force }
                } else {
                    agent_job_relay::online_update::GuardMode::Update { allow_active }
                },
                original_version.as_deref(),
            )
            .await;
        }
        Commands::Uninstall {
            root: None,
            dry_run,
            cli_only,
            force,
            ..
        } if online_remove => {
            println!(
                "{}",
                serde_json::json!({"operation":"online_uninstall","dry_run":dry_run,"cli_only":cli_only,"force":force,"state_dir":config.root})
            );
            return Ok(());
        }
        Commands::Instructions { topic } => {
            println!(
                "{}",
                serde_json::to_string(&agent_job_relay::mcp::workflow(topic.as_deref())?)?
            );
            return Ok(());
        }
        Commands::Remote { command } => {
            match command {
                RemoteCommand::Init => {
                    println!("{}", agent_job_relay::remote::initialize(&config)?)
                }
                RemoteCommand::Serve => agent_job_relay::remote::serve(config).await?,
            }
            return Ok(());
        }
        Commands::StartSpec {
            file,
            wake,
            wait_goal,
        } => {
            use std::io::Read;
            let reader: Box<dyn Read> = if file == std::path::Path::new("-") {
                Box::new(std::io::stdin())
            } else {
                Box::new(std::fs::File::open(file)?)
            };
            let mut bytes = Vec::new();
            reader.take(65537).read_to_end(&mut bytes)?;
            anyhow::ensure!(bytes.len() <= 65536, "specification exceeds 64 KiB");
            let spec = serde_json::from_slice(&bytes).context("input must be a JSON StartSpec")?;
            let value = if wait_goal {
                agent_job_relay::client::start_waiting(&config, vec![spec], false).await?
            } else {
                agent_job_relay::client::start(&config, spec, wake).await?
            };
            println!("{}", serde_json::to_string(&value)?);
            return Ok(());
        }
        Commands::Ui {
            job_id, no_open, ..
        } => {
            if let Some(id) = &job_id {
                agent_job_relay::core::validate_id(id)?;
            }
            let health = agent_job_relay::client::start_daemon(&config).await?;
            anyhow::ensure!(
                health["runtime_monitoring"] == true,
                "selected daemon {} does not support the Web UI; finish its active jobs, explicitly run daemon stop for this same profile, then retry ui. No daemon was restarted",
                health["version"].as_str().unwrap_or("unknown")
            );
            let info = ipc::call(&config, Request::UiInfo).await?;
            let mut url = info["access_url"]
                .as_str()
                .context(
                    "Web UI unavailable; inspect doctor for its startup error or AJR_WEB_UI=off",
                )?
                .to_owned();
            if let Some(id) = job_id {
                url.push_str(&format!("&job={id}"));
            }
            println!("{}", serde_json::json!({"url":url,"profile":config.root}));
            if !no_open && let Err(error) = agent_job_relay::platform::open_browser(&url) {
                eprintln!("Open the URL above in your browser: {error}");
            }
            return Ok(());
        }
        Commands::Data { command } => {
            use agent_job_relay::{maintenance, storage::Store};
            let value = if let DataCommand::Restore { from, to } = command {
                maintenance::restore(from, to).await?
            } else {
                // Explicit data maintenance never starts a daemon or a workload.
                config.prepare()?;
                let store = Store::new(config);
                store.init().await?;
                match command {
                    DataCommand::Status => store.data_status().await?,
                    DataCommand::Check => store.data_check().await?,
                    DataCommand::Maintain { apply } => store.maintain(apply).await?,
                    DataCommand::Backup => store.backup().await?,
                    DataCommand::Policy {
                        hot_jobs,
                        archive_after_days,
                        hot_log_mib,
                        backup_hours,
                        backup_keep,
                        disk_warn_mib,
                        disk_stop_new_jobs_mib,
                        apply,
                    } => {
                        let mut policy: maintenance::Policy = serde_json::from_value(
                            store.data_policy(None, false).await?["policy"].clone(),
                        )?;
                        if let Some(value) = hot_jobs {
                            policy.hot_jobs = value;
                        }
                        if let Some(value) = archive_after_days {
                            policy.archive_after_days = value;
                        }
                        if let Some(value) = hot_log_mib {
                            policy.hot_log_mib = value;
                        }
                        if let Some(value) = backup_hours {
                            policy.backup_hours = value;
                        }
                        if let Some(value) = backup_keep {
                            policy.backup_keep = value;
                        }
                        if let Some(value) = disk_warn_mib {
                            policy.disk_warn_mib = value;
                        }
                        if let Some(value) = disk_stop_new_jobs_mib {
                            policy.disk_stop_new_jobs_mib = value;
                        }
                        store.data_policy(Some(policy), apply).await?
                    }
                    DataCommand::Restore { .. } => unreachable!(),
                }
            };
            println!("{}", serde_json::to_string_pretty(&value)?);
            return Ok(());
        }
        Commands::Connect {
            cwd,
            recover,
            apply,
            after,
            limit,
            full,
            wait_goal,
            request_id,
            request_label,
            job_count,
        } => {
            let value = if request_id.is_some() || request_label.is_some() || job_count.is_some() {
                agent_job_relay::client::connect_request(
                    &config,
                    cwd.unwrap_or(std::env::current_dir()?),
                    agent_job_relay::goal_consent::Options {
                        request_id,
                        label: request_label,
                        job_limit: job_count,
                        user_authorized: wait_goal,
                    },
                )
                .await?
            } else if wait_goal {
                agent_job_relay::client::connect_with_goal(
                    &config,
                    cwd.unwrap_or(std::env::current_dir()?),
                )
                .await?
            } else {
                agent_job_relay::client::connect_context(
                    &config,
                    cwd.unwrap_or(std::env::current_dir()?),
                    recover.then_some((apply, after, limit)),
                )
                .await?
            };
            println!(
                "{}",
                serde_json::to_string(&if full {
                    value
                } else {
                    agent_job_relay::client::brief_binding(value)
                })?
            );
            return Ok(());
        }
        Commands::GoalWait {
            goal_wait_id,
            cancel,
            confirm_paused,
            expected_revision,
            reconcile_delivery,
            recover_paused,
            pause_proof,
            turn_id,
            check_only,
            full,
        } => {
            anyhow::ensure!(
                recover_paused
                    || reconcile_delivery.is_some()
                    || (!check_only && turn_id.is_none()),
                "--check-only and --turn-id require a recovery operation"
            );
            let request = if recover_paused {
                anyhow::ensure!(
                    check_only || pause_proof.is_some(),
                    "preview with --check-only or supply the verified --pause-proof"
                );
                Request::RecoverGoalPause {
                    goal_wait_id,
                    expected_revision: expected_revision.context("missing revision")?,
                    turn_id: turn_id.context("missing confirmation turn")?,
                    caller_snapshot: None,
                    proof: pause_proof,
                }
            } else if let Some(delivery_id) = reconcile_delivery {
                Request::ReconcileGoalDelivery {
                    goal_wait_id,
                    delivery_id,
                    expected_revision: expected_revision
                        .context("expected revision is required")?,
                    turn_id,
                    check_only,
                }
            } else {
                Request::GoalWait {
                    goal_wait_id,
                    cancel,
                    confirm_paused,
                    expected_revision,
                }
            };
            let value = agent_job_relay::client::call(&config, request).await?;
            let value = if full {
                value
            } else {
                agent_job_relay::output::compact("goal_wait", value)
            };
            println!("{}", serde_json::to_string(&value)?);
            return Ok(());
        }
        Commands::Plugin { command } => {
            let result: serde_json::Value = async {
                use agent_job_relay::{deployment, plugin};
                let root =
                    |path: Option<PathBuf>| path.map(Ok).unwrap_or_else(deployment::plugin_root);
                match command {
                    PluginCommand::Install {
                        root: path,
                        bundle,
                        config: marketplace,
                        cache,
                        apply,
                        full,
                        ..
                    } => {
                        let marketplace = marketplace.map(Ok).unwrap_or_else(|| {
                            agent_job_relay::integration::default_path(
                                agent_job_relay::integration::Client::Plugin,
                            )
                        })?;
                        let value = plugin::install(
                            &config,
                            root(path)?,
                            bundle,
                            marketplace,
                            cache,
                            apply,
                        )
                        .await?;
                        Ok(if full {
                            value
                        } else {
                            agent_job_relay::output::installation(value)
                        })
                    }
                    PluginCommand::Repair { path, apply, .. } => {
                        agent_job_relay::lifecycle::repair(path, apply)
                    }
                    PluginCommand::Pack { output, apply, .. } => plugin::pack(output, apply),
                    PluginCommand::Bootstrap {
                        root: path,
                        config: marketplace,
                        apply,
                        ..
                    } => {
                        let marketplace = marketplace.map(Ok).unwrap_or_else(|| {
                            agent_job_relay::integration::default_path(
                                agent_job_relay::integration::Client::Plugin,
                            )
                        })?;
                        plugin::bootstrap(&config, root(path)?, marketplace, apply).await
                    }
                    PluginCommand::Update {
                        root: path,
                        bundle,
                        cache,
                        apply,
                        ..
                    } => plugin::update(root(path)?, bundle, cache, apply).await,
                    PluginCommand::Status { root: path, cache } => {
                        plugin::status(root(path)?, cache)
                    }
                    PluginCommand::Cache {
                        command:
                            CacheCommand::Refresh {
                                root: path,
                                path: cache,
                                apply,
                                ..
                            },
                    } => plugin::refresh_cache(root(path)?, cache, apply),
                }
            }
            .await?;
            println!("{}", serde_json::to_string_pretty(&result)?);
            return Ok(());
        }
        Commands::Doctor {
            client,
            config: path,
            check_mcp,
        } => {
            let mut report = agent_job_relay::diagnostics::report(&config, true).await?;
            if check_mcp {
                report["stdio_self_check"] =
                    agent_job_relay::diagnostics::check_mcp(&config).await?;
            }
            report["mcp_registration"] = serde_json::json!(
                "not checked; use doctor --client codex --config <absolute-path>"
            );
            if let Some(client) = client {
                let path = path
                    .map(Ok)
                    .unwrap_or_else(|| agent_job_relay::integration::default_path(client))?;
                let preview =
                    agent_job_relay::integration::configure(&config, client, path, false, false)?;
                report["mcp_registration"] = serde_json::json!({"config_path":preview["config_path"],"matches_current_binary":preview["changed"]==false,"next_step":"Use setup --dry-run; restart the client after applying. Registration alone cannot verify a live MCP connection."});
            }
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
        Commands::Logs {
            job_id,
            stream,
            export: Some(path),
            ..
        } => {
            let result =
                agent_job_relay::client::export_logs(&config, job_id, stream, path).await?;
            println!("{}", serde_json::to_string_pretty(&result)?);
            return Ok(());
        }
        Commands::Logs {
            job_id,
            stream,
            cursor,
            limit,
            follow: true,
            ..
        } => {
            let mut cursor = cursor;
            loop {
                let v = ipc::call(
                    &config,
                    Request::Logs {
                        job_id: job_id.clone(),
                        stream: stream.clone(),
                        cursor,
                        limit,
                        tail: false,
                    },
                )
                .await?;
                if let Some(from) = v["skipped"]["from"].as_u64() {
                    println!(
                        "\n[AgentJobRelay missing bytes {from}..{}]",
                        v["skipped"]["to"]
                    );
                }
                cursor = v["next_cursor"].as_u64().unwrap();
                let bytes = v["bytes"].as_u64().unwrap();
                if bytes > 0 {
                    print!("{}", v["text"].as_str().unwrap_or(""));
                    use std::io::Write;
                    std::io::stdout().flush()?;
                }
                if bytes == 0 {
                    let status = ipc::call(
                        &config,
                        Request::Status {
                            job_id: job_id.clone(),
                        },
                    )
                    .await?;
                    if agent_job_relay::core::terminal(status["status"].as_str().unwrap_or("")) {
                        break;
                    }
                }
                if bytes > 0 {
                    continue;
                }
                tokio::select! {_=tokio::signal::ctrl_c()=>break,_=tokio::time::sleep(std::time::Duration::from_millis(200))=>{}}
            }
            return Ok(());
        }
        Commands::Session { command } => match command {
            SessionCommand::Recover {
                apply,
                after,
                limit,
                ..
            } => {
                let value = agent_job_relay::client::recover(&config, apply, after, limit).await?;
                println!("{}", serde_json::to_string_pretty(&value)?);
                return Ok(());
            }
            SessionCommand::Connect { brief } => {
                let value = agent_job_relay::client::connect_context(
                    &config,
                    std::env::current_dir()?,
                    None,
                )
                .await?;
                let value = if brief {
                    agent_job_relay::client::brief_binding(value)
                } else {
                    value
                };
                println!("{}", serde_json::to_string_pretty(&value)?);
                return Ok(());
            }
            SessionCommand::Register {
                agent,
                session_id,
                instance_id,
                host_id,
                endpoint,
                caller_thread_id,
                experimental,
                lease_seconds,
                renew_on_delivery,
            } => Request::RegisterSession {
                registration: agent_job_relay::session::Registration {
                    agent_kind: agent,
                    session_id,
                    instance_id,
                    host_id,
                    adapter: if endpoint.is_some() {
                        agent_job_relay::session::Adapter::DesktopExperimental
                    } else {
                        agent_job_relay::session::Adapter::Inbox
                    },
                    endpoint,
                    caller_thread_id,
                    experimental,
                    lease_seconds,
                    renew_on_delivery,
                },
            },
            SessionCommand::List { after, limit } => Request::Sessions { after, limit },
            SessionCommand::Probe { session_key } => Request::ProbeSession { session_key },
            SessionCommand::Invalidate { session_key } => {
                Request::InvalidateSession { session_key }
            }
        },
        Commands::Inbox {
            session_key,
            after,
            limit,
        } => Request::Inbox {
            session_key,
            after,
            limit,
        },
        Commands::Delivery { command } => match command {
            DeliveryCommand::List {
                job_id,
                after,
                limit,
            } => Request::Deliveries {
                job_id,
                after,
                limit,
            },
            DeliveryCommand::Attempts {
                delivery_id,
                after,
                limit,
            } => Request::DeliveryAttempts {
                delivery_id,
                after,
                limit,
            },
            DeliveryCommand::Retry { delivery_id } => Request::RetryDelivery { delivery_id },
        },
        Commands::Target { command } => match command {
            TargetCommand::Add {
                job_id,
                session_key,
                replay,
            } => Request::AddWakeTarget {
                job_id,
                session_key,
                replay,
            },
            TargetCommand::Rebind {
                target_id,
                session_key,
            } => Request::RebindTarget {
                target_id,
                session_key,
            },
        },
        Commands::Setup {
            client,
            config: path,
            apply,
            ..
        } => {
            let path = path
                .map(Ok)
                .unwrap_or_else(|| agent_job_relay::integration::default_path(client))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&agent_job_relay::integration::configure(
                    &config, client, path, false, apply
                )?)?
            );
            return Ok(());
        }
        Commands::Integration {
            command:
                IntegrationCommand::Remove {
                    client,
                    config: path,
                    apply,
                    ..
                },
        } => {
            let path = path
                .map(Ok)
                .unwrap_or_else(|| agent_job_relay::integration::default_path(client))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&agent_job_relay::integration::configure(
                    &config, client, path, true, apply
                )?)?
            );
            return Ok(());
        }

        Commands::Mcp {
            shared_host,
            worker,
        } => {
            return agent_job_relay::mcp::serve_mode(config, shared_host, !worker).await;
        }
        Commands::Install { root, apply, .. } | Commands::Uninstall { root, apply, .. } => {
            let root = root
                .map(Ok)
                .unwrap_or_else(agent_job_relay::deployment::default_root)?;
            let result =
                agent_job_relay::deployment::change(&config, root, remove_install, apply).await?;
            println!("{}", serde_json::to_string_pretty(&result)?);
            return Ok(());
        }
        Commands::Request { json } => serde_json::from_str(&json)?,
        #[cfg(windows)]
        Commands::WindowsBridge { command } => {
            let result = match command {
                WindowsBridgeCommand::Prepare => {
                    agent_job_relay::platform::prepare_bridge(&config)?
                }
                WindowsBridgeCommand::Secure {
                    endpoint,
                    server_pid,
                } => agent_job_relay::platform::secure_bridge_pipe(&endpoint, server_pid)?,
            };
            println!("{}", serde_json::to_string(&result)?);
            return Ok(());
        }
        #[cfg(windows)]
        Commands::WindowsBootstrap {
            endpoint,
            parent_identity,
        } => {
            return agent_job_relay::platform::bootstrap(config, endpoint, parent_identity).await;
        }
        #[cfg(windows)]
        Commands::WindowsWorkload { job_id, job_name } => {
            return agent_job_relay::runner::windows_workload(config, job_id, job_name).await;
        }
        Commands::Daemon { command: None } => return agent_job_relay::daemon::serve(config).await,
        Commands::Daemon {
            command: Some(DaemonCommand::Start { .. }),
        } => {
            let result = agent_job_relay::client::start_daemon(&config).await?;
            println!("{}", serde_json::to_string(&result)?);
            return Ok(());
        }
        Commands::Daemon {
            command: Some(DaemonCommand::Stop { .. }),
        } => Request::Shutdown,
        Commands::Runner { job_id, nonce } => {
            return agent_job_relay::runner::run(config, job_id, nonce).await;
        }
        Commands::Start {
            title,
            background_server,
            shell,
            interpreter,
            cwd,
            timeout,
            queue_timeout,
            no_queue,
            session,
            wake,
            wait_goal,
            after,
            after_on,
            after_join,
            no_notify,
            idempotency_key,
            monitor,
            command,
        } => {
            let command = if let Some(script) = shell {
                CommandSpec::Shell {
                    interpreter,
                    script,
                }
            } else {
                CommandSpec::Exec {
                    program: command[0].clone(),
                    args: command[1..].to_vec(),
                }
            };
            let cwd = cwd.unwrap_or(std::env::current_dir()?);
            let cwd = if cwd.is_absolute() {
                cwd
            } else {
                std::env::current_dir()?.join(cwd)
            };
            let spec = StartSpec {
                title,
                background_server,
                after: after
                    .into_iter()
                    .map(|run| {
                        agent_job_relay::workflow::DepSpec::pinned_run(
                            run.job_id, run.run_id, after_on,
                        )
                    })
                    .collect(),
                after_join,
                notify_terminal: !no_notify,
                command,
                cwd,
                env: BTreeMap::new(),
                timeout_seconds: timeout,
                queue_timeout_seconds: if no_queue { Some(0) } else { queue_timeout },
                session,
                idempotency_key,
                monitor_rules: if monitor.no_output.is_some()
                    || monitor.elapsed.is_some()
                    || monitor.contains.is_some()
                    || monitor.progress.is_some()
                    || monitor.remote_alert.is_some()
                {
                    vec![rule_spec(monitor)?]
                } else {
                    anyhow::ensure!(
                        monitor.action == "alert"
                            && !monitor.notify_agent
                            && monitor.grace == 5
                            && monitor.stream == "both",
                        "monitor options require --no-output, --elapsed, --contains, --progress or --remote-alert"
                    );
                    vec![]
                },
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&if wait_goal {
                    agent_job_relay::client::start_waiting(&config, vec![spec], false).await?
                } else {
                    agent_job_relay::client::start(&config, spec, wake).await?
                })?
            );
            return Ok(());
        }
        Commands::Status { job_id } => Request::Status { job_id },
        Commands::StartBatch {
            file,
            wake,
            wait_goal,
            workflow,
            workflow_title,
            fail_fast,
        } => {
            use std::io::Read;
            let reader: Box<dyn Read> = if file == std::path::Path::new("-") {
                Box::new(std::io::stdin())
            } else {
                Box::new(std::fs::File::open(file)?)
            };
            let mut bytes = Vec::new();
            reader
                .take(agent_job_relay::batch::MAX_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            anyhow::ensure!(
                bytes.len() <= agent_job_relay::batch::MAX_BYTES,
                "batch input exceeds 128 KiB"
            );
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct BatchFile {
                specs: Vec<StartSpec>,
                #[serde(default)]
                workflow: Option<agent_job_relay::workflow::WorkflowSpec>,
            }
            let raw_val: serde_json::Value = serde_json::from_slice(&bytes).context(
                "batch input must be a JSON array or {\"specs\":[...],\"workflow\":{...}}",
            )?;
            let (specs, mut wf_spec): (
                Vec<StartSpec>,
                Option<agent_job_relay::workflow::WorkflowSpec>,
            ) = if raw_val.is_object() {
                let parsed: BatchFile = serde_json::from_value(raw_val).context(
                    "invalid batch object; expected {\"specs\":[...],\"workflow\":{...}}",
                )?;
                (parsed.specs, parsed.workflow)
            } else {
                (
                    serde_json::from_value(raw_val)
                        .context("batch input must be a JSON array of start specifications")?,
                    None,
                )
            };
            if workflow || workflow_title.is_some() || fail_fast {
                let wf = wf_spec.get_or_insert_with(Default::default);
                if let Some(title) = workflow_title {
                    wf.title = Some(title);
                }
                if fail_fast {
                    wf.fail_fast = true;
                }
            }
            let result = if wait_goal {
                agent_job_relay::client::start_waiting_workflow(&config, specs, wf_spec).await?
            } else {
                agent_job_relay::client::start_batch_workflow(&config, specs, wake, wf_spec).await?
            };
            println!("{}", serde_json::to_string_pretty(&result)?);
            return Ok(());
        }
        Commands::Budgets {
            scope,
            parallel,
            waiting,
            reset,
        } => {
            use agent_job_relay::budgets::{Edit, Limits};
            let current =
                agent_job_relay::client::call(&config, Request::Budgets { edit: None }).await?;
            let mut changes = BTreeMap::new();
            if let Some(scope) = scope {
                let mut group = &current["groups"][&scope];
                if group.is_null()
                    && let Some(id) = scope.strip_prefix("remote:")
                {
                    agent_job_relay::core::validate_id(id)?;
                    group = &current["groups"]["remote_default"];
                }
                anyhow::ensure!(!group.is_null(), "unknown budget scope");
                if !reset && parallel.is_none() && waiting.is_none() {
                    println!("{}", serde_json::to_string_pretty(group)?);
                    return Ok(());
                }
                changes.insert(
                    scope,
                    (!reset).then_some(Limits {
                        parallel: parallel.unwrap_or(
                            group["parallel"]
                                .as_u64()
                                .context("missing parallel limit")?
                                as u32,
                        ),
                        waiting: waiting.unwrap_or(
                            group["waiting"].as_u64().context("missing waiting limit")? as u32,
                        ),
                    }),
                );
            } else if !reset {
                println!("{}", serde_json::to_string_pretty(&current)?);
                return Ok(());
            }
            Request::Budgets {
                edit: Some(Edit {
                    expected_revision: current["revision"]
                        .as_i64()
                        .context("missing budget revision")?,
                    reset_all: reset && changes.is_empty(),
                    changes,
                }),
            }
        }
        Commands::Search {
            current_chat,
            session,
            text,
            status,
            task_type,
            cwd,
            created_after,
            created_before,
            before,
            limit,
        } => {
            let value = agent_job_relay::search::client(
                &config,
                Request::Search {
                    query: agent_job_relay::search::TaskQuery {
                        origin: current_chat
                            .then(agent_job_relay::client::desktop_history_origin)
                            .transpose()?,
                        session_key: session.session_key,
                        same_chat: session.same_chat,
                        text,
                        status,
                        task_type,
                        cwd,
                        created_after,
                        created_before,
                        ..Default::default()
                    },
                    before,
                    limit,
                },
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(&value)?);
            return Ok(());
        }
        Commands::SearchLogs {
            job_id,
            text,
            stream,
            cursor,
            end,
            limit,
        } => {
            let value = agent_job_relay::search::client(
                &config,
                Request::SearchLogs {
                    job_id,
                    text,
                    stream,
                    cursor,
                    end,
                    limit,
                },
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(&value)?);
            return Ok(());
        }
        Commands::List {
            after,
            limit,
            session,
        } => Request::List {
            after,
            limit,
            session_key: session.session_key,
            same_chat: session.same_chat,
        },
        Commands::Logs {
            follow: false,
            job_id,
            stream,
            cursor,
            limit,
            tail,
            ..
        } => Request::Logs {
            job_id,
            stream,
            cursor,
            limit,
            tail,
        },
        Commands::Events {
            job_id,
            after,
            limit,
        } => Request::Events {
            job_id,
            after,
            limit,
        },
        Commands::Wait {
            job_id,
            after,
            seconds,
        } => Request::Wait {
            job_id,
            after,
            seconds,
        },
        Commands::StopBatch {
            runs,
            grace,
            no_notify,
        } => Request::StopBatch {
            runs,
            grace_seconds: grace,
            notify: !no_notify,
        },
        Commands::Stop {
            job_id,
            workflow,
            grace,
            wait,
            no_notify,
        } => {
            if let Some(workflow_id) = workflow {
                Request::StopWorkflow {
                    workflow_id,
                    grace_seconds: grace,
                    notify: !no_notify,
                }
            } else {
                Request::Stop {
                    job_id: job_id.context("job_id or --workflow is required")?,
                    grace_seconds: grace,
                    wait_seconds: wait,
                    notify: !no_notify,
                }
            }
        }
        Commands::Monitor { command } => {
            use agent_job_relay::monitor::Mutation;
            let (job_id, mutation) = match command {
                MonitorCommand::List { job_id } => (job_id, None),
                MonitorCommand::Add { job_id, rule } => (
                    job_id,
                    Some(Mutation::Add {
                        rule: rule_spec(rule)?,
                    }),
                ),
                MonitorCommand::Update {
                    job_id,
                    rule_id,
                    revision,
                    rule,
                } => (
                    job_id,
                    Some(Mutation::Update {
                        rule_id,
                        expected_revision: revision,
                        rule: rule_spec(rule)?,
                    }),
                ),
                MonitorCommand::Enable {
                    job_id,
                    rule_id,
                    revision,
                } => (
                    job_id,
                    Some(Mutation::Enable {
                        rule_id,
                        expected_revision: revision,
                        enabled: true,
                    }),
                ),
                MonitorCommand::Disable {
                    job_id,
                    rule_id,
                    revision,
                } => (
                    job_id,
                    Some(Mutation::Enable {
                        rule_id,
                        expected_revision: revision,
                        enabled: false,
                    }),
                ),
                MonitorCommand::Remove {
                    job_id,
                    rule_id,
                    revision,
                } => (
                    job_id,
                    Some(Mutation::Remove {
                        rule_id,
                        expected_revision: revision,
                    }),
                ),
            };
            Request::Monitor { job_id, mutation }
        }
        Commands::Inspect {
            job_id,
            workflow,
            watch,
            json,
            compact,
            include_output,
            before,
            limit,
        } => {
            loop {
                let value = if let Some(workflow_id) = workflow.clone() {
                    agent_job_relay::monitor::inspect_workflow_client(&config, workflow_id).await?
                } else {
                    agent_job_relay::monitor::inspect_client(&config, job_id.clone(), before, limit)
                        .await?
                };
                let value = if compact {
                    agent_job_relay::output::compact_inspect(value, include_output.then_some(true))
                } else {
                    value
                };
                if json {
                    println!("{}", serde_json::to_string(&value)?);
                } else {
                    use std::io::IsTerminal;
                    if watch && std::io::stdout().is_terminal() {
                        print!("\x1b[2J\x1b[H");
                    }
                    println!("{}", agent_job_relay::monitor::human(&value));
                }
                if !watch {
                    break;
                }
                tokio::select! {_=tokio::signal::ctrl_c()=>break,_=tokio::time::sleep(std::time::Duration::from_secs(1))=>{}}
            }
            return Ok(());
        }
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&agent_job_relay::client::call(&config, req).await?)?
    );
    Ok(())
}

fn rule_spec(args: RuleArgs) -> Result<agent_job_relay::monitor::RuleSpec> {
    use agent_job_relay::monitor::*;
    if let Some(raw) = args.remote_alert {
        anyhow::ensure!(
            args.no_output.is_none()
                && args.elapsed.is_none()
                && args.contains.is_none()
                && args.progress.is_none(),
            "provide exactly one monitor condition"
        );
        let mut value: serde_json::Value =
            serde_json::from_str(&raw).context("--remote-alert requires a JSON object")?;
        anyhow::ensure!(
            value.is_object() && value.get("kind").is_none(),
            "--remote-alert takes rule_id and cooldown_seconds; omit kind"
        );
        value["kind"] = serde_json::json!("remote_alert");
        let rule = RuleSpec {
            condition: serde_json::from_value(value)?,
            action: match args.action.as_str() {
                "alert" => Action::Alert,
                "stop" => Action::Stop,
                _ => anyhow::bail!("action must be alert or stop"),
            },
            notify_agent: args.notify_agent,
            grace_seconds: args.grace,
        };
        rule.validate()?;
        return Ok(rule);
    }
    let condition = match (args.no_output, args.elapsed, args.contains, args.progress) {
        (None, None, None, Some(raw)) => {
            let mut value: serde_json::Value =
                serde_json::from_str(&raw).context("--progress requires a JSON object")?;
            anyhow::ensure!(
                value.is_object() && value.get("kind").is_none(),
                "--progress takes source, trigger and cooldown_seconds; omit kind"
            );
            value["kind"] = serde_json::json!("progress");
            serde_json::from_value(value)?
        }
        (Some(seconds), None, None, None) => Condition::NoOutput { seconds },
        (None, Some(seconds), None, None) => Condition::Elapsed { seconds },
        (None, None, Some(text), None) => Condition::Contains {
            text,
            stream: match args.stream.as_str() {
                "stdout" => Stream::Stdout,
                "stderr" => Stream::Stderr,
                "both" => Stream::Both,
                _ => anyhow::bail!("stream must be stdout, stderr or both"),
            },
        },
        _ => {
            anyhow::bail!("provide exactly one of --no-output, --elapsed, --contains or --progress")
        }
    };
    let rule = RuleSpec {
        condition,
        action: match args.action.as_str() {
            "alert" => Action::Alert,
            "stop" => Action::Stop,
            _ => anyhow::bail!("action must be alert or stop"),
        },
        notify_agent: args.notify_agent,
        grace_seconds: args.grace,
    };
    rule.validate()?;
    Ok(rule)
}
