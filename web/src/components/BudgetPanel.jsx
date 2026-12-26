import React, { useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { api } from "../transport.js";
import { taskTypeNames } from "../view.js";
import "./BudgetPanel.css";

const scopes = ["local", "background_server", "ai", "github_actions", "remote"];
const labels = { ...taskTypeNames, remote: "Remote total", remote_default: "Per remote target" };
const fields = { parallel: "Parallel", waiting: "Extra waiting" };
const targetPattern = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/;
const limits = ({ parallel, waiting }) => ({ parallel, waiting });

function Capacity({ used, limit }) {
  return <span className="budget-usage">
    <span><strong>{used}</strong> / {limit}</span>
    <span className="budget-track"><span style={{ width: Math.min(100, 100 * used / Math.max(1, limit)) + "%" }} /></span>
  </span>;
}

export function BudgetPanel({ report, token, disabled }) {
  const { t, formatError } = useLocale();
  const [saved, setSaved] = useState(null);
  const [draft, setDraft] = useState(null);
  const [target, setTarget] = useState("");
  const [error, setError] = useState(null);
  const [pending, setPending] = useState(false);
  const data = saved && (!report || saved.revision > report.revision) ? saved : report;
  if (!data?.groups) return null;
  const { groups, defaults } = data;
  const changes = draft?.changes ?? {};
  const stale = draft && draft.revision !== data.revision;
  const targets = [...new Set([...Object.keys(groups), ...Object.keys(changes)])].filter(key => key.startsWith("remote:")).sort();
  function values(key) {
    if (Object.hasOwn(changes, key)) return changes[key] ?? defaults[key] ?? values("remote_default");
    if (key.startsWith("remote:") && !groups[key]?.custom) return values("remote_default");
    return limits(groups[key]);
  }
  const total = field => scopes.reduce((n, key) => n + Number(values(key)[field]), 0);
  const exceeded = total("parallel") > data.max_parallel || total("waiting") > data.max_waiting;
  const draining = Object.values(groups).some(g => g.occupied > g.parallel || g.occupied + g.queued > g.parallel + g.waiting);
  const invalidTarget = target && !targetPattern.test(target);
  const blocked = error?.message?.match(/^wait for accepted tasks in (.+) to finish before reallocating their capacity$/)?.[1];
  function change(key, value) {
    setError(null);
    setDraft({ ...draft, changes: { ...changes, [key]: value } });
  }
  function finish() {
    setDraft(null);
    setError(null);
    setTarget("");
  }
  async function save(event) {
    event.preventDefault();
    if (pending || stale || disabled || exceeded || target || !Object.keys(changes).length) return;
    setPending(true);
    setError(null);
    try {
      const edit = { expected_revision: draft.revision, changes };
      setSaved(await api({ op: "budgets", edit }, token));
      finish();
    } catch (err) {
      setError(err);
    } finally {
      setPending(false);
    }
  }
  return <details className="history-filters budget-panel">
    <summary>{t("Parallelism and queues")}</summary>
    <form onSubmit={save}>
      <div className="budget-heading">
        <strong>{t("{parallel} parallel · {waiting} extra waiting", { parallel: total("parallel"), waiting: total("waiting") })}</strong>
        {draft ? <button type="button" className="text-action" disabled={pending || stale} onClick={() => {
          setDraft({ ...draft, changes: Object.fromEntries(Object.keys(groups).filter(k => groups[k].custom).map(k => [k, null])) });
          setError(null);
          setTarget("");
        }}>{t("Restore defaults")}</button> :
          <button type="button" className="text-action" disabled={disabled} onClick={() => setDraft({ revision: data.revision, changes: {} })}>{t("Edit limits")}</button>}
      </div>
      <table>
        <thead><tr><th>{t("Task type")}</th>{Object.values(fields).map(field => <th key={field}>{t(field)}</th>)}</tr></thead>
        <tbody>
          {[...scopes, "remote_default", ...targets].map(key => {
            const targetScope = key.startsWith("remote:");
            const name = targetScope ? key.slice(7) : t(labels[key]);
            const group = groups[key];
            const current = values(key);
            const reset = targetScope && !group?.custom;
            return <tr key={key}>
              <th scope="row"><bdi>{name}</bdi>
                {draft && (group?.custom || changes[key]) &&
                  <button type="button" className="text-action" disabled={pending} onClick={() => {
                    if (reset) {
                      const next = { ...changes };
                      delete next[key];
                      setDraft({ ...draft, changes: next });
                    } else change(key, null);
                  }}>{targetScope ? t("Use target default") : t("Reset")}</button>}
              </th>
              {Object.entries(fields).map(([field, label]) =>
                <td key={field}>{draft ?
                  <input type="number" required min={field === "parallel" ? 1 : 0} step="1"
                    max={field === "parallel" ? data.max_parallel : data.max_waiting}
                    disabled={pending || stale} aria-label={t("{name} · {limit}", { name, limit: t(label) })}
                    value={current[field]} onChange={e => change(key, { ...current, [field]: e.target.value === "" ? "" : Number(e.target.value) })} /> :
                  key === "remote_default" ? current[field] :
                    <Capacity used={field === "parallel" ? group.occupied : group.queued} limit={current[field]} />}</td>)}
            </tr>;
          })}
        </tbody>
      </table>
      {draft && <>
        <div className="budget-add">
          <input placeholder={t("Remote target ID")} aria-label={t("Remote target ID")} value={target} disabled={pending || stale}
            onChange={event => setTarget(event.target.value.trim())} />
          <button className="text-action" type="button" disabled={!target || invalidTarget || pending || stale || targets.includes("remote:" + target)}
            onClick={() => { change("remote:" + target, values("remote_default")); setTarget(""); }}>{t("Add target")}</button>
        </div>
        {target && <p>{invalidTarget ? t("Enter a remote target UUID.") : targets.includes("remote:" + target) ? t("This target is already listed.") : t("Add this target or clear its ID before saving.")}</p>}
        <p className={exceeded ? "notice" : ""}>{t("Profile maximum: {parallel} parallel and {waiting} extra waiting. Lowering a limit keeps accepted tasks.", { parallel: data.max_parallel, waiting: data.max_waiting })}</p>
        {stale && <p role="alert" className="notice">{t("Limits changed elsewhere. Cancel and edit the current limits.")}</p>}
        {error && <p role="alert" className="notice">
          {blocked ? t("Wait for tasks in {groups} to finish before reallocating slots.", {
            groups: blocked.split(", ").map(key => t(labels[key] ?? key)).join(" · "),
          }) : formatError(error)}
        </p>}
        <div className="form-actions">
          <button className="button" type="button" onClick={finish} disabled={pending}>{t("Cancel")}</button>
          <button className="button primary" disabled={disabled || pending || stale || exceeded || !!target || !Object.keys(changes).length}>{t("Save limits")}</button>
        </div>
      </>}
      {!draft && draining && <p role="status">{t("Existing tasks above a lowered limit will finish normally.")}</p>}
      <p>{t("Remote targets share the remote total. AI tools also have individual limits.")}</p>
    </form>
  </details>;
}
