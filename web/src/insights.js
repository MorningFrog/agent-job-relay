export const PROPOSAL_STATUSES = [
  "pending",
  "approved",
  "dispatched",
  "applied_in_worktree",
  "applied",
  "merged",
  "apply_failed",
  "snoozed",
  "rejected",
  "superseded",
];

export const PROPOSAL_CATEGORIES = [
  "guardrail",
  "planning",
  "dashboard",
  "convention",
  "friction",
  "operational",
];

export const PROPOSAL_TARGET_KINDS = ["skill", "project_doc", "workspace_doc"];

export function selectableForDispatch(proposal) {
  return ["pending", "approved", "snoozed", "apply_failed"].includes(proposal?.status);
}

export function proposalStatusLabel(status, t) {
  const labels = {
    pending: "Pending review",
    snoozed: "Deferred",
    approved: "Accepted · files unchanged",
    dispatched: "Editing",
    applied_in_worktree: "Ready to merge",
    applied: "Originals edited",
    merged: "Merged",
    rejected: "Ignored",
    superseded: "Closed",
    apply_failed: "Edit failed",
  };
  return t(labels[status] || status);
}

export function digestStatusLabel(status, t) {
  const labels = {
    created: "Local summary",
    distilling: "Analyzing with AI",
    distilled: "AI analysis complete",
    distill_failed: "AI analysis failed",
    skipped_quota: "AI skipped · quota low",
    skipped_budget: "AI skipped · daily limit reached",
  };
  return t(labels[status] || status);
}

export function targetKindLabel(kind, t) {
  const labels = {
    skill: "Skill",
    project_doc: "Project document",
    workspace_doc: "Shared document",
    skill_root: "Skills folder",
    doc_root: "Shared docs folder",
    project: "Project folder",
  };
  return t(labels[kind] || kind);
}

export function editImpact(groups, mode) {
  const copies = groups.filter(g => mode === "isolated" && g.is_git_repo).length;
  return { direct: groups.length - copies, copies };
}

export function categoryLabel(category, t) {
  const labels = {
    guardrail: "Guardrail",
    planning: "Planning",
    dashboard: "Dashboard",
    convention: "Convention",
    friction: "Friction",
    operational: "Operational",
  };
  return t(labels[category] || category);
}

export function severityLabel(severity, t) {
  const labels = {
    high: "High",
    medium: "Medium",
    low: "Low",
  };
  return t(labels[severity] || severity);
}

export function proposalCountLabel(count, t) {
  return count === 1
    ? t("1 suggestion")
    : t("{count} suggestions", { count });
}

export function selectedCountLabel(count, t) {
  return count === 1
    ? t("1 suggestion selected")
    : t("{count} suggestions selected", { count });
}

export function formatDurationCompact(seconds, t) {
  const s = Number(seconds);
  if (!Number.isFinite(s) || s <= 0) return "0 s";
  if (s >= 3600 && s % 3600 === 0) {
    return t("{count} h", { count: s / 3600 });
  }
  if (s >= 60 && s % 60 === 0) {
    return t("{count} min", { count: s / 60 });
  }
  return t("{count} s", { count: Math.round(s) });
}

export function formatBytesCompact(bytes) {
  const n = Number(bytes);
  if (!Number.isFinite(n) || n <= 0) return "0 B";
  if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MiB`;
  if (n >= 1024) return `${Math.round(n / 1024)} KiB`;
  return `${n} B`;
}

// Display the reasons saved with this summary, even after a rule was edited
// or removed. Preserve unfamiliar reason codes in the full summary only.
export function analysisReasons(reasons, t) {
  const result = [];
  for (const reason of reasons || []) {
    const match = /^(\w+)>?=(\d+)s?(?:\((?:actual|seen|max)=(\d+)\))?$/.exec(reason);
    if (!match) continue;
    const [, key, threshold, actual] = match;
    const count = Number(actual ?? threshold);
    switch (key) {
      case "schedule_interval_min":
        result.push(t("New activity qualified for the {duration} interval", { duration: formatDurationCompact(count * 60, t) }));
        break;
      case "idle_milestone":
        result.push(t("No new activity for {duration}", { duration: formatDurationCompact(count, t) }));
        break;
      case "turns_since_digest":
        result.push(t("New turns reached the threshold of {count}", { count }));
        break;
      case "compactions":
        result.push(t("Context compactions reached the threshold of {count}", { count }));
        break;
      case "steering_matches":
        result.push(t("Messages matching your phrases · {count}", { count }));
        break;
      case "repeated_failures":
        result.push(t("Failures of the same command type · {count}", { count }));
        break;
      case "sleep_poll":
        result.push(t("Waits or polls · {count}", { count }));
        break;
      case "todo_checked":
        result.push(t("Completed items in TODO.md · {count}", { count }));
        break;
      case "todo_bytes":
        result.push(t("TODO.md reached {size}", { size: formatBytesCompact(count) }));
        break;
    }
  }
  return result;
}

export function parseLines(text) {
  return String(text || "")
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean);
}

// Give feedback before saving. The server also validates the actual path
// against the platform and the selected folder before allowing any edit.
export function fileListIssue(files, t) {
  if (!files.length || files.length > 8) return t("Enter 1–8 files, one per line.");
  const bytes = new TextEncoder();
  for (const [i, path] of files.entries()) {
    if (bytes.encode(path).length > 512)
      return t("File {n} exceeds 512 bytes. Shorten its path.", { n: i + 1 });
    if (/[\\\0\r\n]/.test(path) || path.split("/").some(part => !part || [".", "..", ".git"].includes(part.toLowerCase())))
      return t("File {n} needs a path inside this folder, such as docs/testing.md.", { n: i + 1 });
  }
  return "";
}

function optionalInt(raw) {
  const s = String(raw ?? "").trim();
  if (!s) return null;
  const n = Number(s);
  return Number.isFinite(n) && n > 0 ? Math.floor(n) : null;
}

export function buildPolicyPayload(form) {
  const triggers = {};
  const sched = optionalInt(form.schedule_interval_min);
  const turns = optionalInt(form.min_new_turns);
  const idle = optionalInt(form.min_idle_sec);
  const comp = optionalInt(form.compaction_threshold);
  const fail = optionalInt(form.repeated_failure_threshold);
  const poll = optionalInt(form.sleep_poll_threshold);
  const todoBytes = optionalInt(form.todo_max_bytes);
  const todoChecked = optionalInt(form.todo_max_checked);
  const steering = parseLines(form.steering_patterns);

  if (sched != null) triggers.schedule_interval_min = sched;
  if (turns != null) triggers.min_new_turns = turns;
  if (idle != null) triggers.min_idle_sec = idle;
  if (comp != null) triggers.compaction_threshold = comp;
  if (fail != null) triggers.repeated_failure_threshold = fail;
  if (poll != null) triggers.sleep_poll_threshold = poll;
  if (todoBytes != null) triggers.todo_max_bytes = todoBytes;
  if (todoChecked != null) triggers.todo_max_checked = todoChecked;
  if (steering.length) {
    triggers.steering_patterns = steering;
    const matches = optionalInt(form.min_steering_matches);
    if (matches) triggers.min_steering_matches = matches;
  }

  const autoDistill = form.action_mode === "auto_distill";
  return {
    id: form.id || null,
    name: String(form.name || "").trim(),
    enabled: Boolean(form.enabled),
    scope_mode: form.scope_mode || "global",
    scope_paths: parseLines(form.scope_paths),
    target_ids: form.target_ids || [],
    triggers,
    action_mode: autoDistill ? "auto_distill" : "digest_only",
    distill_target: autoDistill
      ? {
          target: {
            tool: String(form.distill_tool || "").trim(),
            instance: form.distill_instance || null,
            model: String(form.distill_model || "").trim(),
            effort: String(form.distill_effort || "").trim() || null,
          },
          preference: String(form.distill_preference || "").trim() || null,
          timeout_seconds: optionalInt(form.distill_timeout) || 300,
        }
      : null,
    authorize_auto_distill: autoDistill && Boolean(form.authorize_auto_distill),
    cooldown_sec: optionalInt(form.cooldown_sec) || 3600,
    max_runs_per_day: optionalInt(form.max_runs_per_day) || 6,
    min_quota_pct: Math.max(0, Math.min(95, Number(form.min_quota_pct ?? 20) || 0)),
  };
}

export function emptyPolicyForm() {
  return {
    id: null,
    name: "",
    enabled: false,
    scope_mode: "global",
    scope_paths: "",
    target_ids: [],
    schedule_interval_min: "",
    min_new_turns: "",
    min_idle_sec: "",
    compaction_threshold: "",
    steering_patterns: "",
    repeated_failure_threshold: "",
    sleep_poll_threshold: "",
    todo_max_bytes: "",
    todo_max_checked: "",
    action_mode: "digest_only",
    distill_tool: "",
    distill_instance: null,
    min_steering_matches: "",
    distill_model: "",
    distill_effort: "",
    distill_preference: "",
    distill_timeout: "300",
    authorize_auto_distill: false,
    cooldown_sec: "3600",
    max_runs_per_day: "6",
    min_quota_pct: "20",
  };
}

export function policyToForm(p) {
  const tr = p.triggers || {};
  const dt = p.distill_target;
  return {
    id: p.id,
    name: p.name || "",
    enabled: Boolean(p.enabled),
    scope_mode: p.scope_mode || "global",
    scope_paths: (p.scope_paths || []).join("\n"),
    target_ids: p.target_ids || [],
    schedule_interval_min: tr.schedule_interval_min != null ? String(tr.schedule_interval_min) : "",
    min_new_turns: tr.min_new_turns != null ? String(tr.min_new_turns) : "",
    min_idle_sec: tr.min_idle_sec != null ? String(tr.min_idle_sec) : "",
    compaction_threshold: tr.compaction_threshold != null ? String(tr.compaction_threshold) : "",
    steering_patterns: (tr.steering_patterns || []).join("\n"),
    repeated_failure_threshold:
      tr.repeated_failure_threshold != null ? String(tr.repeated_failure_threshold) : "",
    sleep_poll_threshold: tr.sleep_poll_threshold != null ? String(tr.sleep_poll_threshold) : "",
    todo_max_bytes: tr.todo_max_bytes != null ? String(tr.todo_max_bytes) : "",
    todo_max_checked: tr.todo_max_checked != null ? String(tr.todo_max_checked) : "",
    action_mode: p.action_mode || "digest_only",
    distill_tool: dt?.target?.tool || "",
    distill_instance: dt?.target?.instance || null,
    min_steering_matches: String(tr.min_steering_matches ?? ""),
    distill_model: dt?.target?.model || "",
    distill_effort: dt?.target?.effort || "",
    distill_preference: dt?.preference || "",
    distill_timeout: dt?.timeout_seconds != null ? String(dt.timeout_seconds) : "300",
    authorize_auto_distill: Boolean(p.policy_authorized_at),
    cooldown_sec: String(p.cooldown_sec ?? 3600),
    max_runs_per_day: String(p.max_runs_per_day ?? 6),
    min_quota_pct: String(p.min_quota_pct ?? 20),
  };
}

// Include just enough of each parent path to tell lookalike folders apart.
// The selected session and the review screens still show the full path.
export function sessionFolderLabels(paths) {
  const parts = paths.map(path => (path || "").split(/[\\/]/).filter(Boolean));
  return paths.map((path, i) => {
    const folders = parts[i];
    for (let count = 1; count < folders.length; count++) {
      const suffix = folders.slice(-count).join("/");
      if (!parts.some((other, j) => path !== paths[j] && other.slice(-count).join("/") === suffix)) {
        return suffix;
      }
    }
    return path || "";
  });
}

// The service checks existence and native path rules. The panel can flag an
// obviously relative path even when the browser runs on another platform.
export function looksLikeFolderPath(path) {
  return /^(\/|[a-z]:[\\/]|\\\\)/i.test(path.trim());
}
