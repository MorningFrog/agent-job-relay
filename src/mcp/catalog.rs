//! Advertise the arguments each MCP entry point actually accepts.
use super::{AiSubmission, Binding, Request};
use rmcp::{model::Tool, schemars};
use serde_json::{Value, json};

// Only ship definitions reachable from this tool. Copying the complete Request
// catalog into every schema grows discovery beyond existing host frame limits.
fn prune_definitions(schema: &mut Value) {
    use std::collections::BTreeSet;
    fn references(value: &Value, pending: &mut Vec<String>) {
        match value {
            Value::Object(object) => {
                if let Some(name) = object
                    .get("$ref")
                    .and_then(Value::as_str)
                    .and_then(|s| s.strip_prefix("#/$defs/"))
                {
                    pending.push(name.into());
                }
                for value in object.values() {
                    references(value, pending);
                }
            }
            Value::Array(values) => {
                for value in values {
                    references(value, pending);
                }
            }
            _ => {}
        }
    }
    let Some(defs) = schema.as_object_mut().unwrap().remove("$defs") else {
        return;
    };
    let mut pending = Vec::new();
    references(schema, &mut pending);
    let mut visited = BTreeSet::new();
    let mut selected = serde_json::Map::new();
    while let Some(name) = pending.pop() {
        if visited.insert(name.clone())
            && let Some(value) = defs.get(&name)
        {
            references(value, &mut pending);
            selected.insert(name, value.clone());
        }
    }
    if !selected.is_empty() {
        schema["$defs"] = Value::Object(selected);
    }
}

fn schema<T: schemars::JsonSchema>() -> Value {
    let mut value = serde_json::to_value(schemars::schema_for!(T)).unwrap();
    value.as_object_mut().unwrap().remove("$schema");
    value
}

// Only the outer spec inherits the chat's cwd and batch key requirement.
// A nested launch has a remote directory and the origin supplies its own key.
fn submission(input: &mut Value, batch: bool, shared: bool) {
    let defs = &mut input["$defs"];
    let mut remote = defs["StartSpec"].clone();
    remote["properties"]["cwd"]["description"] = json!("Absolute directory on the remote host.");
    for name in ["session", "idempotency_key"] {
        remote["properties"][name] =
            json!({"type":"null","description":"Omit. Managed by the origin."});
    }
    for name in ["after", "notify_terminal"] {
        remote["properties"][name] = json!({"type":"null","description":"Omit. Put chaining and terminal notification settings on the outer job spec."});
    }
    let mut command = defs["CommandSpec"].clone();
    command["oneOf"].as_array_mut().unwrap().retain(|variant| {
        matches!(
            variant["properties"]["kind"]["const"].as_str(),
            Some("exec" | "shell")
        )
    });
    remote["properties"]["command"] = command;
    let launch = defs["Intent"]["oneOf"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|variant| variant["properties"]["kind"]["const"] == "launch")
        .unwrap();
    launch["properties"]["spec"] = remote;

    let spec = &mut defs["StartSpec"];
    let required = spec["required"].as_array_mut().unwrap();
    required.retain(|name| name != "cwd");
    if batch {
        required.push(json!("idempotency_key"));
        spec["properties"]["idempotency_key"]["type"] = json!("string");
    } else if let Some(after) = defs.get_mut("AfterSpec").and_then(Value::as_object_mut) {
        if let Some(props) = after.get_mut("properties").and_then(Value::as_object_mut) {
            props.remove("key");
        }
        after.insert("required".into(), json!(["job_id", "run_id"]));
    }
    let unbound = if batch {
        json!({"specs":{"items":{"required":["cwd"]}}})
    } else {
        json!({"spec":{"required":["cwd"]}})
    };
    input["anyOf"] = json!([{"required":["binding"]},{"properties":unbound}]);
    input["properties"]["binding"] = schema::<Binding>();
    input["properties"]["wake_me"] = if shared {
        json!({"type":"boolean","default":false,"const":false,"description":"Omit in shared mode. Use binding for chat delivery."})
    } else {
        json!({"type":"boolean","default":false,"description":"Bind the dedicated MCP process's inherited Desktop context."})
    };
}

fn ai_submission(follow_up: bool, shared: bool) -> Value {
    let mut input = schema::<AiSubmission>();
    input["properties"]["binding"] = json!({"$ref":"#/$defs/Binding"});
    if shared {
        input["required"]
            .as_array_mut()
            .unwrap()
            .push(json!("binding"));
    } else {
        input["anyOf"] = json!([{"required":["binding"]},{"required":["cwd"],"properties":{"cwd":{"type":"string"}}}]);
    }
    let task = &mut input["$defs"]["Task"];
    task["required"]
        .as_array_mut()
        .unwrap()
        .push(json!(if follow_up { "previous_job" } else { "target" }));
    let props = task["properties"].as_object_mut().unwrap();
    if follow_up {
        props["previous_job"]["type"] = json!("string");
        for name in ["target", "preference", "alternatives"] {
            props.remove(name);
        }
    } else {
        props.remove("previous_job");
        props
            .get_mut("target")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("default");
    }
    if let Some(after) = input["$defs"]
        .get_mut("AfterSpec")
        .and_then(Value::as_object_mut)
    {
        if let Some(props) = after.get_mut("properties").and_then(Value::as_object_mut) {
            props.remove("key");
        }
        after.insert("required".into(), json!(["job_id", "run_id"]));
    }
    prune_definitions(&mut input);
    input
}

fn description(op: &str) -> &'static str {
    match op {
        "start" => {
            "Submit a job with the actual caller binding. Set spec.background_server=true for local servers, spec.after to chain after an exact run, or spec.notify_terminal=false on upstream steps. Follow the receipt."
        }
        "start_batch" => {
            "Submit 1–16 jobs with one caller binding and distinct keys. Use spec.after.key to chain items (including nested chains) within the batch, or spec.after.{job_id,run_id} for existing runs. Check each result. After a lost receipt retry unchanged inputs."
        }
        "inspect" => {
            "Summarize status, exit code, chain, progress and delivery (omits raw output on completed/active/skipped jobs unless include_output=true; includes a compact tail on failures). Prefer job_status when only exit status is needed."
        }
        "goal_consent" => {
            "Ask once about pausing the original Goal. Record only the actual user answer with decision and expected_revision."
        }
        "goal_wait" => {
            "Inspect the original Goal wait. Confirm only after native pause succeeds. Confirmation and cancellation require expected_revision."
        }
        "stop" => {
            "Stop a controlled run or end read-only observation while the external job continues. Set notify=false to stop without messaging bound sessions."
        }
        "stop_batch" => {
            "Request stops for 1–100 explicitly selected Job/Run pairs from job_search. A stale pair rejects all. Read-only targets keep running. Set notify=false to stop without messaging bound sessions."
        }
        "status" => {
            "Read status, exit code, chain state and detail with zero log output. Prefer this over job_inspect or job_logs when exit status suffices."
        }
        "list" => {
            "List jobs oldest first. For this chat pass session_key and same_chat=true. For filtered pages pass next_cursor as after while has_more, even on empty pages."
        }
        "wait" => {
            "Wait up to 30 seconds for events, or set follow_run_id for live progress until completion. Yield for background notifications."
        }
        "logs" => {
            "Read bounded stdout/stderr bytes on demand (default 4 KiB). Set tail=true to read the end of the log instead of starting from cursor=0. Avoid reading logs when exit status suffices."
        }
        "events" => "Read lifecycle and monitor evidence after an event cursor.",
        "search" => {
            "Review jobs newest first. For this chat’s unfinished work set query.session_key, same_chat=true and status=active inside query. Filter by task_type, text, cwd or time. Pass next_cursor as before while has_more."
        }
        "search_logs" => {
            "Find literal text in retained logs with 64-byte context. Prefer this over paging job_logs when looking for errors or specific values."
        }
        "monitor" => {
            "Read or edit durable runner rules. Pass mutation.expected_revision when editing an existing rule. Adding a rule needs no revision."
        }
        "doctor" => {
            "Check runtime health and bounded_queue for parallel slots, queue limits and availability by task type and remote target."
        }
        "register_session" => "Register or refresh an explicit agent session and host instance.",
        "sessions" => {
            "List registrations and leases. Use job_list with session_key for submitted jobs."
        }
        "probe_session" => "Check reachability of one recorded session endpoint.",
        "invalidate_session" => "Invalidate one registration and stop further delivery to it.",
        "inbox" => "Read inbox notifications. Use job_list for submitted jobs.",
        "add_wake_target" => {
            "Attach an exact registered session to a job, with optional replay of eligible events."
        }
        "rebind_target" => {
            "Explicitly move a notification target to a registered session. For same-chat recovery use job_recover_session."
        }
        "recover_session" => {
            "Preview or apply same-chat notification recovery with a fresh binding. Preserves unresolved delivery IDs and expiry."
        }
        "deliveries" => {
            "List notification states, separately from job outcomes and Agent execution."
        }
        "delivery_attempts" => "Read the attempt history for one delivery.",
        "retry_delivery" => {
            "Explicitly retry one retrying or dead-letter delivery after diagnosing the cause."
        }
        "codex_sessions" => {
            "List discovered Codex sessions with state, mode, per-session auto-resume policy and resume status. Filter by state, source, workspace or mode."
        }
        "codex_session" => {
            "Read one Codex session's state basis, last turn, quota snapshot, resume plan and recent attempts."
        }
        "codex_session_policy" => {
            "Enable or disable auto-resume for one Codex session. Disabling revokes waiting resume tasks but never interrupts a started turn."
        }
        "codex_sessions_bulk_policy" => {
            "Enable or disable auto-resume for up to 64 Codex sessions at once."
        }
        "codex_session_settings" => {
            "Read or update the global default auto-resume policy and per-account resume concurrency. Default changes only affect newly created sessions."
        }
        "codex_session_refresh" => {
            "Request an immediate Codex session and quota rescan by the daemon worker."
        }
        "codex_resume_cancel" => {
            "Cancel one waiting auto-resume task without changing the session's policy."
        }
        "codex_resume_retry" => {
            "Explicitly requeue one attention-state resume task after diagnosing its recorded reason."
        }
        _ => unreachable!("missing MCP description for {op}"),
    }
}

fn job_tool(variant: &Value, definitions: &Value, shared: bool) -> Option<Tool> {
    let op = variant["properties"]["op"]["const"]
        .as_str()
        .expect("op tag");
    if matches!(
        op,
        "shutdown"
            | "recover_goal_pause"
            | "reconcile_goal_delivery"
            | "ui_info"
            | "prepare_goal_wait"
            | "prepare_goal_consent"
            | "start_goal"
            | "start_goal_batch"
            | "insights"
    ) {
        return None;
    }
    let mut input = variant.clone();
    input.as_object_mut().unwrap().remove("description");
    input["properties"].as_object_mut().unwrap().remove("op");
    input["required"]
        .as_array_mut()
        .unwrap()
        .retain(|name| name != "op");
    input["$defs"] = definitions.clone();
    input["properties"]["full"] =
        json!({"type":"boolean","default":false,"description":"Return full records."});
    match op {
        "start" | "start_batch" => submission(&mut input, op == "start_batch", shared),
        "inspect" => {
            input["properties"]["include_output"] = json!({"type":"boolean","description":"Opt in (true) or out (false) of bounded stdout/stderr excerpts. Default omits raw text on completed/active/skipped runs and keeps a compact tail on failures."});
        }
        "recover_session" => {
            let mut binding = schema::<Binding>();
            binding["properties"]
                .as_object_mut()
                .unwrap()
                .remove("goal_wait_id");
            input["properties"]["binding"] = binding;
            input["required"]
                .as_array_mut()
                .unwrap()
                .retain(|v| v != "session_key");
            input["anyOf"] = json!([{"required":["binding"]},{"required":["session_key"]}]);
        }
        "wait" => {
            input["properties"]["follow_run_id"] = json!({"type":"string","description":"Pass only job_id and follow_run_id for negotiated MCP Tasks. Cancellation ends observation only. Preserve Goal handoffs."});
            input["if"] = json!({"required":["follow_run_id"]});
            input["then"] = json!({"maxProperties":2});
        }
        _ => {}
    }
    prune_definitions(&mut input);
    Some(Tool::new(
        format!("job_{op}"),
        description(op),
        input.as_object().unwrap().clone(),
    ))
}

pub fn tools() -> Vec<Tool> {
    for_host(false)
}

pub(super) fn for_host(shared: bool) -> Vec<Tool> {
    let full = schema::<Request>();
    let mut tools = full["oneOf"]
        .as_array()
        .expect("tagged request schema")
        .iter()
        .filter_map(|variant| job_tool(variant, &full["$defs"], shared))
        .collect::<Vec<_>>();
    let connect = if shared {
        "Unavailable in shared mode. Run connect in the originating chat terminal and follow its receipt."
    } else {
        "Bind the inherited Desktop context of a dedicated per-session MCP server."
    };
    tools.push(Tool::new("job_connect_session",connect,json!({"type":"object","properties":{"full":{"type":"boolean","default":false}},"additionalProperties":false}).as_object().unwrap().clone()));
    for (name, desc, follow_up) in [
        (
            "ai_delegate",
            "Delegate user-requested work to Gemini (agy), Codex or Claude Code. Resolve task.target with ai_models. Require user authorization and a stable key.",
            false,
        ),
        (
            "ai_continue",
            "Continue a completed AI job using task.previous_job, the original caller, directory, mode and permission, and a fresh key.",
            true,
        ),
    ] {
        tools.push(Tool::new(
            name,
            desc,
            ai_submission(follow_up, shared)
                .as_object()
                .unwrap()
                .clone(),
        ));
    }
    let transcript = schema::<crate::ai::TranscriptQuery>();
    tools.push(Tool::new("ai_transcript","Read a delegated job's final answer, including after a failed Git audit. Pass next_cursor as cursor for more. Use include_input for the submitted task.",transcript.as_object().unwrap().clone()));
    let query = schema::<crate::ai::Query>();
    for (name, desc) in [
        (
            "ai_tools",
            "List AI tools, default models, effort, permissions and cached diagnostics.",
        ),
        (
            "ai_models",
            "Resolve a requested model and effort, including Gemini (tool=agy), before delegating. Listing does not prove account entitlement.",
        ),
    ] {
        tools.push(Tool::new(name, desc, query.as_object().unwrap().clone()));
    }
    let proposal_q = schema::<crate::insights::store::ProposalFilter>();
    tools.push(Tool::new(
        "insights_proposals",
        "Read-only query of suggested doc and skill improvements with evidence and review status.",
        proposal_q.as_object().unwrap().clone(),
    ));
    let digest_q = schema::<crate::insights::api::DigestQuery>();
    tools.push(Tool::new(
        "insights_digests",
        "Read-only query of local Codex session summaries and their AI analysis status.",
        digest_q.as_object().unwrap().clone(),
    ));
    let policy_q = schema::<crate::insights::api::PolicyQuery>();
    tools.push(Tool::new(
        "insights_policies",
        "Read-only query of automatic analysis rules for doc and skill improvements.",
        policy_q.as_object().unwrap().clone(),
    ));
    tools
}
