import React from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { Icon } from "../Icons.jsx";
import { Badge, Dialog, Fact, Problem, useAction, useDesk } from "./Shared.jsx";
import { RuleSummary } from "./RulePreview.jsx";
import { RuleEditor, templates } from "./Rules.jsx";

function RuleAction({ rule, remove }) {
  const { t } = useLocale();
  const { workspace, close, notify } = useDesk();
  const changed = !workspace.policies.some(item => item.id === rule.id && item.updated_at === rule.updated_at);
  const action = useAction();
  const ai = rule.action_mode === "auto_distill";
  const label = remove ? t("Delete rule") : ai ? t("Enable automatic AI analysis") : t("Enable local summaries");
  const submit = () => action.run(remove ? { op: "delete_policy", id: rule.id, updated_at: rule.updated_at }
    : { op: "set_rule_enabled", id: rule.id, updated_at: rule.updated_at, enabled: true }, () => {
    close();
    notify(remove ? "Rule deleted. Previous results are still available." : "Rule enabled. Look for results in Analysis history.");
  });
  return <Dialog compact title={label} busy={action.busy} footer={<button className="button primary" type="button" disabled={action.busy || changed} onClick={submit}>{label}</button>}>
    <h3>{rule.name}</h3>
    {remove ? <>
      <p className="rv-warning">{t("This rule will be permanently deleted.")}</p>
      <dl className="rv-facts">
        <Fact label={t("Saved results")}>{t("Summaries, suggestions and edit records are kept.")}</Fact>
        <Fact label={t("Running tasks")}>{t("Tasks already submitted keep running.")}</Fact>
      </dl>
    </> : <>
      <RuleSummary rule={rule} targets={workspace.targets} preview />
      <div className="rv-row rv-safety"><Icon name="shield" size={18} />
        <span>{t("New activity only")}</span>
        <span>{t("No file edits")}</span>
      </div>
      <p className="rv-muted">{t("Turning this rule off stops future runs. Submitted tasks continue.")}</p>
    </>}
    {changed ? <p className="rv-note warn" role="alert">{t("This rule changed. Close this window and check the latest settings.")}</p>
      : <Problem action error={action.error} />}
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
      <Badge tone={rule.enabled ? "positive" : ""}>{rule.enabled ? t("Enabled") : t("Off")}</Badge>
    </div>
    <RuleSummary rule={rule} targets={workspace.targets} compact />
    <div className="rv-row">
      {rule.last_triggered_at && <span className="rv-muted">{t("Last summary · {date}", { date: date(rule.last_triggered_at) })}</span>}
      {ai && <span className="rv-muted">{t("AI runs in the last 24 hours · {count}", { count: rule.runs_today })}</span>}
    </div>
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
  const { workspace, jump, openPage } = useDesk();
  const active = workspace.policies.filter(r => r.enabled).length;
  return <div className="rv-stack">
    <div className="rv-between">
      <h2>{active === 1 ? t("1 rule enabled") : active ? t("{count} rules enabled", { count: active }) : t("Automatic analysis is off")}</h2>
      <button className="rv-link" type="button" onClick={() => jump("analyze", { allHistory: true, historyOnly: true })}>{t("View analysis history")}</button>
    </div>

    {!workspace.codex_connected && <div className="rv-note warn">
      <span>{t("Rules can be saved now. To read new activity, reconnect Codex.")}</span>
      <button className="rv-link" type="button" onClick={() => openPage("sessions")}>{t("Check Codex connection")}</button>
    </div>}
    {!workspace.policies.length ? <div className="rv-panel rv-stack">
      <div className="rv-between">
        <h3>{t("Choose a rule to customize")}</h3>
        <span className="rv-muted">{t("New rules stay off until you enable them.")}</span>
      </div>
      <Templates />
    </div> : <details className="rv-panel">
      <summary>{t("Add another rule")}</summary><Templates />
    </details>}
    {workspace.policies.map(rule => <Rule key={rule.id} rule={rule} />)}
    <div className="rv-row rv-boundaries">
      <span><Icon name="clock" size={18} />{t("Runs while Relay is connected to Codex")}</span>
      <span><Icon name="spark" size={18} />{t("AI needs separate approval")}</span>
      <span className="rv-safety"><Icon name="shield" size={18} />{t("No file edits")}</span>
    </div>
  </div>;
}

function Templates() {
  const { t } = useLocale();
  const { show } = useDesk();
  return <div className="rv-templates">{templates.map(template =>
    <button key={template.id} type="button" className="rv-template" onClick={() => show(RuleEditor, { template })}>
      <span><strong>{t(template.title)}</strong>
        <span>{t(template.description)}</span>
      </span>
      <Icon name="arrow" size={18} />
    </button>)}</div>;
}
