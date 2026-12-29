import React, { useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { buildPolicyPayload, emptyPolicyForm, formatBytesCompact, formatDurationCompact, parseLines, policyToForm } from "../../insights.js";
import { toolName } from "../../ai.js";
import { Dialog, FolderButton, JumpLink, Pager, Path, Paths, Problem, QueryState, Search, useAction, useDebounced, useDesk, usePage } from "./Shared.jsx";
import { DirectoryChoices } from "./Directories.jsx";
import { ModelPicker, useModel } from "./Model.jsx";

export const templates = [
  { id: "daily", title: "Daily summary", description: "Summarize new conversations at most once every 24 hours.",
    fields: { schedule_interval_min: "1440", min_new_turns: "1" } },
  { id: "failures", title: "Repeated command failures", description: "Look for a command that failed three times in one session.",
    fields: { repeated_failure_threshold: "3" } },
  { id: "reminders", title: "Repeated reminders", description: "Look for two messages with phrases you often use to correct Codex.",
    fields: { min_steering_matches: "2" } },
  { id: "custom", title: "Custom rule", description: "Choose your own timing, keywords or activity thresholds.",
    fields: { min_new_turns: "3" } },
];

const conditions = {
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

function simpleTemplate(tr) {
  const active = Object.keys(tr).filter(key => Array.isArray(tr[key]) ? tr[key].length : !!tr[key]);
  if (["1440", "720", "10080"].includes(String(tr.schedule_interval_min))
    && active.every(k => ["schedule_interval_min", "min_new_turns"].includes(k))) return "daily";
  if (active.length === 1 && tr.repeated_failure_threshold) return "failures";
  if (tr.steering_patterns?.length && active.every(k => ["steering_patterns", "min_steering_matches"].includes(k))) return "reminders";
  return "custom";
}

function triggerText(tr, t) {
  const parts = [];
  const turns = tr.min_new_turns || 1;
  const turnCount = turns === 1 ? t("one new turn") : t("at least {count} new turns", { count: turns });
  if (tr.schedule_interval_min) parts.push(t("{turns} (at most once every {duration})",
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
  return parts.join(t(" or "));
}

export function RuleSummary({ rule, targets }) {
  const { t } = useLocale();
  const ai = rule.action_mode === "auto_distill";
  const target = rule.distill_target?.target || {};
  const global = rule.scope_mode === "global";
  const scope = global ? t("All recent sessions")
    : rule.scope_mode === "allowlist" ? t("Only sessions in the folders below and their subfolders")
    : t("Recent sessions outside the folders below and their subfolders");
  const daily = simpleTemplate(rule.triggers) === "daily" && (rule.triggers.min_new_turns || 1) === 1;
  const content = triggerText(rule.triggers, t);
  const time = formatDurationCompact(Math.max(rule.cooldown_sec, daily ? rule.triggers.schedule_interval_min * 60 : 0), t);
  const legacy = rule.include_project == null && !rule.target_ids?.length;
  const selected = (rule.target_ids || []).map(id => targets.find(d => d.id === id && d.enabled)?.root_path || t("Folder unavailable"));
  return <div className="rv-rule-summary rv-stack tight">
    <strong>{scope}</strong>
    {!global && <Paths paths={rule.scope_paths} />}
    {rule.matching_sessions != null && <p className={rule.matching_sessions ? "rv-muted" : "rv-warning"}>{rule.matching_sessions
      ? t("Recent sessions in scope · {count}", { count: rule.matching_sessions })
      : t("No recent sessions in scope. This rule will wait for a matching session.")}</p>}
    {daily ? <p>{ai
      ? t("When a session has a new turn, this rule can save a summary and request AI suggestions at most once every {time} across all selected sessions.", { time })
      : t("When a session has a new turn, this rule can save one local summary every {time} across all selected sessions. No AI or quota used.", { time })}</p> : <>
      <p>{content
        ? ai ? t("For each active session, save a summary and request AI suggestions on any match below.")
          : t("For each active session, save a local summary on any match below. No AI or quota used.")
        : t("Add a condition to see when this rule will run.")}</p>
      {content && <p>{content}</p>}
      <p>{t("This rule waits at least {time} between summaries, across all matching sessions.", { time })}</p>
    </>}
    {ai && <>
      <strong>{[toolName(target.tool, t), target.model || rule.distill_target?.preference || t("Choose a model")].filter(Boolean).join(" · ")}</strong>
      <p>{rule.max_runs_per_day === 1 ? t("At most one AI run in any 24 hours.") : t("Up to {count} AI runs per rolling 24 hours.", { count: rule.max_runs_per_day })}
        {rule.min_quota_pct > 0 && " " + t("Skip AI if known remaining quota is below {pct}%. Unknown quota does not stop a run.", { pct: rule.min_quota_pct })}
      </p>
      {legacy ? <p className="rv-warning">{t("This existing rule includes matching projects and every enabled shared docs and skills folder, including future additions.")}</p>
        : rule.include_project && <p>{t("Include the project detected for each session.")}</p>}
      {selected.length > 0 && <Paths paths={selected} />}
      {rule.include_project != null && selected.length > 0 && <p>{t("Shared docs include Markdown here and in docs. Skills include SKILL.md and Markdown references.")}</p>}
      <p>{t("AI may receive excerpts, project and Relay activity, folder paths, document copies and earlier suggestions including ignore reasons. It may use quota but cannot approve edits.")}</p>
    </>}
  </div>;
}

function ProjectScope({ form, patch }) {
  const { t } = useLocale();
  const { workspace, session } = useDesk();
  const [search, setSearch] = useState(""), [offset, setOffset] = useState(0);
  const query = useDebounced(search);
  const page = usePage("sessions", { query }, offset, 12);
  const selected = parseLines(form.scope_paths);
  const choices = [...new Set([session?.cwd, ...workspace.targets.filter(r => r.kind === "project" && r.enabled).map(r => r.root_path),
    ...(page.data?.items || []).map(r => r.cwd)].filter(Boolean))].filter(path => path.toLowerCase().includes(search.toLowerCase())
      || page.data?.items.some(s => s.cwd === path && s.name.toLowerCase().includes(search.toLowerCase())));
  function add(path) {
    patch({ scope_paths: [...new Set([...selected, path])].join("\n") });
  }
  return <div className="rv-stack tight">
    <label>{t("Which sessions?")}
      <select value={form.scope_mode} onChange={e => patch({ scope_mode: e.target.value })}>
        <option value="allowlist">{t("Only selected projects")}</option>
        <option value="global">{t("All recent sessions")}</option>
        <option value="denylist">{t("All except selected projects")}</option>
      </select>
    </label>
    {form.scope_mode !== "global" && <>
      {selected.map(path => <div className="rv-between" key={path}><Path path={path} />
        <button type="button" className="rv-link" onClick={() => patch({ scope_paths: selected.filter(p => p !== path).join("\n") })}>{t("Remove from selection")}</button>
      </div>)}
      <details open={!selected.length || undefined}>
        <summary>{t("Choose project folders")}</summary>
        <Search label={t("Search by session title or project")} value={search} onChange={v => { setSearch(v); setOffset(0); }} />
        <QueryState query={page} />
        <div className="rv-choices">
          {choices.filter(path => !selected.includes(path)).map(path =>
            <button key={path} type="button" className="rv-link" onClick={() => add(path)}>+ <Path path={path} /></button>)}
        </div>
        <Pager data={page.data} onChange={setOffset} />
        <FolderButton onPick={add} />
        <label>{t("Full folder paths, one per line")}
          <textarea value={form.scope_paths} rows={2} onChange={e => patch({ scope_paths: e.target.value })} />
        </label>
      </details>
    </>}
    <p className="rv-muted">{t("With Relay running and Codex connected, checks cover up to the 25 most recent local sessions with a folder and activity in the last 7 days.")}</p>
  </div>;
}

function Conditions({ form, patch, simple }) {
  const { t } = useLocale();
  function number(key, required = false) {
    const [label, min, max] = conditions[key];
    return <label key={key}>{t(label)}
      <input type="number" value={form[key]} min={min} max={max} required={required} placeholder={min + "–" + max}
        onChange={e => patch({ [key]: e.target.value })} />
      {form[key] && (Number(form[key]) < min || Number(form[key]) > max || !Number.isInteger(Number(form[key]))) &&
        <span className="rv-warning">{t("Enter a whole number from {min} to {max}.", { min, max })}</span>}
    </label>;
  }
  const keywords = <div className="rv-stack tight">
    <label>{t("Phrases in your messages, one per line")}
      <textarea value={form.steering_patterns} rows={3} required={simple === "reminders"} onChange={e => patch({ steering_patterns: e.target.value })} />
    </label>
    <p className="rv-muted">{t("Up to 16 phrases. A message counts once even if it matches several phrases.")}</p>
    {number("min_steering_matches", simple === "reminders")}
  </div>;
  return <div className="rv-stack tight">
    <h3>{t("When should it run?")}</h3>
    {simple === "daily" && <label>{t("When there are new turns")}
      <select value={form.schedule_interval_min} onChange={e => patch({ schedule_interval_min: e.target.value })}>
        <option value="1440">{t("Once a day")}</option>
        <option value="720">{t("Every 12 hours")}</option>
        <option value="10080">{t("Once a week")}</option>
      </select>
    </label>}
    {simple === "failures" && number("repeated_failure_threshold", true)}
    {simple === "reminders" && keywords}
    <details open={simple === "custom" || undefined}>
      <summary>{t("More conditions")}</summary>
      <p>{t("Any one condition can trigger a summary. New turns set the minimum for interval and idle checks, or can trigger a summary alone if both are blank. Clear an option to turn it off.")}</p>
      <div className="rv-fields">
        {Object.keys(conditions).filter(key => key !== "min_steering_matches"
          && !(key === "schedule_interval_min" && simple === "daily")
          && !(key === "repeated_failure_threshold" && simple === "failures")).map(key => number(key))}
      </div>
      {simple !== "reminders" && keywords}
    </details>
  </div>;
}

function initialForm(rule, template, session, targets, t) {
  if (rule) {
    const legacy = rule.include_project == null && !rule.target_ids.length;
    const saved = policyToForm(rule);
    if (saved.steering_patterns && !saved.min_steering_matches) saved.min_steering_matches = "1";
    return { ...saved, include_project: rule.include_project ?? legacy,
      target_ids: legacy ? targets.filter(item => item.enabled && item.kind !== "project").map(item => item.id) : rule.target_ids };
  }
  const form = { ...emptyPolicyForm(), name: t(template.title), ...template.fields, include_project: true };
  if (template.id === "reminders") form.steering_patterns = t("please remember|do not|I already said").split("|").join("\n");
  if (session?.cwd) { form.scope_mode = "allowlist"; form.scope_paths = session.cwd; }
  return form;
}

export function RuleEditor({ rule, template }) {
  const { t } = useLocale();
  const { workspace, session, close, notify } = useDesk();
  const action = useAction();
  const [form, setForm] = useState(() => initialForm(rule, template, session, workspace.targets, t));
  const preview = useRef(null);
  const simple = template?.id || simpleTemplate(rule.triggers);
  const [consent, setConsent] = useState("");
  const patch = next => {
    setForm(prev => {
      if (next.schedule_interval_min && simple === "daily") {
        const names = { "1440": t("Daily summary"), "720": t("Twice-daily summary"), "10080": t("Weekly summary") };
        if (names[prev.schedule_interval_min] === prev.name) next = { ...next, name: names[next.schedule_interval_min] };
      }
      return { ...prev, ...next };
    });
    setConsent("");
    action.clear();
  };
  const ai = form.action_mode === "auto_distill";
  const model = useModel({ enabled: ai, initial: rule?.distill_target?.target || {} });
  const policy = buildPolicyPayload({ ...form, enabled: false, authorize_auto_distill: false,
    scope_paths: form.scope_mode === "global" ? "" : form.scope_paths,
    distill_tool: model.target.tool, distill_model: model.target.model, distill_instance: model.target.instance, distill_effort: model.target.effort, distill_preference: "",
  });
  const key = JSON.stringify([policy, form.include_project]);
  const authorized = consent === key && model.ready;
  const enc = new TextEncoder();
  const badKeywords = policy.triggers.steering_patterns?.some(word => enc.encode(word).length < 2 || enc.encode(word).length > 120);
  const issue = !form.name.trim() || enc.encode(form.name.trim()).length > 120 ? t("Give this rule a short name (up to 120 bytes).")
    : policy.scope_mode !== "global" && !policy.scope_paths.length ? t("Select at least one project folder.")
    : !Object.keys(policy.triggers).length ? t("Choose at least one condition.")
    : badKeywords || policy.triggers.steering_patterns?.length > 16 ? t("Use at most 16 phrases, each 2–120 bytes.")
    : form.min_steering_matches && !policy.triggers.steering_patterns?.length ? t("Enter phrases to match or clear the message count.")
    : ai && !form.include_project && !form.target_ids.length ? t("Choose the project or at least one other folder.")
    : ai && form.target_ids.some(id => !workspace.targets.some(d => d.id === id && d.enabled)) ? t("Enable or remove unavailable folders.")
    : ai && !model.ready ? t("Choose an available tool and model.") : null;
  function save(e) {
    e.preventDefault();
    if (issue || ai && !authorized) return;
    action.run({ op: "save_rule", policy: { ...policy, authorize_auto_distill: ai && authorized },
      include_project: form.include_project, updated_at: rule?.updated_at }, () => {
      close();
      notify("Rule saved and off. Review its settings below, then enable it when ready.");
    });
  }
  return <Dialog title={rule ? t("Edit rule") : t("Create rule")} busy={action.busy}
    footer={<>
      <div className="rv-confirm-meta">
        {issue && <span role="status" className="rv-warning">{issue}</span>}
        <JumpLink target={preview}>{ai && !authorized ? t("Review automatic AI access") : t("Preview this rule")}</JumpLink>
      </div>
      <button form="rv-rule" type="submit" className="button primary" disabled={action.busy || !!issue || ai && !authorized}>
      {action.busy ? t("Saving…") : t("Save as disabled")}
    </button></>}>
    {rule?.enabled && <p className="rv-note warn">{t("Saving stops future runs and resets the rule’s activity tracking. Tasks already submitted continue.")}</p>}
    {rule?.include_project == null && rule && <p className="rv-note warn">{t("After saving, only new activity will count when enabled. For AI analysis, check the selected folders. Future shared folders will need to be selected separately.")}</p>}
    <form id="rv-rule" onSubmit={save}>
      <fieldset className="rv-stack" disabled={action.busy}>
        <label>{t("Rule name")}<input required value={form.name} onChange={e => patch({ name: e.target.value })} /></label>
        <ProjectScope form={form} patch={patch} />
        <Conditions form={form} patch={patch} simple={simple} />
        <label>{t("What should it produce?")}
          <select value={form.action_mode} onChange={e => patch({ action_mode: e.target.value })}>
            <option value="digest_only">{t("Local summaries only · no AI")}</option>
            <option value="auto_distill">{t("Local summaries and AI suggestions")}</option>
          </select>
        </label>
        {ai && <>
          <ModelPicker model={model} onChange={() => setConsent("")} />
          <label className="rv-check"><input type="checkbox" checked={form.include_project} onChange={e => patch({ include_project: e.target.checked })} />
            {t("Use each session’s detected project")}
          </label>
          <DirectoryChoices values={form.target_ids} onChange={target_ids => patch({ target_ids })} />
          <label>{t("Maximum AI runs per 24 hours")}
            <input type="number" min="1" max="100" required value={form.max_runs_per_day} onChange={e => patch({ max_runs_per_day: e.target.value })} />
          </label>
        </>}
        <details>
          <summary>{t("Frequency and limits")}</summary>
          <div className="rv-fields">
            <label>{t("Minimum seconds between summaries (60–604,800)")}
              <input required type="number" min="60" max="604800" value={form.cooldown_sec} onChange={e => patch({ cooldown_sec: e.target.value })} />
            </label>
            {ai && <>
              <label>{t("Keep this much quota if known (0–95%)")}
                <input required type="number" min="0" max="95" value={form.min_quota_pct} onChange={e => patch({ min_quota_pct: e.target.value })} />
              </label>
              <label>{t("Maximum run time in seconds (30–1,800)")}
                <input required type="number" min="30" max="1800" value={form.distill_timeout} onChange={e => patch({ distill_timeout: e.target.value })} />
              </label>
            </>}
          </div>
        </details>
        <div className="rv-note">
          <h3 ref={preview} tabIndex={-1}>{t("What happens after you enable it")}</h3>
          <RuleSummary rule={{ ...policy, include_project: form.include_project }} targets={workspace.targets} />
          <p>{t("Only new activity counts. Saving alone starts nothing. Rules never edit files.")}</p>
        </div>
        {ai && <label className="rv-check"><input type="checkbox" disabled={!!issue} checked={authorized} onChange={e => setConsent(e.target.checked ? key : "")} />
          {t("When enabled, I authorize automatic sharing of the material above with this AI tool and use of my quota.")}
        </label>}
      </fieldset>
    </form>
    <Problem error={action.error} action />
  </Dialog>;
}
