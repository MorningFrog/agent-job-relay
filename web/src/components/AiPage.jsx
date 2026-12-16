import React, { useCallback, useEffect, useRef, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { filterModels, lines, parsePreferences } from "../ai.js";
import { LocalizedError } from "../i18n.js";
import { postJson } from "../transport.js";
import { Icon } from "./Icons.jsx";
import { FeedbackDisclosure } from "./FeedbackLayout.jsx";
import "./AiPage.css";

const send = (token, body, signal) => postJson("/api/ai", body, token, fetch, signal);
const id = row => row.instance ?? row.tool;

function toolName(tool, t) {
  return { agy: "Antigravity CLI", claude: "Claude Code", codex: "Codex", opencode: "OpenCode", custom: t("Custom CLI") }[tool] ?? tool;
}

function status(row, t) {
  return ({
    listed: t("Models listed"), disabled: t("Disabled"), detected: t("Detected"),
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
      {tools.map(row => <button className="ai-choice" key={id(row)} disabled={busy} title={row.path}
        aria-pressed={current === row} onClick={() => select(id(row))}>
        <span className="ai-label"><strong>{toolName(row.tool, t)}</strong>
          <small className={`ai-state ${row.status}`}>{status(row, t)}</small>
        </span>
        <span className="ai-version">
          {row.tool}{row.version && ` · ${row.version.replace(/^codex-cli /, "")}`}
          {row.instance && tools.some(other => other !== row && other.tool === row.tool) && ` · ${row.instance.slice(0, 8)}`}
        </span>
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
    <div className="section-heading">
      <h2>{toolName(tool, t)}{row.models && <span className="count">{row.models.length}</span>}</h2>
      <button className="button" disabled={!instance || busy || loading || disabled}
        onClick={() => { setError(null); setRefresh(n => n + 1); }}>{loading ? t("Loading…") : t("Refresh models")}</button></div>
    <div className="ai-body">
      {!instance && <p className="ai-note">{t("Install this CLI or set its executable path with ajr ai configure.")}</p>}
      {instance && <div className="ai-meta-block">
        {(row.default || row.checked_at) && <div className="ai-meta">
          {row.default && <span className="feedback-badge">{t("Default installation")}</span>}
          {row.checked_at && <span>{t("Last checked {time}", { time: date(row.checked_at) })}</span>}
        </div>}
        <p className="ai-note">{disabled ? t("This tool is disabled. Enable it in Tool settings to list models and delegate tasks.") : t("Listed models do not guarantee account access or remaining quota.")}</p>
      </div>}
      {(error || probeError || row.error) && <div role="alert" className="error">{formatError(error || probeError || row.error)}</div>}
      <div className="ai-config">
        {Array.isArray(row.quota) && <FeedbackDisclosure title={t("Remaining quota")} count={row.quota.length || undefined}>
          <ul className="ai-quota-list">
            {row.quota.map((q, i) => <li key={i}><span>{q.label}</span><strong>{q.remaining_percent}%</strong></li>)}
          </ul>
        </FeedbackDisclosure>}
        <FeedbackDisclosure title={t("Tool settings")}>
        {instance && <code className="ai-install-path">{row.path} · {instance}</code>}
        <form onSubmit={save}>
          <div className="ai-settings-checks">
            <label className="checkbox"><input type="checkbox" checked={!policy.disabled}
              onChange={e => setPolicy({ ...policy, disabled: !e.target.checked })} />{t("Enable this tool")}</label>
            {instance && tool !== "custom" && <label className="checkbox"><input type="checkbox" checked={policy.path === row.path}
              onChange={e => setPolicy({ ...policy, path: e.target.checked ? row.path : null })} />{t("Use this installation as default")}</label>}
          </div>
          <label className="ai-concurrency">{t("Concurrent jobs")}<input type="number" required min="1" max="8" value={policy.concurrency ?? 2}
            onChange={e => setPolicy({ ...policy, concurrency: Number(e.target.value) })} /></label>
          <label>{t("Allowed model IDs")}<span className="field-hint">{t("One model ID per line. Leave blank to allow all.")}</span><textarea rows="3" value={allow} onChange={e => setAllow(e.target.value)} /></label>
          <label>{t("Task preferences")}<span className="field-hint">{t("One task=model pair per line.")}</span><textarea rows="3" value={preferences} onChange={e => setPreferences(e.target.value)} /></label>
          <button className="button" disabled={busy || loading}>{t("Save settings")}</button>
        </form>
        </FeedbackDisclosure>
      </div>
      {row.status === "listed" && row.models && <>
        <label className="ai-search"><Icon name="search" size={15} />
          <input type="search" aria-label={t("Filter by provider, model or effort")} placeholder={t("Filter by provider, model or effort")}
            value={filter} onChange={e => { setFilter(e.target.value); setConsent(false); }} /></label>
        <div className="ai-models">{matches.map(m =>
          <button key={m.id} aria-pressed={chosen === m} disabled={busy || (row.settings.allow.length > 0 && !row.settings.allow.includes(m.id))}
            onClick={() => { setModel(m.id); setConsent(false); }}>
            <span className="ai-tick">{chosen === m && <Icon name="check" size={12} />}</span>
            <span><strong>{m.name}</strong>{m.name !== m.id && <code>{m.id}</code>}</span>
            <span className="ai-provider">{m.provider}{m.efforts.length > 0 && <small>{m.efforts.join(" / ")}</small>}</span>
          </button>)}
          {!matches.length && <p>{t("No matching models")}</p>}
        </div>
        <form className="ai-delegate" onSubmit={submit} onChange={e => { if (e.target.name !== "consent") setConsent(false); }}>
          <div className="ai-label">
            <h3>{t("Delegate a task")}</h3>
            <output className={chosen ? "feedback-badge" : "feedback-muted"} aria-label={t("Selected model")}>{chosen?.id ?? t("Select a model above")}</output>
          </div>
          <label>{t("Git project directory")}<input name="cwd" required placeholder={t("Absolute path to a Git repository")} /></label>
          <div className="ai-options">
            <label>{t("Reasoning effort")}<select name="effort" key={chosen?.id} defaultValue="">
              <option value="">{t("Model default")}</option>
              {chosen?.efforts.map(e => <option key={e}>{e}</option>)}</select></label>
            <label>{t("Timeout (seconds)")}<input name="seconds" type="number" min="1" max="604800" defaultValue="1800" required /></label>
            <label>{t("Workspace mode")}<select name="mode" value={mode} onChange={e => setMode(e.target.value)}>
            <option value="read-only">{t("Read only")}</option><option value="isolated">{t("Separate Git worktree")}</option>
            <option value="workspace-edit">{t("Edit current workspace")}</option></select></label>
          </div>
          <div hidden={mode === "read-only"}>
            <label>{t("Allowed files")}<span className="field-hint">{t("One relative path per line. Leave blank to allow edits anywhere in the workspace.")}</span><textarea rows="3" name="paths" disabled={mode === "read-only"} /></label>
          </div>
          <label>{t("Task instructions")}<textarea rows="4" name="prompt" required maxLength="32768" placeholder={t("Describe the task, constraints, and expected output")} /></label>
          <p className="ai-boundary">{t("Running this task may send project content to the model provider and incur usage or cost. Git changes are checked after execution.")}</p>
          <div className="ai-label ai-delegate-submit">
          <label className="checkbox"><input type="checkbox" name="consent" required checked={consent}
            disabled={!chosen || busy || loading || !!probeError} onChange={e => setConsent(e.target.checked)} />{t("I authorize this task and model.")}</label>
          <button className="button primary" disabled={!chosen || !consent || busy || loading || !!probeError}>{t("Start delegation")}</button>
          </div>
        </form>
      </>}
    </div>
  </section>;
}
