//! Unified Codex session registry and usage-limit auto-resume.
//!
//! Session state, runtime connection state and resume scheduling are separate
//! records. Only structured `usageLimitExceeded` errors and native goal
//! `usageLimited` status qualify for automatic resume; ordinary rate limits,
//! network failures and token budgets never do.
pub mod client;
pub(crate) mod messages;
pub mod store;
pub mod worker;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CONTINUE_INSTRUCTION: &str = "Continue the interrupted task from the current session state. Review existing progress and any incomplete operations before proceeding. Do not repeat completed work.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Running,
    ManualPaused,
    UsageLimited,
    Completed,
    AwaitingApproval,
    AwaitingInput,
    GoalBudgetLimited,
    Blocked,
    Failed,
    Idle,
    Unknown,
}
impl SessionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::ManualPaused => "manual_paused",
            Self::UsageLimited => "usage_limited",
            Self::Completed => "completed",
            Self::AwaitingApproval => "awaiting_approval",
            Self::AwaitingInput => "awaiting_input",
            Self::GoalBudgetLimited => "goal_budget_limited",
            Self::Blocked => "blocked",
            Self::Failed => "failed",
            Self::Idle => "idle",
            Self::Unknown => "unknown",
        }
    }
}

/// A thread observed through the app-server protocol, ready for classification.
#[derive(Clone, Debug)]
pub struct Observed {
    pub thread_id: String,
    pub session_id: String,
    pub name: String,
    pub cwd: String,
    pub originator: String,
    pub source: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub thread: Value,
    pub goal: Option<Value>,
    /// True only when a live interrupt event was observed for the last turn.
    pub observed_interrupt: bool,
}

pub fn is_excluded(thread: &Value) -> bool {
    if thread["ephemeral"].as_bool() == Some(true) || thread["parentThreadId"].is_string() {
        return true;
    }
    if thread["agentRole"].is_string() || thread["agentNickname"].is_string() {
        return true;
    }
    for key in ["source", "threadSource"] {
        if let Some(source) = thread[key].as_str()
            && source.starts_with("subAgent")
        {
            return true;
        }
        if thread[key]["subAgent"].is_object() {
            return true;
        }
    }
    false
}

fn bounded(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// Codex wire timestamps (createdAt/updatedAt/resetsAt) are epoch seconds,
/// verified against codex-cli 0.172.0; internal scheduling uses milliseconds.
/// Values already in milliseconds pass through unchanged.
pub fn wire_millis(value: i64) -> i64 {
    if value >= 100_000_000_000 {
        value
    } else {
        value.saturating_mul(1000)
    }
}

/// Classify from the last turn's termination, structured error, goal status and
/// live activity together. An idle/notLoaded thread alone is never completion.
pub fn classify(observed: &Observed) -> (SessionState, String, Option<String>) {
    let thread = &observed.thread;
    if let Some(goal) = &observed.goal {
        let status = goal["status"].as_str().unwrap_or("");
        match status {
            "usageLimited" | "active" => {}
            "budgetLimited" => {
                return (
                    SessionState::GoalBudgetLimited,
                    "native goal status budgetLimited (token budget, not account quota)".into(),
                    None,
                );
            }
            "paused" => {
                return (
                    SessionState::ManualPaused,
                    "native goal status paused".into(),
                    None,
                );
            }
            "blocked" => {
                return (
                    SessionState::Blocked,
                    "native goal status blocked".into(),
                    None,
                );
            }
            "complete" => {
                return (
                    SessionState::Completed,
                    "native goal status complete".into(),
                    None,
                );
            }
            other => {
                return (
                    SessionState::Unknown,
                    format!("unrecognized goal status {other}"),
                    None,
                );
            }
        }
    }
    let status = &thread["status"];
    if status["type"].as_str() == Some("active") {
        let flags = status["activeFlags"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if flags
            .iter()
            .any(|f| f.as_str() == Some("waitingOnApproval"))
        {
            return (
                SessionState::AwaitingApproval,
                "thread active with waitingOnApproval".into(),
                None,
            );
        }
        if flags
            .iter()
            .any(|f| f.as_str() == Some("waitingOnUserInput"))
        {
            return (
                SessionState::AwaitingInput,
                "thread active with waitingOnUserInput".into(),
                None,
            );
        }
        return (SessionState::Running, "thread active".into(), None);
    }
    if observed
        .goal
        .as_ref()
        .is_some_and(|goal| goal["status"] == "usageLimited")
        && !observed.observed_interrupt
    {
        return (
            SessionState::UsageLimited,
            "native goal status usageLimited".into(),
            Some("usageLimitExceeded".into()),
        );
    }
    if status["type"].as_str() == Some("systemError") && !observed.quota_failed_turn() {
        return (
            SessionState::Failed,
            "thread status systemError".into(),
            None,
        );
    }
    let last_turn = thread["turns"].as_array().and_then(|turns| turns.last());
    let Some(turn) = last_turn else {
        if observed.goal.is_some() {
            return (
                SessionState::Idle,
                "goal active; no running turn observed".into(),
                None,
            );
        }
        return (
            SessionState::Idle,
            "no turn evidence; idle/notLoaded is not completion".into(),
            None,
        );
    };
    let error_kind = turn["error"]["codexErrorInfo"].as_str().map(str::to_owned);
    match turn["status"].as_str().unwrap_or("") {
        "completed" => (
            SessionState::Completed,
            "last turn completed".into(),
            error_kind,
        ),
        "inProgress" => (
            SessionState::Unknown,
            "last turn inProgress while thread is not active".into(),
            error_kind,
        ),
        "failed" => {
            if error_kind.as_deref() == Some("usageLimitExceeded") {
                (
                    SessionState::UsageLimited,
                    "last turn failed with structured usageLimitExceeded".into(),
                    error_kind,
                )
            } else {
                (
                    SessionState::Failed,
                    format!(
                        "last turn failed ({})",
                        error_kind.as_deref().unwrap_or("unclassified error")
                    ),
                    error_kind,
                )
            }
        }
        "interrupted" => {
            if observed.observed_interrupt {
                (
                    SessionState::ManualPaused,
                    "live interrupt event observed for the last turn".into(),
                    error_kind,
                )
            } else {
                (
                    SessionState::Unknown,
                    "last turn interrupted; initiator unknown".into(),
                    error_kind,
                )
            }
        }
        other => (
            SessionState::Unknown,
            format!("unrecognized turn status {other}"),
            error_kind,
        ),
    }
}

impl Observed {
    /// A loaded native writer reports systemError after a quota 429. Only
    /// the exact failed turn's structured cause permits the quota recovery path.
    pub fn quota_failed_turn(&self) -> bool {
        self.thread["turns"]
            .as_array()
            .and_then(|turns| turns.last())
            .is_some_and(|turn| {
                turn["status"] == "failed"
                    && turn["error"]["codexErrorInfo"] == "usageLimitExceeded"
            })
    }

    pub fn ready_for_goal_resume(&self) -> bool {
        let terminal = self.thread["turns"]
            .as_array()
            .and_then(|turns| turns.last())
            .is_some_and(|turn| matches!(turn["status"].as_str(), Some("completed" | "failed")));
        terminal
            && match self.thread["status"]["type"].as_str() {
                Some("idle" | "notLoaded") => true,
                Some("systemError") => self.quota_failed_turn(),
                _ => false,
            }
    }

    pub fn mode(&self) -> &'static str {
        if self.goal.is_some() {
            "goal"
        } else {
            "normal"
        }
    }
    pub fn last_turn_id(&self) -> Option<String> {
        self.thread["turns"]
            .as_array()
            .and_then(|turns| turns.last())
            .and_then(|turn| turn["id"].as_str())
            .map(str::to_owned)
    }
    pub fn goal_updated_at(&self) -> Option<i64> {
        self.goal
            .as_ref()
            .and_then(|g| g["updatedAt"].as_i64())
            .map(wire_millis)
    }
    pub fn summary(
        &self,
        state: SessionState,
        basis: &str,
        error_kind: Option<&str>,
    ) -> store::SessionRow {
        let last_turn = self.thread["turns"].as_array().and_then(|t| t.last());
        store::SessionRow {
            thread_id: self.thread_id.clone(),
            session_id: bounded(&self.session_id, 128),
            name: bounded(&self.name, 256),
            cwd: bounded(&self.cwd, 1024),
            originator: bounded(&self.originator, 128),
            source: bounded(&self.source, 64),
            mode: self.mode().into(),
            state: state.as_str().into(),
            state_basis: bounded(basis, 512),
            last_turn_id: self.last_turn_id(),
            last_turn_status: last_turn
                .and_then(|t| t["status"].as_str())
                .map(|s| bounded(s, 32)),
            last_error_kind: error_kind.map(|k| bounded(k, 64)),
            goal_status: self
                .goal
                .as_ref()
                .and_then(|g| g["status"].as_str())
                .map(|s| bounded(s, 32)),
            goal_updated_at: self.goal_updated_at(),
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

/// One interruption identity: a thread's specific failed turn or goal revision.
pub fn interruption_id(observed: &Observed) -> String {
    if let Some(updated) = observed.goal_updated_at()
        && !observed
            .goal
            .as_ref()
            .is_some_and(|goal| goal["status"] == "active")
    {
        format!("{}:goal:{updated}", observed.thread_id)
    } else {
        format!(
            "{}:turn:{}",
            observed.thread_id,
            observed.last_turn_id().unwrap_or_else(|| "unknown".into())
        )
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct QuotaWindow {
    pub limit_id: String,
    pub label: String,
    pub used_percent: Option<i64>,
    pub resets_at: Option<i64>,
    pub window_duration_mins: Option<i64>,
    pub exhausted: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct QuotaView {
    pub account_id: Option<String>,
    pub ordinary_usage_allowed: Option<bool>,
    pub windows: Vec<QuotaWindow>,
    pub earliest_reset_at: Option<i64>,
    pub available: bool,
    pub snapshot: Value,
}

fn push_window(windows: &mut Vec<QuotaWindow>, limit_id: &str, label: &str, window: &Value) {
    if !window.is_object() {
        return;
    }
    let used_percent = window["usedPercent"]
        .as_i64()
        .filter(|v| (0..=100).contains(v));
    windows.push(QuotaWindow {
        limit_id: limit_id.to_owned(),
        label: label.to_owned(),
        used_percent,
        resets_at: window["resetsAt"].as_i64().map(wire_millis),
        window_duration_mins: window["windowDurationMins"].as_i64(),
        exhausted: used_percent == Some(100),
    });
}

/// Account-scoped quota shared by every session. All applicable windows and the
/// ordinary-usage permission must allow execution; reset credits are never used.
pub fn parse_quota(response: &Value) -> QuotaView {
    let mut windows = Vec::new();
    let mut bucket_blocked = false;
    let mut push_snapshot = |snapshot: &Value, fallback_id: &str| {
        let limit_id = snapshot["limitId"]
            .as_str()
            .unwrap_or(fallback_id)
            .to_owned();
        // A bucket-wide hold blocks admission, but only an exhausted window
        // supplies a reset time. The other window can reset days later.
        bucket_blocked |=
            snapshot["rateLimitReachedType"].is_string() || snapshot["spendControlReached"] == true;
        push_window(&mut windows, &limit_id, "primary", &snapshot["primary"]);
        push_window(&mut windows, &limit_id, "secondary", &snapshot["secondary"]);
    };
    if let Some(by_id) = response["rateLimitsByLimitId"].as_object() {
        for (id, snapshot) in by_id {
            push_snapshot(snapshot, id);
        }
    } else if response["rateLimits"].is_object() {
        push_snapshot(&response["rateLimits"], "default");
    }
    let ordinary_usage_allowed = response["ordinaryUsageAllowed"].as_bool();
    let any_exhausted = windows.iter().any(|w| w.exhausted);
    let earliest_reset_at = windows
        .iter()
        .filter(|w| w.exhausted)
        .filter_map(|w| w.resets_at)
        .max();
    QuotaView {
        account_id: response["accountId"].as_str().map(str::to_owned),
        ordinary_usage_allowed,
        available: ordinary_usage_allowed == Some(true)
            && !bucket_blocked
            && !any_exhausted
            && windows.iter().all(|w| w.used_percent.is_some()),
        earliest_reset_at,
        windows,
        snapshot: response.clone(),
    }
}

pub fn resume_window_open(earliest_resume_at: Option<i64>, quota: &QuotaView, now: i64) -> bool {
    quota.available && earliest_resume_at.is_none_or(|at| now >= at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn observed(thread: Value, goal: Option<Value>) -> Observed {
        Observed {
            thread_id: "t1".into(),
            session_id: "s1".into(),
            name: "task".into(),
            cwd: "/work".into(),
            originator: "Codex Desktop".into(),
            source: "vscode".into(),
            created_at: 100,
            updated_at: 200,
            thread,
            goal,
            observed_interrupt: false,
        }
    }

    #[test]
    fn goal_usage_limited_is_account_quota_but_budget_limited_is_not() {
        let goal = json!({"status":"usageLimited","updatedAt":5});
        let (state, _, kind) = classify(&observed(
            json!({"status":{"type":"notLoaded"},"turns":[]}),
            Some(goal),
        ));
        assert_eq!(state, SessionState::UsageLimited);
        assert_eq!(kind.as_deref(), Some("usageLimitExceeded"));
        let goal = json!({"status":"budgetLimited","updatedAt":5});
        let (state, _, _) = classify(&observed(
            json!({"status":{"type":"idle"},"turns":[]}),
            Some(goal),
        ));
        assert_eq!(state, SessionState::GoalBudgetLimited);
        let goal = json!({"status":"paused","updatedAt":5});
        let (state, _, _) = classify(&observed(
            json!({"status":{"type":"idle"},"turns":[]}),
            Some(goal),
        ));
        assert_eq!(state, SessionState::ManualPaused);
    }

    #[test]
    fn structured_usage_limit_error_is_distinct_from_rate_limit_and_network() {
        for (kind, expected) in [
            ("usageLimitExceeded", SessionState::UsageLimited),
            ("rateLimitExceeded", SessionState::Failed),
            ("sessionBudgetExceeded", SessionState::Failed),
            ("serverOverloaded", SessionState::Failed),
        ] {
            for status in ["idle", "systemError"] {
                let thread = json!({"status":{"type":status},"turns":[{"id":"turn1","status":"failed","error":{"codexErrorInfo":kind,"message":"x"}}]});
                assert_eq!(classify(&observed(thread, None)).0, expected, "{kind}");
            }
        }
        let thread = json!({"status":{"type":"idle"},"turns":[{"id":"turn1","status":"failed","error":{"codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":429}},"message":"x"}}]});
        let (state, _, _) = classify(&observed(thread, None));
        assert_eq!(state, SessionState::Failed);
    }

    #[test]
    fn idle_without_turn_evidence_is_not_completion() {
        let (state, basis, _) = classify(&observed(
            json!({"status":{"type":"notLoaded"},"turns":[]}),
            None,
        ));
        assert_eq!(state, SessionState::Idle);
        assert!(basis.contains("not completion"));
        let (state, _, _) = classify(&observed(
            json!({"status":{"type":"idle"},"turns":[{"id":"t","status":"completed"}]}),
            None,
        ));
        assert_eq!(state, SessionState::Completed);
    }

    #[test]
    fn interrupted_history_is_unknown_without_live_evidence() {
        let thread = json!({"status":{"type":"idle"},"turns":[{"id":"t","status":"interrupted"}]});
        let (state, _, _) = classify(&observed(thread.clone(), None));
        assert_eq!(state, SessionState::Unknown);
        let mut live = observed(thread, None);
        live.observed_interrupt = true;
        let (state, _, _) = classify(&live);
        assert_eq!(state, SessionState::ManualPaused);
    }

    #[test]
    fn active_flags_distinguish_approval_and_input_waits() {
        for (flag, expected) in [
            ("waitingOnApproval", SessionState::AwaitingApproval),
            ("waitingOnUserInput", SessionState::AwaitingInput),
        ] {
            let thread = json!({"status":{"type":"active","activeFlags":[flag]},"turns":[]});
            for goal in [None, Some(json!({"status":"usageLimited"}))] {
                assert_eq!(classify(&observed(thread.clone(), goal)).0, expected);
            }
        }
        let running = json!({"status":{"type":"active","activeFlags":[]},"turns":[]});
        assert_eq!(classify(&observed(running, None)).0, SessionState::Running);
    }

    #[test]
    fn sub_agents_and_ephemeral_threads_are_excluded() {
        assert!(is_excluded(&json!({"ephemeral":true})));
        assert!(is_excluded(&json!({"parentThreadId":"p"})));
        assert!(is_excluded(&json!({"source":"subAgentReview"})));
        assert!(is_excluded(&json!({"threadSource":{"subAgent":{}}})));
        assert!(is_excluded(&json!({"agentRole":"reviewer"})));
        assert!(!is_excluded(&json!({"source":"cli","ephemeral":false})));
    }

    #[test]
    fn quota_requires_every_window_and_ordinary_usage() {
        let response = json!({
            "accountId":"a1","ordinaryUsageAllowed":true,
            "rateLimitsByLimitId":{
                "codex":{"limitId":"codex","primary":{"usedPercent":100,"resetsAt":500,"windowDurationMins":300},"secondary":{"usedPercent":40,"resetsAt":900,"windowDurationMins":10080}},
                "other":{"limitId":"other","primary":{"usedPercent":100,"resetsAt":700}}
            }
        });
        let view = parse_quota(&response);
        assert!(!view.available);
        assert_eq!(view.earliest_reset_at, Some(700_000));
        assert!(!resume_window_open(Some(700_000), &view, 699_999));
        let mut recovered = response.clone();
        recovered["rateLimitsByLimitId"]["codex"]["primary"]["usedPercent"] = json!(10);
        recovered["rateLimitsByLimitId"]["other"]["primary"]["usedPercent"] = json!(10);
        let view = parse_quota(&recovered);
        assert!(view.available);
        assert!(resume_window_open(Some(700_000), &view, 700_000));
        let mut blocked = recovered.clone();
        blocked["ordinaryUsageAllowed"] = json!(false);
        assert!(!parse_quota(&blocked).available);
    }

    #[test]
    fn reached_type_marks_exhaustion_and_unknown_reset_keeps_waiting() {
        let response = json!({"ordinaryUsageAllowed":true,"rateLimits":{"limitId":"codex","rateLimitReachedType":"rate_limit_reached","primary":{"usedPercent":100,"resetsAt":null}}});
        let view = parse_quota(&response);
        assert!(!view.available);
        assert_eq!(view.earliest_reset_at, None);
        assert!(!resume_window_open(None, &view, i64::MAX));
    }

    #[test]
    fn interruption_identity_separates_turns_and_goal_revisions() {
        let mut o = observed(json!({"turns":[{"id":"turn1"}]}), None);
        assert_eq!(interruption_id(&o), "t1:turn:turn1");
        o.goal = Some(json!({"status":"usageLimited","updatedAt":9}));
        assert_eq!(interruption_id(&o), "t1:goal:9000");
    }

    #[test]
    fn wire_seconds_normalize_to_millis_and_millis_pass_through() {
        assert_eq!(wire_millis(1_796_149_252), 1_796_149_252_000);
        assert_eq!(wire_millis(1_796_149_252_000), 1_796_149_252_000);
        assert_eq!(wire_millis(0), 0);
        let response = json!({"ordinaryUsageAllowed":false,"rateLimits":{"limitId":"codex","primary":{"usedPercent":100,"resetsAt":1796149252}}});
        let view = parse_quota(&response);
        assert_eq!(view.earliest_reset_at, Some(1_796_149_252_000));
        assert!(!resume_window_open(
            view.earliest_reset_at,
            &view,
            1_796_149_251_999
        ));
    }
}
