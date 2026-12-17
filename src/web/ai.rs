//! The UI may select discovered tools, never supply an executable or impersonate a host.
use super::*;
use crate::ai::{self, Settings, Task};
use serde_json::Value;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Operation {
    List,
    Transcript {
        job_id: String,
        run_id: String,
    },
    Models {
        tool: String,
        instance: String,
        refresh: bool,
    },
    Settings {
        tool: String,
        settings: Settings,
    },
    Delegate {
        task: Box<Task>,
        cwd: std::path::PathBuf,
        key: String,
        seconds: u64,
    },
}

async fn perform(state: &Web, op: Operation) -> Result<Value> {
    let store = &state.store;
    let config = &store.config;
    match op {
        Operation::List => {
            ai::discover_web(config, Default::default(), false, state.catalog.clone()).await
        }
        Operation::Transcript { job_id, run_id } => {
            ai::transcript(store, job_id, Some(run_id), false, None).await
        }
        Operation::Models {
            tool,
            instance,
            refresh,
        } => {
            ai::discover_web(
                config,
                ai::Query {
                    tool: Some(tool),
                    instance: Some(instance),
                    refresh,
                    ..Default::default()
                },
                true,
                state.catalog.clone(),
            )
            .await
        }
        Operation::Settings { tool, settings } => {
            if let Some(path) = &settings.path {
                let rows = ai::discover(
                    config,
                    ai::Query {
                        tool: Some(tool.clone()),
                        ..Default::default()
                    },
                    false,
                )
                .await?;
                anyhow::ensure!(
                    rows["tools"]
                        .as_array()
                        .is_some_and(|list| list.iter().any(|r| r["path"] == json!(path))),
                    "select a discovered installation"
                );
            }
            Ok(json!(ai::configure(config, &tool, settings)?))
        }
        Operation::Delegate {
            task,
            cwd,
            key,
            seconds,
        } => {
            let spec = task.spec(cwd, key, seconds);
            let job = store.start(spec).await?;
            Ok(json!({"job_id":job.job_id,"run_id":job.run_id}))
        }
    }
}
pub(super) async fn handle(State(state): State<Web>, Json(op): Json<Operation>) -> Response {
    match perform(&state, op).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::BAD_REQUEST, &format!("{e:#}")),
    }
}
