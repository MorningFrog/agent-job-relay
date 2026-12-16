//! Interpret protocol fields only. Assistant text and captured logs are untrusted.
use super::delegation::Plan;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(super) fn parse(plan: &Plan, bytes: &[u8]) -> Result<Value> {
    decode(plan, bytes).map(|(receipt, _)| receipt)
}

pub(super) fn decode(plan: &Plan, bytes: &[u8]) -> Result<(Value, String)> {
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
                    if let Some(mode) = v["init"]["permission_mode"]
                        .as_str()
                        .filter(|s| super::allowed_name(s).is_ok())
                    {
                        output["permission_mode"] = json!(mode);
                    }
                    if let Some(model) = v["init"]["model"].as_str() {
                        ensure!(model == plan.model, "unexpected Antigravity model");
                        output["configured_model"] = json!(model);
                    }
                }
                Some("result") => {
                    let result = &v["result"];
                    done = true;
                    failed |= result["status"] != "SUCCESS";
                    if let Some(denials) = result["denied_actions"]
                        .as_array()
                        .filter(|a| !a.is_empty())
                    {
                        failed = true;
                        let names: Vec<_> = denials
                            .iter()
                            .take(8)
                            .map(|a| {
                                a["display_name"]
                                    .as_str()
                                    .or_else(|| a["action"].as_str())
                                    .filter(|s| super::allowed_name(s).is_ok() && s.len() <= 48)
                                    .unwrap_or("tool")
                            })
                            .collect();
                        output["denied_actions"] = json!(names);
                        output["error"] = json!(
                            "Antigravity denied a tool request. Use built-in file tools or review command permissions."
                        );
                    }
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
            "custom" => {
                done = true;
                reported = v["model"].as_str().map(String::from);
                ensure!(
                    reported.as_ref() == Some(&plan.model),
                    "custom model receipt mismatch"
                );
                failed = v["success"] != true;
                session = v["session_id"].as_str().map(String::from);
                summary = v["summary"].as_str().unwrap_or_default().into();
                usage = v["usage"].clone();
                if let Some(cost) = v["cost_usd"].as_f64() {
                    output["cost_usd"] = json!(cost);
                }
            }
            "opencode" => {
                if let Some(id) = v["sessionID"].as_str() {
                    ensure!(
                        session.as_deref().is_none_or(|s| s == id),
                        "multiple target sessions"
                    );
                    session = Some(id.to_owned());
                }
                match v["type"].as_str() {
                    Some("error") => {
                        failed = true;
                        done = true;
                    }
                    Some("text") => {
                        summary.push_str(v["part"]["text"].as_str().unwrap_or_default())
                    }
                    Some("step_finish") if v["part"]["reason"] == "stop" => {
                        done = true;
                        let tokens = &v["part"]["tokens"];
                        usage = json!({"input_tokens":tokens["input"],"output_tokens":tokens["output"],"thinking_tokens":tokens["reasoning"]});
                    }
                    _ => {}
                }
            }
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
    if let Some(expected) = &plan.session_id {
        ensure!(
            session.as_ref() == Some(expected),
            "target session receipt mismatch"
        );
    }
    if let Some(actual) = &reported {
        let alias = plan.binary.tool == "claude"
            && match plan.model.as_str() {
                "default" => true,
                "haiku" | "sonnet" | "opus" | "fable" => {
                    actual.starts_with(&format!("claude-{}-", plan.model))
                }
                _ => false,
            };
        if !alias && *actual != plan.model {
            failed = true;
            output["error"] = json!("CLI reported a different model");
        }
    }
    output["success"] = json!(!failed && !summary.trim().is_empty());
    if output["error"].is_null() && summary.trim().is_empty() {
        output["error"] = json!("CLI returned no final answer");
    }
    output["summary"] = json!(summary.chars().take(900).collect::<String>());
    output["summary_truncated"] = json!(summary.chars().count() > 900);
    output["response_sha256"] = json!(crate::deployment::digest(summary.as_bytes()));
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
    Ok((output, summary))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plan(tool: &str, model: &str) -> Plan {
        Plan {
            binary: crate::ai::Instance {
                tool: tool.into(),
                instance: String::new(),
                path: Default::default(),
                profile: String::new(),
                stamp: String::new(),
            },
            model: model.into(),
            effort: None,
            mode: crate::ai::Mode::ReadOnly,
            permission: None,
            version: String::new(),
            session_id: None,
            worktree: None,
            concurrency: 1,
        }
    }
    #[test]
    fn different_claude_family_and_denied_tools_are_not_successes() {
        let plan = plan("claude", "haiku");
        let mut receipt = json!({"type":"result","is_error":false,"subtype":"success","result":"ok","modelUsage":{"claude-sonnet-5-5":{}}});
        assert_eq!(
            parse(&plan, &serde_json::to_vec(&receipt).unwrap()).unwrap()["success"],
            false
        );
        receipt["modelUsage"] = json!({"claude-haiku-5-5":{}});
        assert_eq!(
            parse(&plan, &serde_json::to_vec(&receipt).unwrap()).unwrap()["success"],
            true
        );
        receipt["permission_denials"] = json!([{"tool_name":"Write"}]);
        assert_eq!(
            parse(&plan, &serde_json::to_vec(&receipt).unwrap()).unwrap()["success"],
            false
        );
    }
    #[test]
    fn partial_and_conflicting_turns_are_inconclusive() {
        let plan = plan("codex", "small");
        let partial =
            br#"{"type":"item.completed","item":{"type":"agent_message","text":"completed"}}"#;
        assert!(parse(&plan, partial).is_err());
        let mut bytes = partial.to_vec();
        bytes.extend_from_slice(br#"{"type":"turn.completed","usage":{"output_tokens":10}}"#);
        assert_eq!(parse(&plan, &bytes).unwrap()["usage"]["output_tokens"], 10);
        bytes.extend_from_slice(br#"{"type":"turn.failed"}"#);
        assert!(parse(&plan, &bytes).is_err());
    }
}
