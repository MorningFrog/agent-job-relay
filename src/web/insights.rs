//! Authenticated loopback HTTP handler for Workflow Insights & Proposal Ledger.
use super::*;
use crate::insights::api::{self, Operation};

pub(super) async fn handle(State(state): State<Web>, Json(op): Json<Operation>) -> Response {
    match api::handle(&state.store, op).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => error(StatusCode::BAD_REQUEST, &format!("{e:#}")),
    }
}
