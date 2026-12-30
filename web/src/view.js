import { english } from "./i18n.js";

export const terminal = new Set([
  "completed",
  "failed",
  "cancelled",
  "timeout",
  "orphaned",
]);
export const names = {
  queued: "Queued",
  launching: "Launching",
  running: "Running",
  completed: "Completed",
  failed: "Failed",
  cancelled: "Stopped",
  timeout: "Timed out",
  orphaned: "Outcome unknown",
};
export const phaseNames = {
  running: "Running",
  graceful: "Waiting for graceful exit",
  forced: "Force stopped",
  finished: "Ended",
};
export function taskDuration(seconds, t = english) {
  const total = Math.max(0, Math.floor(seconds));
  if (total < 60) return t("{seconds} s", { seconds: total });
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor(total / 60) % 60;
  const remaining = total % 60;
  return [
    hours && t("{value} h", { value: hours }),
    minutes && t("{value} m", { value: minutes }),
    remaining && t("{seconds} s", { seconds: remaining }),
  ].filter(Boolean).slice(0, 2).join(" ");
}

export const age = (timestamp, t = english) =>
  timestamp == null
    ? t("No output yet")
    : t("{duration} ago", { duration: taskDuration((Date.now() - timestamp) / 1000, t) });
export const elapsed = (job, t = english) => {
  const start = job.run?.started_at ?? job.created_at;
  const end = job.run?.ended_at ?? Date.now();
  return taskDuration((end - start) / 1000, t);
};
const commandText = (spec) => spec?.kind === "shell" ? spec.script :
  [spec?.program, ...(spec?.args || [])].filter(Boolean).join(" ");
export const isWorkflow = (kind) => kind === "github_actions" || kind === "retired_observation";
export const command = (job, t = english) => {
  const spec = job?.command;
  if (spec?.kind === "agent") return [job.ai?.target?.binary?.tool, job.ai?.target?.model, job.ai?.target?.effort].filter(Boolean).join(" · ");
  if (spec?.kind === "remote") {
    return spec.remote?.intent?.kind === "launch"
      ? commandText(spec.remote.intent.spec.command)
      : t("Remote command unavailable for attached observation");
  }
  if (spec?.kind === "github_actions") {
    return `GitHub Actions ${spec.workflow.repository} · ${spec.workflow.run_id} / ${spec.workflow.attempt}`;
  }
  if ((spec?.kind ?? job?.command_kind) === "retired_observation") {
    return [taskType(job, t), spec?.pipeline?.repository, spec?.pipeline?.pipeline_number].filter(Boolean).join(" · ");
  }
  return spec ? commandText(spec) : job?.command_preview || "";
};

const basename = (path) => path?.replace(/[\\/]+$/, "").split(/[\\/]/).pop();
const shorten = (text, limit) => {
  const chars = Array.from(text);
  return chars.length > limit ? `${chars.slice(0, limit - 1).join("")}…` : text;
};
export const taskTypeNames = {
  local: "Local task",
  background_server: "Background server",
  remote: "Remote task",
  github_actions: "GitHub Actions",
  ai: "AI delegation",
  retired_observation: "Other (deprecated)",
};
export function taskType(job, t = english) {
  let type = job.task_type ?? job.command_kind ?? job.command?.kind;
  if (type === "exec" || type === "shell") type = job.background_server ? "background_server" : "local";
  if (type === "agent") type = "ai";
  return t(Object.hasOwn(taskTypeNames, type) ? taskTypeNames[type] : "Unknown task type");
}

export const allTypes = Object.keys(taskTypeNames);
export const allStatuses = Object.keys(names);
export const activeStatuses = allStatuses.filter(status => !terminal.has(status));

export function taskFilters(types, statuses) {
  const empty = !types.length || !statuses.length;
  const byType = types.length !== allTypes.length;
  const byStatus = statuses.length !== allStatuses.length;
  const hasInactive = statuses.some(status => terminal.has(status));
  return {
    empty,
    filtered: byType || byStatus,
    activeOnly: !empty && !hasInactive,
    revealInactive: byStatus && hasInactive,
    query: {
      ...(byType && { task_types: types }),
      ...(byStatus && { statuses }),
    },
  };
}

export function submittingSession(job, t = english) {
  if (!job.session) return t("No session");
  const { agent_kind, session_id } = job.origin || {};
  const agent = { codex_desktop: "ChatGPT Desktop", codex_cli: "Codex CLI", "claude-code": "Claude Code" };
  const name = Object.hasOwn(agent, agent_kind) ? agent[agent_kind] : agent_kind;
  return name && session_id ? `${name} · ${session_id}` : job.session;
}

export const taskTitle = (job, t = english) => {
  if (job?.title?.trim()) return job.title.trim();
  // Legacy jobs have no purpose label. This is only a command hint for display.
  const preview = command(job, t)?.trim() || "";
  const first = preview.split(/\r?\n/, 1)[0];
  const [program = "", ...args] = first.split(/\s+/);
  const name = basename(program);
  let hint = [name, ...args].join(" ");
  if (
    /^(?:python[\d.]*|node|ruby|perl|[a-z]*sh|pwsh|powershell)(?:\.exe)?$/i.test(name) &&
    (args.some((a) => /^-(?:[a-z]*c|e|Command|EncodedCommand)$/i.test(a)) ||
      args[0] === "-" || first.includes("<<"))
  ) {
    hint = t("{nameValue} script", { nameValue: name });
  } else if (
    /^(?:set|export|cd|printf|echo|for|while|if|trap)\b/.test(first) ||
    first.startsWith("#!")
  ) {
    hint = t("Shell script");
  } else {
    hint = hint.split(/\s*(?:&&|\|\||[;|]|<<)\s*/, 1)[0];
  }
  const project = basename(job?.cwd);
  return `${shorten(hint || t("Background task"), 48)}${project ? ` · ${shorten(project, 24)}` : ""}`;
};

export function ruleSummary(rule, t = english) {
  const condition = rule.condition;
  const cooldown = condition.cooldown_seconds;
  if (condition.kind === "remote_alert") {
    return t("Remote alerts for {rule} · {cooldown} s cooldown", {
      rule: condition.rule_id || t("All rules"), cooldown,
    });
  }
  if (condition.kind === "progress") {
    const trigger = condition.trigger;
    const label = trigger.kind === "stage"
      ? (trigger.stage ? t("Stage change {stage}", { stage: trigger.stage }) : t("Stage change"))
      : trigger.kind === "step"
        ? t("Every {every} steps", { every: trigger.every })
        : `${trigger.name} ${trigger.comparison} ${trigger.value}`;
    return t("{source} · {trigger} · {cooldown} s cooldown", { source: condition.source, trigger: label, cooldown });
  }
  if (condition.kind === "contains") return t("Output contains “{text}”", { text: condition.text });
  if (condition.kind === "no_output") return t("No output for {seconds} s", { seconds: condition.seconds });
  return t("Total runtime exceeds {seconds} s", { seconds: condition.seconds });
}

export const sessionNames = {
  running: "Running",
  manual_paused: "Manually paused",
  usage_limited: "Usage limit reached",
  completed: "Completed",
  awaiting_approval: "Awaiting approval",
  awaiting_input: "Awaiting input",
  goal_budget_limited: "Goal budget exhausted",
  blocked: "Blocked",
  failed: "Execution failed",
  idle: "Idle",
  unknown: "Status unknown",
};
export const resumeNames = {
  waiting: "Waiting for quota reset",
  submitting: "Submitting",
  verifying: "Verifying",
  succeeded: "Resumed",
  failed: "Resume failed",
  cancelled: "Cancelled",
  superseded: "Superseded by a newer interruption",
  attention: "Needs manual review",
};
export const quotaQueryNames = {
  ok: "Query successful",
  error: "Query failed",
  account_changed: "Account changed",
  pending: "Not yet queried",
};
export const windowLabel = (w, t = english) => {
  const mins = w.window_duration_mins;
  const span = mins == null ? "" : mins < 60 ? t("{mins} min", { mins }) : mins < 1440 ? t("{value} hr", { value: Math.round(mins / 60) }) : t("{value} d", { value: Math.round(mins / 1440) });
  const scope = w.limit_id && w.limit_id !== "default" ? w.limit_id : "";
  return [scope, w.label, span].filter(Boolean).join(" · ");
};
export const filterSessions = (sessions, { state = "all", workspace = "", mode = "all" }) =>
  (sessions || []).filter((s) =>
    (state === "all" || s.state === state) &&
    (mode === "all" || s.mode === mode) &&
    (!workspace || (s.cwd || "").toLowerCase().includes(workspace.toLowerCase())),
  );
export const bulkTargets = (sessions) =>
  (sessions || []).filter((s) => s.state === "usage_limited").slice(0, 64).map((s) => s.thread_id);

// Group registrations only when all three parts of the original chat match.
// An unbound task stays independent of any later notification destination.
export function groupTasks(jobs) {
  const groups = new Map();
  for (const job of jobs) {
    const o = job.origin;
    const key = o ? JSON.stringify([o.agent_kind, o.host_id, o.session_id]) : job.session || "";
    if (!groups.has(key)) groups.set(key, { key, jobs: [], active: 0, issues: 0 });
    const group = groups.get(key);
    group.jobs.push(job);
    if (!terminal.has(job.status)) group.active++;
    if (["failed", "timeout", "orphaned"].includes(job.status)) group.issues++;
  }
  return [...groups.values()];
}

export function selectableRuns(jobs) {
  return jobs.filter(job => job.job_id && job.run_id && !job.cancel_requested &&
    ["queued", "launching", "running"].includes(job.status));
}

export function selectedRuns(jobs, selection) {
  return selectableRuns(jobs).filter(job => selection.get(job.job_id) === job.run_id);
}

// Preserve FIFO within a scope and show running work above the queue.
export function taskOrder(a, b) {
  const rank = job => terminal.has(job.status) ? 2 : job.status === "queued" ? 1 : 0;
  return rank(a) - rank(b) || (a.status === "queued" ? a.sequence - b.sequence : b.sequence - a.sequence);
}

export function queueHint(job, t = english) {
  if (job.reconnecting) return t("Reconnecting…");
  if (job.status !== "queued" || !job.scheduling) return "";
  const { position, reason, scope } = job.scheduling;
  const messages = {
    dispatching: "Ready to start",
    reconnecting: "Reconnecting…",
    waiting_on_upstream: "Waiting for upstream task",
    pool_full: scope.startsWith("remote:") ? "Target at capacity" : "All slots in use",
    remote_full: "Remote total at capacity",
    ahead: "Earlier tasks first",
  };
  const target = scope.startsWith("remote:") ? scope.slice(7, 15) : "";
  const pos = position > 0 ? t("Queue position {position}", { position }) : "";
  return [target, pos, t(messages[reason])].filter(Boolean).join(" · ");
}

export const stopLimit = 100;
export function toggleRuns(chosen, runs) {
  const next = new Map(chosen.map(job => [job.job_id, job.run_id]));
  const clear = runs.every(j => next.get(j.job_id) === j.run_id);
  for (const j of runs) {
    if (clear) next.delete(j.job_id);
    else next.set(j.job_id, j.run_id);
  }
  return next.size <= stopLimit ? next : null;
}
