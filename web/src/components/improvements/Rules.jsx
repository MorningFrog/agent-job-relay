import React, { useRef, useState } from "react";
import { pathLabels } from "../../paths.js";
import { useLocale } from "../../LocaleProvider.jsx";
import { conditions, limits, prepareRule, requiredNumber, validNumber } from "./ruleForm.js";
import { emptyPolicyForm, parseLines, policyToForm } from "../../insights.js";
import { RuleSummary } from "./RulePreview.jsx";
import { Icon } from "../Icons.jsx";
import { Dialog, FolderButton, FolderPath, JumpLink, Pager, Path, Problem, QueryState, Search, useAction, useDebounced, useDesk, usePage } from "./Shared.jsx";
import { DirectoryChoices } from "./Directories.jsx";
import { ModelPicker, useModel } from "./Model.jsx";

export const templates = [
  { id: "daily", title: "Daily summary", description: "Summarize new conversations at most once every 24 hours.",
    fields: { schedule_interval_min: "1440", min_new_turns: "1" } },
  { id: "failures", title: "Repeated command failures", description: "Summarize after three failures of the same command type in one session.",
    fields: { repeated_failure_threshold: "3" } },
  { id: "reminders", title: "Repeated reminders", description: "Look for two messages with phrases you often use to correct Codex.",
    fields: { min_steering_matches: "2" } },
  { id: "custom", title: "Custom rule", description: "Choose your own timing, keywords or activity thresholds.",
    fields: { min_new_turns: "3" } },
];

function RuleNumber({ field, form, patch, simple }) {
  const { t } = useLocale();
  const [label, min, max] = conditions[field] || limits[field];
  const invalid = !validNumber(field, form, simple);
  return <label>{t(label)}
    <input type="number" value={form[field]} min={min} max={max} required={requiredNumber(field, simple)}
      placeholder={min + "–" + max} aria-invalid={invalid} onChange={e => patch({ [field]: e.target.value })} />
    {invalid && <span className="rv-warning">{t("Enter a whole number from {min} to {max}.", { min, max })}</span>}
  </label>;
}

function simpleTemplate(tr) {
  const active = Object.keys(tr).filter(key => Array.isArray(tr[key]) ? tr[key].length : !!tr[key]);
  if (["1440", "720", "10080"].includes(String(tr.schedule_interval_min))
    && active.every(k => ["schedule_interval_min", "min_new_turns"].includes(k))) return "daily";
  if (active.length === 1 && tr.repeated_failure_threshold) return "failures";
  if (tr.steering_patterns?.length && active.every(k => ["steering_patterns", "min_steering_matches"].includes(k))) return "reminders";
  return "custom";
}

function ProjectScope({ form, patch }) {
  const { t } = useLocale();
  const { workspace, session } = useDesk();
  const [search, setSearch] = useState(""), [offset, setOffset] = useState(0);
  const query = useDebounced(search);
  const page = usePage("sessions", { query }, offset, 12);
  const selected = [...new Set(parseLines(form.scope_paths))];
  const folderNames = pathLabels(selected);
  const picker = useRef(null);
  const [choosing, setChoosing] = useState(!selected.length);
  function remove(path) {
    patch({ scope_paths: selected.filter(p => p !== path).join("\n") });
    if (selected.length === 1) setChoosing(true);
    picker.current.querySelector("summary").focus();
  }
  const choices = [...new Set([session?.cwd, ...workspace.targets.filter(r => r.kind === "project" && r.enabled).map(r => r.root_path),
    ...(page.data?.items || []).map(r => r.cwd)].filter(Boolean))].filter(path => path.toLowerCase().includes(search.toLowerCase())
      || page.data?.items.some(s => s.cwd === path && s.name.toLowerCase().includes(search.toLowerCase())));
  const choicesToAdd = choices.filter(path => !selected.includes(path));
  function add(path) {
    patch({ scope_paths: [...new Set([...selected, path])].join("\n") });
  }
  return <div className="rv-stack tight">
    <label>{t("Which sessions?")}
      <select value={form.scope_mode} onChange={e => {
        if (!selected.length) setChoosing(true);
        patch({ scope_mode: e.target.value });
      }}>
        <option value="allowlist">{t("Only selected projects")}</option>
        <option value="global">{t("All recent sessions")}</option>
        <option value="denylist">{t("All except selected projects")}</option>
      </select>
    </label>
    {form.scope_mode !== "global" && <>
      {selected.map((path, i) => <div className="rv-between rv-selected-project" key={path}><FolderPath path={path} name={folderNames[i]} />
        <button type="button" className="rv-link" aria-label={t("Remove {folder} from selection", { folder: folderNames[i] })} onClick={() => remove(path)}>{t("Remove")}</button>
      </div>)}
      <details ref={picker} open={choosing} onToggle={e => setChoosing(e.currentTarget.open)}>
        <summary>{t("Choose project folders")}</summary>
        <Search label={t("Search by session title or project")} value={search} onChange={v => { setSearch(v); setOffset(0); }} />
        <QueryState query={page} />
        <div className="rv-choices">
          {choicesToAdd.map(path =>
            <button key={path} type="button" className="rv-link" onClick={() => add(path)}><Icon name="plus" size={16} /> <Path path={path} /></button>)}
          {!page.loading && !page.error && !choicesToAdd.length && search && <p className="rv-muted">{t("No other folders match. Clear the search or choose a folder on this computer.")}</p>}
        </div>
        <Pager data={page.data} onChange={setOffset} />
        <FolderButton onPick={add} />
        <details>
          <summary>{t("Enter folder paths manually")}</summary>
          <label>{t("Full folder paths, one per line")}
            <textarea value={form.scope_paths} rows={2} onChange={e => patch({ scope_paths: e.target.value })} />
          </label>
        </details>
      </details>
    </>}
    <p className="rv-muted">{t("Checks up to 25 recent sessions with a folder and activity in the last 7 days.")}</p>
  </div>;
}

function Conditions({ form, patch, simple }) {
  const { t } = useLocale();
  const number = field => <RuleNumber key={field} field={field} form={form} patch={patch} simple={simple} />;
  const keywords = <div className="rv-stack tight">
    <label>{t("Phrases in your messages, one per line")}
      <textarea value={form.steering_patterns} rows={3} required={simple === "reminders"} onChange={e => patch({ steering_patterns: e.target.value })} />
    </label>
    <p className="rv-muted">{t("Up to 16 phrases. A message counts once even if it matches several phrases.")}</p>
    {number("min_steering_matches")}
  </div>;
  return <div className="rv-stack tight">
    {simple === "daily" && <label>{t("When there are new turns")}
      <select value={form.schedule_interval_min} onChange={e => patch({ schedule_interval_min: e.target.value })}>
        <option value="1440">{t("Once a day")}</option>
        <option value="720">{t("Every 12 hours")}</option>
        <option value="10080">{t("Once a week")}</option>
      </select>
    </label>}
    {simple === "failures" && number("repeated_failure_threshold")}
    {simple === "reminders" && keywords}
    <details open={simple === "custom" || undefined}>
      <summary>{simple === "custom" ? t("When should it run?") : t("More conditions")}</summary>
      <p>{t("Any condition can trigger a summary. Leave a field blank to turn it off.")}</p>
      <p>{form.schedule_interval_min || form.min_idle_sec
        ? t("Interval and idle checks also require the minimum number of new turns.")
        : t("With no interval or idle check, new turns alone can trigger a summary.")}</p>
      <div className="rv-fields">
        {Object.keys(conditions).filter(key => key !== "min_steering_matches"
          && !(key === "schedule_interval_min" && simple === "daily")
          && !(key === "repeated_failure_threshold" && simple === "failures")).map(number)}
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
  const aiPreview = useRef(null);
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
  const { policy, issue, canPreview } = prepareRule(form, simple, model, workspace.targets, t);
  const key = JSON.stringify([policy, form.include_project]);
  const authorized = consent === key && model.ready;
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
        {canPreview && <JumpLink target={ai && !authorized && !issue ? aiPreview : preview}>
          {ai && !authorized && !issue ? t("Review automatic AI access") : t("Preview this rule")}
        </JumpLink>}
      </div>
      <button form="rv-rule" type="submit" className="button primary" disabled={action.busy || !!issue || ai && !authorized}>
        {action.busy ? t("Saving…") : rule?.enabled ? t("Save and turn off") : t("Save without enabling")}
      </button></>}>
    {rule?.enabled && <div className="rv-note warn">
      <strong>{t("Saving turns this rule off and restarts activity tracking.")}</strong>
      <p>{t("Tasks already submitted keep running.")}</p>
    </div>}
    {rule?.include_project == null && rule && <div className="rv-note warn">
      <strong>{t("After saving, only activity after the next activation counts.")}</strong>
      {ai && <p>{t("Review the selected folders. New shared folders will need to be selected separately.")}</p>}
    </div>}
    <form id="rv-rule" className="rv-rule-form" onSubmit={save}>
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
          <RuleNumber field="max_runs_per_day" form={form} patch={patch} />
        </>}
        <details>
          <summary>{t("Frequency and limits")}</summary>
          <div className="rv-fields">
            <RuleNumber field="cooldown_sec" form={form} patch={patch} />
            {ai && <>
              <RuleNumber field="min_quota_pct" form={form} patch={patch} />
              <RuleNumber field="distill_timeout" form={form} patch={patch} />
            </>}
          </div>
        </details>
      </fieldset>
      <fieldset disabled={action.busy} className="rv-rule-preview rv-stack">
        <h3 ref={preview} tabIndex={-1}>{t("What happens after you enable it")}</h3>
        {!canPreview ? <p className="rv-warning">{issue}</p>
          : <RuleSummary rule={{ ...policy, include_project: form.include_project }} targets={workspace.targets} preview aiPreview={aiPreview} />}
        <div className="rv-row rv-safety">
          <Icon name="shield" size={18} />
          <span>{t("New activity only")}</span>
          <span>{t("No file edits")}</span>
        </div>
        {ai && <label className="rv-check rv-consent"><input type="checkbox" disabled={!!issue} checked={authorized} onChange={e => setConsent(e.target.checked ? key : "")} />
          {t("When enabled, I authorize automatic sharing of the material above with this AI tool and use of my quota.")}
        </label>}
      </fieldset>
    </form>
    <Problem error={action.error} action />
  </Dialog>;
}
