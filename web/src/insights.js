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

export function filterProposals(proposals, filters = {}) {
  const { status = "all", targetKind = "all", category = "all", query = "" } = filters;
  const q = query.trim().toLowerCase();
  return (proposals || []).filter((p) => {
    if (status && status !== "all" && p.status !== status) return false;
    if (targetKind && targetKind !== "all" && p.target_kind !== targetKind) return false;
    if (category && category !== "all" && p.category !== category) return false;
    if (q) {
      const hay = [
        p.title,
        p.summary,
        p.target_root,
        ...(p.target_paths || []),
        p.category,
        p.proposed_change,
      ]
        .join(" ")
        .toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });
}

export function groupProposalsByRoot(proposals) {
  const map = new Map();
  for (const p of proposals || []) {
    const key = p.target_root || "(unknown)";
    let entry = map.get(key);
    if (!entry) {
      entry = { target_root: key, proposals: [], paths: new Set() };
      map.set(key, entry);
    }
    entry.proposals.push(p);
    for (const rel of p.target_paths || []) entry.paths.add(rel);
  }
  return [...map.values()].map((g) => ({
    target_root: g.target_root,
    proposals: g.proposals,
    paths: [...g.paths].sort(),
  }));
}

export function proposalStatusLabel(status, t) {
  const labels = {
    pending: "Pending review",
    snoozed: "Snoozed",
    approved: "Approved",
    dispatched: "Dispatched",
    applied_in_worktree: "Applied in worktree",
    applied: "Applied",
    merged: "Merged",
    rejected: "Rejected",
    superseded: "Superseded",
    apply_failed: "Apply failed",
  };
  return t(labels[status] || status);
}

export function digestStatusLabel(status, t) {
  const labels = {
    created: "Digest ready",
    distilling: "Distilling",
    distilled: "Distilled",
    distill_failed: "Distill failed",
    skipped_quota: "Skipped (quota floor)",
    skipped_budget: "Skipped (daily cap)",
  };
  return t(labels[status] || status);
}

export function targetKindLabel(kind, t) {
  const labels = {
    skill: "Skill",
    project_doc: "Project doc",
    workspace_doc: "Workspace doc",
    skill_root: "Skill root",
    doc_root: "Doc root",
    project: "Project",
  };
  return t(labels[kind] || kind);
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

export function parseLines(text) {
  return String(text || "")
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean);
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
  if (steering.length) triggers.steering_patterns = steering;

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
            tool: String(form.distill_tool || "agy").trim(),
            instance: null,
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
    min_new_turns: "1",
    min_idle_sec: "",
    compaction_threshold: "",
    steering_patterns: "AGENTS.md\nSKILL.md",
    repeated_failure_threshold: "",
    sleep_poll_threshold: "",
    todo_max_bytes: "",
    todo_max_checked: "",
    action_mode: "digest_only",
    distill_tool: "agy",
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
    distill_tool: dt?.target?.tool || "agy",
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
