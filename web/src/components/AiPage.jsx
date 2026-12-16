import React, { useCallback, useEffect, useRef, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { filterModels, lines, parsePreferences } from "../ai.js";
import { LocalizedError } from "../i18n.js";
import { postJson } from "../transport.js";
import "./AiPage.css";

const send = (token, body, signal) => postJson("/api/ai", body, token, fetch, signal);
const id = row => row.instance ?? row.tool;

function status(row, t) {
  return ({
    listed: t("Listed"), disabled: t("Disabled"), detected: t("Detected"),
    not_installed: t("Not installed"), stale: t("Out of date"), probe_failed: t("Discovery failed"),
  })[row.status];
}

export function AiPage({ token, openJob }) {
  const { t, formatError } = useLocale();
  const [tools, setTools] = useState([]), [selected, select] = useState("");
  const [error, setError] = useState(null), [revision, refresh] = useState(0);
  const [busy, setBusy] = useState(false);
  const onProbe = useCallback(next => {
    setTools(rows => rows.map(row => id(row) === id(next) ? next : row));
  }, []);
  function reload() {
    setTools([]);
    setError(null);
    refresh(n => n + 1);
  }
  useEffect(() => {
    const ctrl = new AbortController();
    send(token, { op: "list" }, ctrl.signal).then(data => {
      if (!ctrl.signal.aborted) setTools(data.tools);
    }).catch(e => { if (!ctrl.signal.aborted) setError(e); });
    return () => ctrl.abort();
  }, [token, revision]);
  const current = tools.find(row => id(row) === selected) ?? tools.find(row => row.default) ?? tools[0];
  return <div className="ai-page">
    <section className="panel ai-installations">
      <div className="section-heading"><h2>{t("Installations")}</h2>
        <button className="button" disabled={busy} onClick={reload}>{t("Rescan")}</button>
      </div>
      {error && <p className="error">{formatError(error)}</p>}
      {tools.map(row => <button className="ai-choice" key={id(row)} disabled={busy}
        aria-pressed={current === row} onClick={() => select(id(row))}>
        <span><strong>{row.tool}</strong> {row.version} <small>{status(row, t)}</small></span>
        <span>{row.default && t("Default installation")} {row.instance}</span>
      </button>)}
    </section>
    {current && <AiForm key={id(current) + JSON.stringify(current.settings)} token={token} row={current} onProbe={onProbe}
      openJob={openJob} reload={reload} busy={busy} setBusy={setBusy} />}
  </div>;
}

function AiForm({ token, row, onProbe, openJob, reload, busy, setBusy }) {
  const { t, date, formatError } = useLocale();
  const [error, setError] = useState(null), [probeError, setProbeError] = useState(null);
  const [refresh, setRefresh] = useState(0), [loading, setLoading] = useState(false);
  const [filter, setFilter] = useState(""), [model, setModel] = useState("");
  const [mode, setMode] = useState("read-only"), [consent, setConsent] = useState(false);
  const [policy, setPolicy] = useState(row.settings);
  const [allow, setAllow] = useState(policy.allow.join("\n"));
  const [preferences, setPreferences] = useState(Object.entries(policy.preferences).map(pair => pair.join("=")).join("\n"));
  const key = useRef(null);
  const { instance, tool, settings: { disabled } } = row;
  const active = useRef(false);
  useEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);
  useEffect(() => {
    if (!instance || disabled) return;
    const ctrl = new AbortController();
    setLoading(true);
    setConsent(false);
    send(token, { op: "models", tool, instance, refresh: refresh > 0 }, ctrl.signal).then(data => {
      if (ctrl.signal.aborted) return;
      const match = data.tools.find(item => item.instance === instance);
      if (!match) throw new LocalizedError("Installation unavailable. Rescan to choose a tool.");
      setProbeError(null);
      onProbe(match);
    }).catch(e => { if (!ctrl.signal.aborted) setProbeError(e); })
      .finally(() => { if (!ctrl.signal.aborted) setLoading(false); });
    return () => ctrl.abort();
  }, [token, tool, instance, refresh, disabled, onProbe]);
  const matches = filterModels(row.models ?? [], filter);
  const chosen = matches.find(m => m.id === model);
  async function perform(body, done) {
    setBusy(true); setError(null);
    try {
      const result = await send(token, body);
      if (active.current) done(result);
    } catch (e) { setError(e); } finally { setBusy(false); }
  }
  function save(event) {
    event.preventDefault();
    try {
      const settings = { ...policy, allow: lines(allow), preferences: parsePreferences(preferences) };
      perform({ op: "settings", tool, settings }, reload);
    } catch (e) { setError(e); }
  }
  function submit(event) {
    event.preventDefault();
    if (!chosen || !consent || busy || loading || probeError) return;
    const f = new FormData(event.currentTarget);
    const task = { user_authorized: f.has("consent"), prompt: f.get("prompt"), mode: f.get("mode"),
      write_paths: lines(f.get("paths") ?? ""), target: { tool, instance, model: chosen.id, effort: f.get("effort") || null } };
    const draft = { op: "delegate", cwd: f.get("cwd"), seconds: Number(f.get("seconds")), task };
    const text = JSON.stringify(draft);
    if (key.current?.text !== text) key.current = { text, value: crypto.randomUUID() };
    perform({ ...draft, key: key.current.value }, job => openJob(job.job_id));
  }
  return <section className="panel ai-form">
    <div className="section-heading"><h2>{tool} {row.version}</h2>
      <button className="button" disabled={!instance || busy || loading || disabled}
        onClick={() => { setError(null); setRefresh(n => n + 1); }}>{loading ? t("Loading…") : t("Refresh models")}</button></div>
    <div className="ai-body">
      <code>{row.path ?? t("Install the CLI or configure its executable using ajr ai configure.")}</code>
      <p>{status(row,t)} · {row.checked_at ? date(row.checked_at) : "—"} · {t("Listing does not verify access or remaining quota.")}</p>
      {Array.isArray(row.quota) && <details><summary>{t("Remaining quota")}</summary>
        {row.quota.map((q,i) => <p key={i}>{q.label} · {q.remaining_percent}%</p>)}</details>}
      {(error || probeError || row.error) && <div role="alert" className="error">{formatError(error || probeError || row.error)}</div>}
      <details><summary>{t("Tool settings")}</summary>
        <form onSubmit={save}>
          <label className="checkbox"><input type="checkbox" checked={!policy.disabled}
            onChange={e => setPolicy({ ...policy, disabled: !e.target.checked })} />{t("Enable this tool")}</label>
          {instance && tool !== "custom" && <label className="checkbox"><input type="checkbox" checked={policy.path === row.path}
            onChange={e => setPolicy({ ...policy, path: e.target.checked ? row.path : null })} />{t("Pin this installation as default")}</label>}
          <label>{t("Concurrent jobs")}<input type="number" required min="1" max="8" value={policy.concurrency ?? 2}
            onChange={e => setPolicy({ ...policy, concurrency: Number(e.target.value) })} /></label>
          <label>{t("Allowed model IDs, one per line. Leave empty to allow all.")}<textarea value={allow} onChange={e => setAllow(e.target.value)} /></label>
          <label>{t("Task preferences, one task=model pair per line")}<textarea value={preferences} onChange={e => setPreferences(e.target.value)} /></label>
          <button className="button" disabled={busy || loading}>{t("Save settings")}</button>
        </form>
      </details>
      {row.status === "listed" && row.models && <>
        <label>{t("Filter by provider, model or effort")}<input type="search" value={filter} onChange={e => { setFilter(e.target.value); setConsent(false); }} /></label>
        <div className="ai-models">{matches.map(m =>
          <button key={m.id} aria-pressed={chosen === m} disabled={busy || (row.settings.allow.length > 0 && !row.settings.allow.includes(m.id))}
            onClick={() => { setModel(m.id); setConsent(false); }}><strong>{m.name}</strong><code>{m.id}</code>
            <span>{m.provider} · {m.efforts.join(" / ") || "—"}</span></button>)}
          {!matches.length && <p>{t("No matching models")}</p>}
        </div>
        <form onSubmit={submit} onChange={e => { if (e.target.name !== "consent") setConsent(false); }}>
          <h3>{t("Delegate a task")}</h3>
          <label>{t("Selected model")}<output>{chosen?.id ?? t("Select a model above")}</output></label>
          <div className="form-grid">
            <label>{t("Reasoning effort")}<select name="effort" key={chosen?.id} defaultValue="">
              <option value="">{t("Model default")}</option>
              {chosen?.efforts.map(e => <option key={e}>{e}</option>)}</select></label>
            <label>{t("Timeout in seconds")}<input name="seconds" type="number" min="1" max="604800" defaultValue="1800" required /></label>
          </div>
          <label>{t("Absolute Git project directory")}<input name="cwd" required /></label>
          <label>{t("Workspace mode")}<select name="mode" value={mode} onChange={e => setMode(e.target.value)}>
            <option value="read-only">{t("Read only")}</option><option value="isolated">{t("Separate Git worktree")}</option>
            <option value="workspace-edit">{t("Edit current workspace")}</option></select></label>
          <div hidden={mode === "read-only"}>
            <label>{t("Allowed files, one relative path per line. Leave empty to allow edits throughout the workspace.")}<textarea name="paths" disabled={mode === "read-only"} /></label>
          </div>
          <label>{t("Task instructions")}<textarea rows="4" name="prompt" required maxLength="32768" /></label>
          <p>{t("Git changes are checked after execution. The CLI may send project content to its provider.")}</p>
          <label className="checkbox"><input type="checkbox" name="consent" required checked={consent}
            disabled={!chosen || busy || loading || !!probeError} onChange={e => setConsent(e.target.checked)} />{t("I authorize this task and model.")}</label>
          <button className="button primary" disabled={!chosen || !consent || busy || loading || !!probeError}>{t("Start delegation")}</button>
        </form>
      </>}
    </div>
  </section>;
}

export function AiResult({ job }) {
  const { t } = useLocale();
  const { target, result } = job.ai;
  const task = job.command.task;
  const paths = [...(result?.changed_files ?? [])];
  if (result?.changed_count > paths.length) {
    paths.push(t("{count} more files. Review the Git diff.", { count: result.changed_count - paths.length }));
  }
  const changes = result?.changed_count === 0 ? t("No file changes") : paths.join("\n");
  return <details className="ai-result" open={!!result}>
    <summary>{t("Delegation details")}</summary>
    <dl>{[
      result?.error && [t("CLI error"), result.error],
      result?.audit_error && [t("Workspace audit"), result.audit_error],
      [t("Result summary"), result?.summary_truncated ? result.summary + "…" : result?.summary],
      [t("Changed files"), changes],
      [t("Selected model"), [target.binary.tool,target.model,target.effort].filter(Boolean).join(" · ")],
      task.preference ? [t("Task preference"), task.preference] : [t("Requested model"), task.target?.model],
      result?.configured_model && [t("Configured model"), result.configured_model],
      [t("Reported model"), result?.reported_model],
      [t("Origin session"), job.session],
      task.previous_job && [t("Previous job"), task.previous_job],
      [t("Target session"), result?.session_id],
      [t("Project directory"), target.worktree ?? job.cwd],
      [t("Git revision"), result?.base_commit && result?.head && [result.base_commit, result.head].join(" → ")],
      [t("Token usage"), result?.usage && Object.entries(result.usage).map(([k,v]) => k+" "+v).join(" · ")],
      [t("Cost (USD)"),result?.cost_usd],
    ].filter(Boolean).map(([label,value]) => <div key={label}><dt>{label}</dt><dd>{value === "" ? "—" : value ?? "—"}</dd></div>)}</dl>
  </details>;
}
