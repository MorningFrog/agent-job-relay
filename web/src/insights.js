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
        p.distill_tool,
        p.distill_model,
      ]
        .filter(Boolean)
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

export function formatModelLabel(tool, model, preference, t) {
  const cleanTool = String(tool || "").trim();
  const cleanModel = String(model || "").trim();
  const cleanPref = String(preference || "").trim();
  if (cleanTool && cleanModel) return `${cleanTool} · ${cleanModel}`;
  if (cleanTool && cleanPref) return `${cleanTool} · ${cleanPref}`;
  if (cleanTool) return t("{tool} · default model", { tool: cleanTool });
  if (cleanModel) return cleanModel;
  return "";
}

export function scopeModeLabel(mode, paths, t) {
  const count = (paths || []).length;
  if (mode === "allowlist") {
    return t("Only {count} workspaces", { count });
  }
  if (mode === "denylist") {
    return t("Exclude {count} workspaces", { count });
  }
  return t("All projects");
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

export function describePolicyTriggers(triggers, t) {
  const tr = triggers || {};
  const items = [];
  if (tr.schedule_interval_min != null) {
    items.push({
      key: "schedule",
      label: t("Schedule"),
      value: t("Every {duration}", {
        duration: formatDurationCompact(tr.schedule_interval_min * 60, t),
      }),
    });
  }
  if (tr.min_new_turns != null) {
    items.push({
      key: "turns",
      label: t("Min turns"),
      value: `≥ ${tr.min_new_turns}`,
    });
  }
  if (tr.min_idle_sec != null) {
    items.push({
      key: "idle",
      label: t("Idle"),
      value: `≥ ${formatDurationCompact(tr.min_idle_sec, t)}`,
    });
  }
  if (tr.compaction_threshold != null) {
    items.push({
      key: "compactions",
      label: t("Compactions"),
      value: `≥ ${tr.compaction_threshold}`,
    });
  }
  if (tr.repeated_failure_threshold != null) {
    items.push({
      key: "failures",
      label: t("Repeated failures"),
      value: `≥ ${tr.repeated_failure_threshold}`,
    });
  }
  if (tr.sleep_poll_threshold != null) {
    items.push({
      key: "polls",
      label: t("Sleep / poll"),
      value: `≥ ${tr.sleep_poll_threshold}`,
    });
  }
  if (tr.todo_max_bytes != null) {
    items.push({
      key: "todo_bytes",
      label: "TODO.md",
      value: `≥ ${formatBytesCompact(tr.todo_max_bytes)}`,
    });
  }
  if (tr.todo_max_checked != null) {
    items.push({
      key: "todo_checked",
      label: t("TODO checked"),
      value: `≥ ${tr.todo_max_checked}`,
    });
  }
  if (Array.isArray(tr.steering_patterns) && tr.steering_patterns.length > 0) {
    const preview = tr.steering_patterns.slice(0, 4).join(", ");
    const extra = tr.steering_patterns.length > 4
      ? ` +${tr.steering_patterns.length - 4}`
      : "";
    items.push({
      key: "keywords",
      label: t("Keywords"),
      value: `${preview}${extra}`,
    });
  }
  return items;
}

export function summarizeDigestMetrics(metrics, t) {
  const m = metrics || {};
  const pills = [];
  if (m.new_turns != null) {
    pills.push({ key: "turns", text: t("{count} turns", { count: m.new_turns }) });
  }
  if (m.new_items != null) {
    pills.push({ key: "items", text: t("{count} items", { count: m.new_items }) });
  }
  if ((m.compactions || 0) > 0) {
    pills.push({ key: "compactions", text: t("{count} compactions", { count: m.compactions }), tone: "warn" });
  }
  if ((m.repeated_failures_max || 0) > 0) {
    pills.push({ key: "failures", text: t("{count} max failures", { count: m.repeated_failures_max }), tone: m.repeated_failures_max >= 3 ? "danger" : "neutral" });
  }
  if ((m.sleep_poll_events || 0) > 0) {
    pills.push({ key: "polls", text: t("{count} polls", { count: m.sleep_poll_events }), tone: m.sleep_poll_events >= 12 ? "warn" : "neutral" });
  }
  if ((m.steering_matches || 0) > 0) {
    pills.push({ key: "steering", text: t("{count} steering hits", { count: m.steering_matches }), tone: "accent" });
  }
  if ((m.todo_bytes || 0) > 0) {
    pills.push({ key: "todo", text: `TODO ${formatBytesCompact(m.todo_bytes)}` });
  }
  return pills;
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
