import React from "react";
import { pathLabels } from "../../paths.js";
import { useLocale } from "../../LocaleProvider.jsx";
import { formatBytesCompact, formatDurationCompact } from "../../insights.js";
import { toolName } from "../../ai.js";
import { Fact, FolderPath, Loading, Path, Paths, QueryState, useData, useDebounced } from "./Shared.jsx";

function triggerDescriptions(tr, t, intervalOnly) {
  const parts = [];
  const turns = tr.min_new_turns || 1;
  const turnCount = turns === 1 ? t("one new turn") : t("at least {count} new turns", { count: turns });
  if (intervalOnly) parts.push(turnCount);
  else if (tr.schedule_interval_min) parts.push(t("{turns} (at most once every {duration})",
    { turns: turnCount, duration: formatDurationCompact(tr.schedule_interval_min * 60, t) }));
  if (tr.min_idle_sec) parts.push(t("{turns} followed by {duration} of inactivity",
    { turns: turnCount, duration: formatDurationCompact(tr.min_idle_sec, t) }));
  if (!tr.min_idle_sec && !tr.schedule_interval_min && tr.min_new_turns) parts.push(turnCount);
  if (tr.repeated_failure_threshold) parts.push(t("the same command type fails {count} times", { count: tr.repeated_failure_threshold }));
  if (tr.steering_patterns?.length) {
    const words = tr.steering_patterns.join(" / ");
    parts.push(tr.min_steering_matches > 1
      ? t("{count} user messages contain any of these phrases — {words}", { count: tr.min_steering_matches, words })
      : t("one of your messages contains any of these phrases — {words}", { words }));
  }
  if (tr.compaction_threshold) parts.push(tr.compaction_threshold === 1
    ? t("one context compaction") : t("{count} context compactions", { count: tr.compaction_threshold }));
  if (tr.sleep_poll_threshold) parts.push(t("{count} waits or polls", { count: tr.sleep_poll_threshold }));
  if (tr.todo_max_checked) parts.push(t("at least {count} completed items in TODO.md", { count: tr.todo_max_checked }));
  if (tr.todo_max_bytes) parts.push(t("TODO.md reaches {size}", { size: formatBytesCompact(tr.todo_max_bytes) }));
  return parts;
}

function MatchingSessions({ rule }) {
  const { t } = useLocale();
  const { scope_mode, scope_paths } = rule;
  const key = JSON.stringify([scope_mode, scope_paths]);
  const stable = useDebounced(key);
  const match = useData({ op: "preview_rule_scope", scope_mode, scope_paths }, { enabled: stable === key });
  const rows = match.data?.sessions;
  if (key !== stable || match.loading) return <Loading>{t("Checking recent sessions…")}</Loading>;
  if (match.error) return <QueryState query={match} />;
  if (!rows.length) return <span className="rv-warning">{t("No recent matches. The rule will wait for a session in scope.")}</span>;
  const folders = pathLabels(rows.map(session => session.cwd));
  return <details className="rv-matches">
    <summary>{t("Recent matches · {count}", { count: rows.length })}</summary>
    <ul>
      {rows.map((session, i) => <li key={i}>
        <strong>{session.name?.trim() || t("Untitled session")}</strong>
        <FolderPath path={session.cwd} name={folders[i]} />
      </li>)}
    </ul>
  </details>;
}

function Scope({ rule, preview, compact }) {
  const { t } = useLocale();
  const global = rule.scope_mode === "global";
  if (!global && !rule.scope_paths?.length) return <span className="rv-warning">{t("Select at least one project folder.")}</span>;
  return <>
    <div>{global ? t("All recent sessions")
      : rule.scope_mode === "allowlist" ? t("Only sessions in the folders below and their subfolders")
      : t("Recent sessions outside the folders below and their subfolders")}</div>
    {!global && (compact && rule.scope_paths.length === 1 ? <FolderPath path={rule.scope_paths[0]} /> : <Paths paths={rule.scope_paths} />)}
    {preview ? <MatchingSessions rule={rule} /> : rule.matching_sessions != null &&
      <div className={rule.matching_sessions ? "rv-muted" : "rv-warning"}>
        {rule.matching_sessions ? t("Recent matches · {count}", { count: rule.matching_sessions })
          : t("No recent matches. The rule will wait for a session in scope.")}
      </div>}
  </>;
}

function AutomaticAccess({ rule, targets }) {
  const { t } = useLocale();
  const target = rule.distill_target?.target || {};
  const legacy = rule.include_project == null && !rule.target_ids?.length;
  const selected = (rule.target_ids || []).map(id => targets.find(d => d.id === id && d.enabled));
  return <>
    <Fact label={t("AI tool and model")}>{[toolName(target.tool, t), target.model || rule.distill_target?.preference || t("Choose a model")].filter(Boolean).join(" · ")}</Fact>
    <Fact label={t("Document sources")}>
      {legacy ? <div className="rv-warning">{t("This existing rule includes matching projects and every enabled shared docs and skills folder, including future additions.")}</div>
        : rule.include_project && <div>{t("Include the project detected for each session.")}</div>}
      {!legacy && !rule.include_project && !selected.length && <span className="rv-warning">{t("Choose the project or at least one other folder.")}</span>}
      {selected.map((dir, i) => <div key={i}>{dir ? <Path path={dir.root_path} /> : <span className="rv-warning">{t("Folder unavailable")}</span>}</div>)}
      {rule.include_project != null && selected.some(dir => dir?.kind === "doc_root") && <div>{t("Shared docs include Markdown here and in docs.")}</div>}
      {rule.include_project != null && selected.some(dir => dir?.kind === "skill_root") && <div>{t("Skills include SKILL.md and Markdown references.")}</div>}
    </Fact>
    <Fact label={t("Shared with AI")}>
      <ul className="rv-list">
        <li>{t("Message excerpts, commands and related tasks")}</li>
        <li>{t("File activity, folder paths and document copies")}</li>
        <li>{t("Previous suggestions and reasons for ignoring them")}</li>
      </ul>
    </Fact>
    <Fact label={t("AI usage")}>{rule.max_runs_per_day === 1 ? t("At most one AI run in any 24 hours.") : t("Up to {count} AI runs per rolling 24 hours.", { count: rule.max_runs_per_day })}</Fact>
    {rule.min_quota_pct > 0 && <Fact label={t("Quota check")}>
      <div>{t("Skip AI below {pct}% remaining quota.", { pct: rule.min_quota_pct })}</div>
      <div>{t("If the quota is unknown, AI can still run.")}</div>
    </Fact>}
  </>;
}

export function RuleSummary({ rule, targets, preview = false, compact = false, aiPreview }) {
  const { t } = useLocale();
  const ai = rule.action_mode === "auto_distill";
  const tr = rule.triggers;
  const intervalOnly = !!tr.schedule_interval_min && Object.entries(tr).every(([key, value]) =>
    ["schedule_interval_min", "min_new_turns"].includes(key) || (Array.isArray(value) ? !value.length : !value));
  const conditions = triggerDescriptions(tr, t, intervalOnly);
  const time = formatDurationCompact(Math.max(rule.cooldown_sec, intervalOnly ? tr.schedule_interval_min * 60 : 0), t);
  return <div className="rv-rule-summary">
    <dl className="rv-facts">
      <Fact label={t("Session scope")}><Scope rule={rule} preview={preview} compact={compact} /></Fact>
      <Fact label={conditions.length > 1 ? t("Any one condition") : t("Trigger")}>
        {conditions.length > 1 ? <ul className="rv-list">{conditions.map((text, i) => <li key={i}>{text}</li>)}</ul>
          : conditions[0] || t("Add a condition to see when this rule will run.")}
      </Fact>
      <Fact label={t("Frequency")}>{t("At most once every {time} across all matching sessions.", { time })}</Fact>
      <Fact label={t("Result")}>{ai ? t("Local summary and AI suggestions · may use quota")
        : t("Local summary. No AI or quota used.")}</Fact>
    </dl>
    {ai && !compact && <section className="rv-rule-access">
      <h4 ref={aiPreview} tabIndex={-1}>{t("Automatic AI access")}</h4>
      <dl className="rv-facts"><AutomaticAccess rule={rule} targets={targets} /></dl>
    </section>}
    {ai && compact && <details>
      <summary>{t("AI access and quota limits")}</summary>
      <dl className="rv-facts"><AutomaticAccess rule={rule} targets={targets} /></dl>
    </details>}
  </div>;
}
