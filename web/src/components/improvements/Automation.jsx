import React from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { Badge, Dialog, Problem, useAction, useDesk } from "./Shared.jsx";
import { RuleEditor, RuleSummary, templates } from "./Rules.jsx";

function RuleAction({ rule, remove }) {
  const { t } = useLocale();
  const { workspace, close, notify } = useDesk();
  const action = useAction();
  const ai = rule.action_mode === "auto_distill";
  const label = remove ? t("Delete rule") : ai ? t("Enable automatic AI analysis") : t("Enable local summaries");
  const submit = () => action.run(remove ? { op: "delete_policy", id: rule.id }
    : { op: "set_rule_enabled", id: rule.id, updated_at: rule.updated_at, enabled: true }, () => {
    close();
    notify(remove ? "Rule deleted. Previous results are still available." : "Rule enabled. Look for results in Analysis history.");
  });
  return <Dialog title={label} busy={action.busy} footer={<button className="button primary" type="button" disabled={action.busy} onClick={submit}>{label}</button>}>
    <h3>{rule.name}</h3>
    {remove ? <p>{t("Delete this rule permanently? Previously saved summaries, suggestions and tasks will remain. Submitted tasks continue.")}</p> : <>
      <RuleSummary rule={rule} targets={workspace.targets} />
      <p className="rv-note">{t("Only new activity counts from now on. Turning this rule off stops future runs. Already submitted tasks continue.")}</p>
    </>}
    <Problem action error={action.error} />
  </Dialog>;
}

function Rule({ rule }) {
  const { t, date } = useLocale();
  const { workspace, show, notify } = useDesk();
  const action = useAction();
  const ai = rule.action_mode === "auto_distill";
  const missing = ai && rule.target_ids.some(id => !workspace.targets.some(d => d.id === id && d.enabled));
  const disable = () => action.run({ op: "set_rule_enabled", id: rule.id, updated_at: rule.updated_at, enabled: false },
    () => notify("Rule disabled. Any submitted tasks continue."));
  return <article className="rv-panel rv-stack">
    <div className="rv-between">
      <h3>{rule.name}</h3>
      <Badge tone={rule.enabled ? "positive" : ""}>{rule.enabled ? t("Enabled") : t("Disabled")}</Badge>
    </div>
    <RuleSummary rule={rule} targets={workspace.targets} />
    {rule.last_triggered_at && <span className="rv-muted">{t("Last summary · {date}", { date: date(rule.last_triggered_at) })}</span>}
    {ai && <span className="rv-muted">{t("AI runs in the last 24 hours · {count}", { count: rule.runs_today })}</span>}
    {missing && <p className="rv-note warn">{t("A folder is missing or disabled. Edit the rule to choose another one.")}</p>}
    <Problem error={action.error} action />
    <fieldset className="rv-row" disabled={action.busy}>
      {rule.enabled ? <button className="button" type="button" onClick={disable}>{t("Turn off rule")}</button>
        : <button className="button primary" type="button" disabled={missing} onClick={() => show(RuleAction, { rule })}>{t("Enable rule…")}</button>}
      <button className="button" type="button" onClick={() => show(RuleEditor, { rule })}>{t("Edit rule")}</button>
      <button className="rv-link" type="button" onClick={() => show(RuleAction, { rule, remove: true })}>{t("Delete…")}</button>
    </fieldset>
  </article>;
}

export function Automation() {
  const { t } = useLocale();
  const { workspace, show, jump, openPage } = useDesk();
  const active = workspace.policies.filter(r => r.enabled).length;
  return <div className="rv-stack">
    <div className="rv-between">
      <h2>{active === 1 ? t("1 rule enabled") : active ? t("{count} rules enabled", { count: active }) : t("Automatic analysis is off")}</h2>
      <button className="rv-link" type="button" onClick={() => jump("analyze", { allHistory: true, historyOnly: true })}>{t("View analysis history")}</button>
    </div>
    <p>{t("Rules save local summaries in the background. AI suggestions require separate permission. A rule never changes project files.")}</p>
    {!workspace.codex_connected && <div className="rv-note warn">
      <span>{t("Rules can be saved now. To read new activity, reconnect Codex.")}</span>
      <button className="rv-link" type="button" onClick={() => openPage("sessions")}>{t("Check Codex connection")}</button>
    </div>}
    {!workspace.policies.length ? <div className="rv-panel rv-stack">
      <h3>{t("Choose a starting point")}</h3>
      <p className="rv-muted">{t("Adjust the conditions and preview the result. Each rule starts off until you enable it.")}</p>
      <Templates />
    </div> : <details className="rv-panel">
      <summary>{t("Add another rule")}</summary><Templates />
    </details>}
    {workspace.policies.map(rule => <Rule key={rule.id} rule={rule} />)}
  </div>;
}

function Templates() {
  const { t } = useLocale();
  const { show } = useDesk();
  return <div className="rv-templates">{templates.map(template =>
    <button key={template.id} type="button" className="rv-template" onClick={() => show(RuleEditor, { template })}>
      <strong>{t(template.title)}</strong>
      <p>{t(template.description)}</p>
      <span>{t("Set up and preview")} →</span>
    </button>)}</div>;
}
