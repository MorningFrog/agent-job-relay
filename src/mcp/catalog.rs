//! Advertise the arguments each MCP entry point actually accepts, with compact
//! JSON Schemas so `tools/list` stays lean on every Agent turn.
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

/// Strip noisy schemars artifacts (`format`, trivial defaults, nullable wrappers
/// on optional fields, and verbose nested doc comments) while preserving valid
/// JSON Schema structure, constraints and top-level descriptions.
fn inline_enum_defs(schema: &mut Value) {
    let Some(defs) = schema.get("$defs").and_then(Value::as_object) else {
        return;
    };
    let inlinable: std::collections::HashMap<String, Value> = defs
        .iter()
        .filter(|(_, v)| {
            v.as_object()
                .is_some_and(|m| m.len() == 1 && m.contains_key("enum"))
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if inlinable.is_empty() {
        return;
    }
    fn replace(value: &mut Value, map: &std::collections::HashMap<String, Value>) {
        if let Some(obj) = value.as_object_mut() {
            if let Some(name) = obj
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|s| s.strip_prefix("#/$defs/"))
                && let Some(enum_val) = map.get(name)
            {
                obj.remove("$ref");
                for (k, v) in enum_val.as_object().unwrap() {
                    obj.entry(k.clone()).or_insert_with(|| v.clone());
                }
                return;
            }
            for v in obj.values_mut() {
                replace(v, map);
            }
        } else if let Some(arr) = value.as_array_mut() {
            for item in arr {
                replace(item, map);
            }
        }
    }
    replace(schema, &inlinable);
    if let Some(defs) = schema.get_mut("$defs").and_then(Value::as_object_mut) {
        for key in inlinable.keys() {
            defs.remove(key);
        }
        if defs.is_empty() {
            schema.as_object_mut().unwrap().remove("$defs");
        }
    }
}

fn compact_schema(value: &mut Value, in_defs: bool) {
    let Some(obj) = value.as_object_mut() else {
        if let Some(arr) = value.as_array_mut() {
            for item in arr {
                compact_schema(item, in_defs);
            }
        }
        return;
    };
    obj.remove("format");
    obj.remove("title");
    if in_defs {
        obj.remove("description");
        obj.remove("additionalProperties");
    }
    if (obj.contains_key("const") || obj.contains_key("enum"))
        && obj.get("type") == Some(&json!("string"))
    {
        obj.remove("type");
    }
    // Drop trivial defaults (keep meaningful non-zero numbers & explicit bools like wake_me/full).
    let drop_default = match obj.get("default") {
        Some(Value::Null) => true,
        Some(Value::String(s)) if s.is_empty() => true,
        Some(Value::Array(a)) if a.is_empty() => true,
        Some(Value::Object(m)) if m.is_empty() => true,
        Some(Value::Number(n)) if n.as_u64() == Some(0) || n.as_i64() == Some(0) => true,
        _ => false,
    };
    if drop_default {
        obj.remove("default");
    }
    // Simplify `type: [T, "null"]` -> `type: T` (optional keys are simply omitted).
    if let Some(Value::Array(types)) = obj.get("type")
        && types.len() == 2
        && types.iter().any(|t| t == "null")
        && let Some(non_null) = types.iter().find(|t| *t != "null").cloned()
    {
        obj.insert("type".into(), non_null);
    }
    // Collapse `anyOf: [X, {"type": "null"}]` -> X.
    if let Some(Value::Array(branches)) = obj.get("anyOf")
        && branches.len() == 2
        && branches.iter().any(|b| {
            b.as_object()
                .is_some_and(|m| m.len() == 1 && m.get("type") == Some(&json!("null")))
        })
        && let Some(inner) = branches
            .iter()
            .find(|b| {
                !b.as_object()
                    .is_some_and(|m| m.len() == 1 && m.get("type") == Some(&json!("null")))
            })
            .and_then(Value::as_object)
            .cloned()
    {
        obj.remove("anyOf");
        for (k, v) in inner {
            obj.entry(k).or_insert(v);
        }
    }
    for (k, v) in obj.iter_mut() {
        compact_schema(v, in_defs || k == "$defs");
    }
}

fn schema<T: schemars::JsonSchema>() -> Value {
    let mut value = serde_json::to_value(schemars::schema_for!(T)).unwrap();
    value.as_object_mut().unwrap().remove("$schema");
    value
}

// Only the outer spec inherits the chat's cwd and batch key requirement.
// A nested remote launch has a remote cwd and only accepts exec/shell commands.
fn submission(input: &mut Value, batch: bool, shared: bool) {
    let defs = &mut input["$defs"];
    let mut remote_cmd = defs["CommandSpec"].clone();
    remote_cmd["oneOf"]
        .as_array_mut()
        .unwrap()
        .retain(|variant| {
            matches!(
                variant["properties"]["kind"]["const"].as_str(),
                Some("exec" | "shell")
            )
        });
    let mut remote_props = serde_json::Map::new();
    for keep in ["cwd", "env", "timeout_seconds", "monitor_rules", "title"] {
        if let Some(prop) = defs["StartSpec"]["properties"].get(keep) {
            remote_props.insert(keep.into(), prop.clone());
        }
    }
    remote_props.insert("command".into(), remote_cmd);
    let remote = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["command", "cwd"],
        "properties": remote_props,
    });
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
    } else if let Some(dep) = defs.get_mut("DepSpec").and_then(Value::as_object_mut) {
        if let Some(props) = dep.get_mut("properties").and_then(Value::as_object_mut) {
            props.remove("key");
        }
        dep.insert("required".into(), json!(["job_id", "run_id"]));
    }
    let unbound = if batch {
        json!({"specs":{"items":{"required":["cwd"]}}})
    } else {
        json!({"spec":{"required":["cwd"]}})
    };
    input["anyOf"] = json!([{"required":["binding"]},{"properties":unbound}]);
    input["properties"]["binding"] = schema::<Binding>();
    input["properties"]["wake_me"] = if shared {
        json!({"type":"boolean","default":false,"const":false,"description":"Omit in shared mode; pass binding."})
    } else {
        json!({"type":"boolean","default":false,"description":"Bind inherited Desktop context."})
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
    if let Some(dep) = input["$defs"]
        .get_mut("DepSpec")
        .and_then(Value::as_object_mut)
    {
        if let Some(props) = dep.get_mut("properties").and_then(Value::as_object_mut) {
            props.remove("key");
        }
        dep.insert("required".into(), json!(["job_id", "run_id"]));
    }
    prune_definitions(&mut input);
    compact_schema(&mut input, false);
    inline_enum_defs(&mut input);
    input
}

fn description(op: &str) -> &'static str {
    match op {
        "start" => {
            "Submit a job with caller binding. Set background_server, after (1-16 pinned deps), after_join (all|any), or notify_terminal=false."
        }
        "start_batch" => {
            "Submit 1-16 jobs with distinct keys. Use after[].key for DAGs (fan-out/fan-in) and workflow:{title?,fail_fast?,notify?} for atomic single-wake workflows."
        }
        "inspect" => {
            "Inspect one job (job_id), an entire workflow (workflow_id), or overview. Omits raw output on completed/active/skipped runs unless include_output=true."
        }
        "goal_consent" => {
            "Ask once about pausing the original Goal. Record only the actual user answer with decision and expected_revision."
        }
        "goal_wait" => {
            "Inspect, confirm native pause, or cancel the original Goal wait (requires expected_revision)."
        }
        "stop" => {
            "Stop one job (job_id) or an entire workflow (workflow_id). Set notify=false to silence bound sessions."
        }
        "stop_batch" => {
            "Stop 1-100 exact Job/Run pairs atomically. Set notify=false to silence bound sessions."
        }
        "status" => {
            "Read status, exit code, deps and detail with zero logs. Prefer this over job_inspect when exit status suffices."
        }
        "list" => "List jobs oldest first (optional session_key + same_chat=true, cursor after).",
        "wait" => {
            "Wait up to 30s for events, or pass only job_id + follow_run_id for MCP Task progress."
        }
        "logs" => {
            "Read bounded stdout/stderr on demand (default 4 KiB). Use tail=true for recent bytes; skip when exit status suffices."
        }
        "events" => "Read durable lifecycle and monitor events after cursor.",
        "search" => {
            "Search jobs newest first by session_key/same_chat, status, task_type, text, cwd or time."
        }
        "search_logs" => {
            "Literal search over retained logs with 64-byte context. Prefer over paging job_logs."
        }
        "monitor" => "Read or edit durable runner monitor rules (edits require expected_revision).",
        "doctor" => "Check daemon health, capabilities and bounded_queue availability.",
        "register_session" => "Register or refresh an explicit agent session.",
        "sessions" => "List registered sessions and leases.",
        "probe_session" => "Check reachability of one session endpoint.",
        "invalidate_session" => "Invalidate a session registration and stop delivery to it.",
        "inbox" => "Read durable inbox notifications for a session.",
        "add_wake_target" => "Attach a registered session to a job (optional replay).",
        "rebind_target" => "Move a notification target to a registered session.",
        "recover_session" => {
            "Preview or apply same-chat notification recovery with a fresh binding."
        }
        "deliveries" => "List delivery states independently of job outcomes.",
        "delivery_attempts" => "Read attempt history for one delivery.",
        "retry_delivery" => "Retry a retrying or dead-letter delivery.",
        "codex_sessions" => "List Codex sessions, auto-resume policies and resume status.",
        "codex_session" => "Read one Codex session's state, quota and resume plan.",
        "codex_session_policy" => "Enable or disable auto-resume for one Codex session.",
        "codex_sessions_bulk_policy" => "Update auto-resume policy for up to 64 Codex sessions.",
        "codex_session_settings" => "Read or update global Codex auto-resume defaults.",
        "codex_session_refresh" => "Request an immediate Codex session and quota rescan.",
        "codex_resume_cancel" => "Cancel a waiting Codex auto-resume task.",
        "codex_resume_retry" => "Requeue an attention-state Codex auto-resume task.",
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
            | "inspect_workflow"
            | "stop_workflow"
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
    input["properties"]["full"] = json!({"type":"boolean","default":false});
    match op {
        "start" | "start_batch" => submission(&mut input, op == "start_batch", shared),
        "inspect" => {
            input["properties"]["workflow_id"] = json!({"type":"string","description":"Inspect a workflow group (exclusive with job_id)."});
            input["properties"]["include_output"] = json!({"type":"boolean","description":"Include (true) or omit (false) stream excerpts."});
        }
        "stop" => {
            input["required"]
                .as_array_mut()
                .unwrap()
                .retain(|name| name != "job_id");
            input["properties"]["workflow_id"] = json!({"type":"string","description":"Stop an entire workflow group (exclusive with job_id)."});
            input["anyOf"] = json!([{"required":["job_id"]},{"required":["workflow_id"]}]);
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
            input["properties"]["follow_run_id"] = json!({"type":"string","description":"Pass only job_id + follow_run_id for MCP Task progress."});
            input["if"] = json!({"required":["follow_run_id"]});
            input["then"] = json!({"maxProperties":2});
        }
        _ => {}
    }
    prune_definitions(&mut input);
    compact_schema(&mut input, false);
    inline_enum_defs(&mut input);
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
        "Unavailable in shared mode; run connect in the originating chat terminal."
    } else {
        "Bind the inherited Desktop context of a per-session MCP server."
    };
    tools.push(Tool::new(
        "job_connect_session",
        connect,
        json!({"type":"object","properties":{"full":{"type":"boolean","default":false}},"additionalProperties":false})
            .as_object()
            .unwrap()
            .clone(),
    ));
    for (name, desc, follow_up) in [
        (
            "ai_delegate",
            "Delegate user-authorized work to Gemini (agy), Codex or Claude Code. Resolve target with ai_models first.",
            false,
        ),
        (
            "ai_continue",
            "Continue a completed AI job with previous_job and a fresh idempotency_key.",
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
    let mut transcript = schema::<crate::ai::TranscriptQuery>();
    compact_schema(&mut transcript, false);
    inline_enum_defs(&mut transcript);
    tools.push(Tool::new(
        "ai_transcript",
        "Read a delegated AI job's final answer (pass next_cursor for more).",
        transcript.as_object().unwrap().clone(),
    ));
    let mut query = schema::<crate::ai::Query>();
    compact_schema(&mut query, false);
    inline_enum_defs(&mut query);
    for (name, desc) in [
        ("ai_tools", "List AI tools, default models and permissions."),
        (
            "ai_models",
            "Resolve AI models and efforts before delegating.",
        ),
    ] {
        tools.push(Tool::new(name, desc, query.as_object().unwrap().clone()));
    }
    let mut proposal_q = schema::<crate::insights::store::ProposalFilter>();
    compact_schema(&mut proposal_q, false);
    inline_enum_defs(&mut proposal_q);
    tools.push(Tool::new(
        "insights_proposals",
        "Query suggested doc and skill improvements (read-only).",
        proposal_q.as_object().unwrap().clone(),
    ));
    let mut digest_q = schema::<crate::insights::api::DigestQuery>();
    compact_schema(&mut digest_q, false);
    inline_enum_defs(&mut digest_q);
    tools.push(Tool::new(
        "insights_digests",
        "Query local Codex session summaries (read-only).",
        digest_q.as_object().unwrap().clone(),
    ));
    let mut policy_q = schema::<crate::insights::api::PolicyQuery>();
    compact_schema(&mut policy_q, false);
    inline_enum_defs(&mut policy_q);
    tools.push(Tool::new(
        "insights_policies",
        "Query doc/skill improvement rules (read-only).",
        policy_q.as_object().unwrap().clone(),
    ));
    tools
}
