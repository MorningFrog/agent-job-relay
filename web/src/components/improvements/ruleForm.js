import { buildPolicyPayload, emptyPolicyForm, looksLikeFolderPath } from "../../insights.js";

export const conditions = {
  schedule_interval_min: ["Interval in minutes", 5, 10080],
  min_new_turns: ["New turns needed", 1, 500],
  min_idle_sec: ["Seconds without activity", 60, 86400],
  repeated_failure_threshold: ["Failures of the same command type", 2, 50],
  min_steering_matches: ["Matching user messages", 1, 12],
  compaction_threshold: ["Context compactions", 1, 100],
  sleep_poll_threshold: ["Wait or polling events", 3, 500],
  todo_max_bytes: ["TODO.md size in bytes", 4096, 10485760],
  todo_max_checked: ["Completed items in TODO.md", 10, 5000],
};

export const limits = {
  cooldown_sec: ["Minimum seconds between summaries (60–604,800)", 60, 604800],
  max_runs_per_day: ["Maximum AI runs per 24 hours", 1, 100],
  min_quota_pct: ["Keep this much quota if known (0–95%)", 0, 95],
  distill_timeout: ["Maximum run time in seconds (30–1,800)", 30, 1800],
};

export function requiredNumber(field, simple) {
  return field in limits || (simple === "failures" && field === "repeated_failure_threshold")
    || (simple === "reminders" && field === "min_steering_matches");
}

export function validNumber(field, form, simple) {
  if (form[field] === "") return !requiredNumber(field, simple);
  const [, min, max] = conditions[field] || limits[field];
  const n = Number(form[field]);
  return Number.isInteger(n) && n >= min && n <= max;
}

// Validate the raw fields before showing the interpreted limits. The payload
// encoder applies defaults for optional entries and rounds numeric input.
export function prepareRule(form, simple, model, targets, t) {
  const ai = form.action_mode === "auto_distill";
  const visibleLimits = ai ? Object.keys(limits) : ["cooldown_sec"];
  const numbers = [...Object.keys(conditions), ...visibleLimits];
  const invalid = numbers.find(field => !validNumber(field, form, simple));
  const defaults = emptyPolicyForm();
  const input = {
    ...form, enabled: false, authorize_auto_distill: false,
    scope_paths: form.scope_mode === "global" ? "" : form.scope_paths,
    distill_tool: model.target.tool, distill_model: model.target.model, distill_instance: model.target.instance,
    distill_effort: model.target.effort, distill_preference: "",
  };
  if (!ai) {
    for (const key of ["max_runs_per_day", "min_quota_pct"]) {
      if (!validNumber(key, form, simple)) input[key] = defaults[key];
    }
  }
  const policy = buildPolicyPayload(input);
  policy.scope_paths = [...new Set(policy.scope_paths)];
  const issue = inputIssue(policy, invalid, t);
  return { policy, issue: issue || validate(policy, form, model, targets, t), canPreview: !issue };
}

function inputIssue(policy, invalid, t) {
  if (policy.scope_mode !== "global" && !policy.scope_paths.length) return t("Select at least one project folder.");
  if (policy.scope_paths.length > 64) return t("Choose up to 64 project folders.");
  if (policy.scope_paths.some(path => !looksLikeFolderPath(path))) {
    return t("Choose a project folder or enter a full path.");
  }
  if (invalid) return t("Check the value for “{field}”.", { field: t((conditions[invalid] || limits[invalid])[0]) });
  return null;
}

function validate(policy, form, model, targets, t) {
  const enc = new TextEncoder();
  if (!policy.name || enc.encode(policy.name).length > 120) return t("Give this rule a short name (up to 120 bytes).");
  const phrases = policy.triggers.steering_patterns || [];
  if (!Object.keys(policy.triggers).length) return t("Choose at least one condition.");
  if (phrases.length > 16 || phrases.some(word => enc.encode(word).length < 2 || enc.encode(word).length > 120)) {
    return t("Use at most 16 phrases, each 2–120 bytes.");
  }
  if (form.min_steering_matches && !phrases.length) return t("Enter phrases to match or clear the message count.");
  if (policy.action_mode !== "auto_distill") return null;
  if (!form.include_project && !form.target_ids.length) return t("Choose the project or at least one other folder.");
  if (form.target_ids.length > 64) return t("Choose up to 64 document and skill folders.");
  if (form.target_ids.some(id => !targets.some(d => d.id === id && d.enabled))) return t("Enable or remove unavailable folders.");
  if (!model.ready) return model.loading ? t("Loading models…") : t("Choose an available tool and model.");
  return null;
}
