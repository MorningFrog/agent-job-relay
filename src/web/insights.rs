//! Authenticated loopback HTTP handler for Doc and skill improvements.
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
    // The CLI retains its explicit batch and unpreviewed operations. A stale
    // Web form must never turn a missing selection into a batch or skip review.
    let permitted = match &op {
        Operation::Scan {
            thread_id,
            distill_target,
        } => thread_id.as_ref().is_some_and(|s| !s.trim().is_empty()) && distill_target.is_none(),
        Operation::DistillDigest { .. }
        | Operation::SetProposalStatus { review: None, .. }
        | Operation::EditProposal { review: None, .. }
        | Operation::Dispatch { .. }
        | Operation::MergeWorktree { .. }
        | Operation::RemoveTarget {
            updated_at: None, ..
        }
        | Operation::SetTargetEnabled {
            updated_at: None, ..
        }
        | Operation::DeletePolicy {
            updated_at: None, ..
        }
        | Operation::SavePolicy { .. }
        | Operation::SetPolicyEnabled { .. } => false,
        _ => true,
    };
    if !permitted {
        return error(
            StatusCode::FORBIDDEN,
            "Reload the panel to review this action",
        );
    }
    // The browser offers an Add button, never an implicit conversion or
    // reactivation of a registered folder reached via another spelling.
    let result = match op {
        Operation::AddTarget { target } => api::add_target(&state.store, target, false).await,
        _ => api::handle(&state.store, op).await,
    };
    match result {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::BAD_REQUEST, &format!("{e:#}")),
    }
}
