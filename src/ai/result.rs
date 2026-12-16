//! Interpret protocol fields only. Assistant text and captured logs are untrusted.
use super::delegation::Plan;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(super) fn parse(plan: &Plan, bytes: &[u8]) -> Result<Value> {
    let mut output = json!({"success":false,"requires_review":true});
    let mut done = false;
    let mut failed = false;
    let mut summary = String::new();
    let mut usage = Value::Null;
    let mut session = None;
    let mut reported = None;
    for frame in serde_json::Deserializer::from_slice(bytes).into_iter::<Value>() {
        let v = frame.context("invalid or truncated CLI JSON")?;
        ensure!(!done, "unexpected record after final result");
        match plan.binary.tool.as_str() {
            "agy" => match v["event"].as_str() {
                Some("init") => {
                    if let Some(model) = v["init"]["model"].as_str() {
                        ensure!(model == plan.model, "unexpected Antigravity model");
                        output["configured_model"] = json!(model);
                    }
                }
                Some("result") => {
                    let result = &v["result"];
                    done = true;
                    failed |= result["status"] != "SUCCESS";
                    session = result["conversation_id"].as_str().map(String::from);
                    summary = result["response"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .or_else(|| result["error"].as_str())
                        .unwrap_or_default()
                        .into();
                    reported = result["model"].as_str().map(String::from);
                    usage = result["usage"].clone();
                }
                Some("error") => failed = true,
                _ => {}
            },
            "codex" => match v["type"].as_str() {
                Some("thread.started") => session = v["thread_id"].as_str().map(String::from),
                Some("item.completed") if v["item"]["type"] == "agent_message" => {
                    summary = v["item"]["text"].as_str().unwrap_or_default().into()
                }
                Some("turn.completed") => {
                    done = true;
                    usage = v["usage"].clone();
                }
                Some("turn.failed") => {
                    done = true;
                    failed = true;
                    summary = v["error"]["message"].as_str().unwrap_or_default().into();
                }
                _ => {}
            },
            "claude" if v["type"] == "result" => {
                done = true;
                failed = v["is_error"] != false
                    || v["subtype"] != "success"
                    || v["permission_denials"]
                        .as_array()
                        .is_some_and(|a| !a.is_empty());
                session = v["session_id"].as_str().map(String::from);
                summary = v["result"].as_str().unwrap_or_default().into();
                usage = v["usage"].clone();
                if let Some(cost) = v["total_cost_usd"].as_f64() {
                    output["cost_usd"] = json!(cost);
                }
                if let Some(map) = v["modelUsage"].as_object().filter(|m| m.len() == 1) {
                    reported = map.keys().next().cloned();
                }
            }
            _ => {}
        }
    }
    ensure!(done, "missing final AI result");
    output["success"] = json!(!failed && !summary.trim().is_empty());
    output["summary"] = json!(summary.chars().take(900).collect::<String>());
    output["summary_truncated"] = json!(summary.chars().count() > 900);
    output["session_id"] = json!(session.filter(|s| super::allowed_name(s).is_ok()));
    output["reported_model"] = json!(reported.filter(|s| super::allowed_name(s).is_ok()));
    for key in [
        "input_tokens",
        "output_tokens",
        "thinking_tokens",
        "cached_input_tokens",
        "cache_read_tokens",
        "total_tokens",
    ] {
        if let Some(count) = usage[key].as_u64() {
            output["usage"][key] = json!(count);
        }
    }
    Ok(output)
}
