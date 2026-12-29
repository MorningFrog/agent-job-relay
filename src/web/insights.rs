//! Authenticated loopback HTTP handler for Workflow Insights & Proposal Ledger.
use super::*;
use crate::insights::api::{self, Operation};

pub(super) async fn pick_directory(State(mut state): State<Web>) -> Response {
    static DIALOG: Mutex<()> = Mutex::const_new(());
    let Ok(_guard) = DIALOG.try_lock() else {
        return error(StatusCode::CONFLICT, "Folder picker already open");
    };
    tokio::select! {
        _ = state.stopped.changed() => error(StatusCode::SERVICE_UNAVAILABLE, "Shutting down"),
        result = crate::platform::pick_directory() => match result {
            Ok(path) => Json(json!({ "path": path })).into_response(),
            Err(_) => error(StatusCode::SERVICE_UNAVAILABLE, "Folder picker unavailable"),
        }
    }
}

pub(super) async fn handle(State(state): State<Web>, Json(op): Json<Operation>) -> Response {
    match api::handle(&state.store, op).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::BAD_REQUEST, &format!("{e:#}")),
    }
}
