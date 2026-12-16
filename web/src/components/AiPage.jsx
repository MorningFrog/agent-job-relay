import React, { useCallback, useEffect, useRef, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { emptyAiDraft, filterModels, lines, parsePreferences, permissionName, taskChoices } from "../ai.js";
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

export function AiPage({ token, openJob, draft, setDraft, idempotencyKey, recentWorkspaces }) {
  const { t, formatError } = useLocale();
  const [tools, setTools] = useState([]);
  const [error, setError] = useState(null), [notice, setNotice] = useState(""), [revision, refresh] = useState(0);
  const [busy, setBusy] = useState(false);
  const onProbe = useCallback(next => {
    setTools(rows => rows.map(row => id(row) === id(next) ? next : row));
  }, []);
  function reload(message = "") {
    setTools([]);
    setError(null);
    setNotice(message);
    refresh(n => n + 1);
  }
  useEffect(() => {
    const ctrl = new AbortController();
    send(token, { op: "list" }, ctrl.signal).then(data => {
      if (!ctrl.signal.aborted) setTools(data.tools);
    }).catch(e => { if (!ctrl.signal.aborted) setError(e); });
    return () => ctrl.abort();
  }, [token, revision]);
  const current = tools.find(row => id(row) === draft.selected) ?? tools.find(row => row.default) ?? tools[0];
  return <div className="ai-page">
    <section className="panel ai-installations">
      <div className="section-heading"><h2>{t("Installations")}</h2>
        <button className="button" disabled={busy} onClick={() => reload()}>{t("Rescan")}</button>
      </div>
      {error && <p className="error">{formatError(error)}</p>}
      {tools.map(row => <button className="ai-choice" key={id(row)} disabled={busy} title={row.path}
        aria-pressed={current === row} onClick={() => {
          if (current === row) return;
          setNotice("");
          setDraft(prev => ({ ...prev, selected: id(row), filter: "", effort: null, permission: null }));
        }}>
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
      openJob={openJob} reload={reload} busy={busy} setBusy={setBusy} draft={draft} setDraft={setDraft}
      keyRef={idempotencyKey} recentWorkspaces={recentWorkspaces} notice={notice} clearNotice={() => setNotice("")} />}
  </div>;
}

function AiForm({ token, row, onProbe, openJob, reload, busy, setBusy, draft, setDraft, keyRef, recentWorkspaces, notice, clearNotice }) {
  const { t, date, formatError } = useLocale();
  const [error, setError] = useState(null), [probeError, setProbeError] = useState(null);
  const [refresh, setRefresh] = useState(0), [loading, setLoading] = useState(false);
  const [authorizedDraft, authorize] = useState(null);
  const consent = authorizedDraft === draft;
  const [policy, setPolicy] = useState(row.settings);
  const [allow, setAllow] = useState(policy.allow.join("\n"));
  const [preferences, setPreferences] = useState(Object.entries(policy.preferences).map(pair => pair.join("=")).join("\n"));
  const { instance, tool, settings: { disabled } } = row;
  const rowId = id(row);
  const { model, permission, effort, mode, readOnly, elevated } = taskChoices(row, draft);
  const permissionOptions = row.permissions.map(level =>
    <option key={level} value={level}>{permissionName(tool, level, t)}</option>);
  const active = useRef(false);
  useEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);
  useEffect(() => {
    if (!instance || disabled) return;
    const ctrl = new AbortController();
    setLoading(true);
    authorize(null);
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
  const allModels = row.models ?? [];
  const matches = filterModels(allModels, draft.filter);
  const allowed = m => !row.settings.allow.length || row.settings.allow.includes(m.id);
  const chosen = matches.find(m => m.id === model && allowed(m));
  const defaultChoice = allModels.find(m => m.id === policy.default_model);
  const staleEffort = Boolean(effort && chosen && !chosen.efforts.includes(effort));
  const hasDraftInput = Boolean(draft.cwd || draft.prompt || draft.paths || draft.effort != null || draft.permission || draft.isolated || draft.seconds !== "1800");
  function editDraft(patch) {
    authorize(null);
    setError(null);
    clearNotice();
    setDraft(prev => ({ ...prev, ...(typeof patch === "function" ? patch(prev) : patch) }));
  }
  function clearDraft() {
    authorize(null);
    setError(null);
    keyRef.current = null;
    setDraft(prev => ({ ...emptyAiDraft(), selected: prev.selected, models: prev.models, filter: prev.filter }));
  }
  async function perform(body, done) {
    setBusy(true); setError(null);
    try {
      const result = await send(token, body);
      done(result);
    } catch (e) { setError(e); } finally { setBusy(false); }
  }
  function save(event) {
    event.preventDefault();
    try {
      const settings = { ...policy, allow: lines(allow), preferences: parsePreferences(preferences) };
      perform({ op: "settings", tool, settings }, () => {
        if (active.current) reload("Tool settings saved.");
      });
    } catch (e) { setError(e); }
  }
  function submit(event) {
    event.preventDefault();
    if (hint) return;
    const f = new FormData(event.currentTarget);
    const task = { user_authorized: f.has("consent"), prompt: f.get("prompt"), mode, permission,
      write_paths: readOnly ? [] : lines(f.get("paths") ?? ""),
      target: { tool, instance, model: chosen.id, effort: f.get("effort") || null } };
    const payload = { op: "delegate", cwd: f.get("cwd"), seconds: Number(f.get("seconds")), task };
    const text = JSON.stringify(payload);
    const key = keyRef.current?.text === text ? keyRef.current.key : crypto.randomUUID();
    const request = { text, key };
    keyRef.current = request;
    perform({ ...payload, key }, job => {
      // Navigation keeps the draft alive. Only the latest request can retire it.
      if (keyRef.current !== request) return;
      keyRef.current = null;
      setDraft(current => current === draft ? emptyAiDraft() : current);
      if (active.current) openJob(job.job_id);
    });
  }
  function readinessHint() {
    if (busy) return t("Submitting");
    if (loading) return t("Waiting for models to finish loading…");
    if (probeError) return t("Resolve the model loading error before authorizing.");
    if (!chosen) return t("Select a model above before authorizing.");
    if (!row.permissions.includes(permission)) return t("Select a supported permission.");
    if (staleEffort) return t("Choose a reasoning effort supported by this model.");
    if (!draft.cwd.trim()) return t("Enter the Git project directory.");
    if (!draft.prompt.trim()) return t("Describe the task to delegate.");
    if (new TextEncoder().encode(draft.prompt).length > 32768) return t("Task instructions exceed 32 KiB. Reference files by path.");
    if (!consent) return t("Check authorization to enable delegation.");
    return "";
  }
  const hint = readinessHint();
  return <section className="panel ai-form">
    <div className="section-heading">
      <h2>{toolName(tool, t)}{row.models && <span className="count">{row.models.length}</span>}</h2>
      <button className="button" disabled={!instance || busy || loading || disabled}
        onClick={() => { setError(null); clearNotice(); setRefresh(n => n + 1); }}>{loading ? t("Loading…") : t("Refresh models")}</button></div>
    <div className="ai-body" inert={busy} aria-busy={busy}>
      {!instance && <p className="ai-note">{t("Install this CLI or set its executable path with ajr ai configure.")}</p>}
      {instance && <div className="ai-meta-block">
        {(row.default || row.checked_at) && <div className="ai-meta">
          {row.default && <span className="feedback-badge">{t("Default installation")}</span>}
          {row.checked_at && <span>{t("Last checked {time}", { time: date(row.checked_at) })}</span>}
        </div>}
        <p className="ai-note">{disabled ? t("This tool is disabled. Enable it in Tool settings to list models and delegate tasks.") : t("Listed models do not guarantee account access or remaining quota.")}</p>
      </div>}
      {notice && <div role="status" className="ai-status-note">
        <span>{t(notice)}</span>
        <button type="button" className="icon-button" aria-label={t("Dismiss message")} onClick={clearNotice}><Icon name="close" size={14} /></button>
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
          <div className="ai-options">
            <label>{t("Default model")}<select value={policy.default_model ?? ""}
              onChange={e => setPolicy({ ...policy, default_model: e.target.value || null, default_effort: null })}>
              <option value="">{t("Choose each time")}</option>
              {policy.default_model && !defaultChoice && <option value={policy.default_model}>{policy.default_model}</option>}
              {allModels.map(m => <option value={m.id} key={m.id}>{m.name}</option>)}
            </select></label>
            <label>{t("Default reasoning effort")}<select value={policy.default_effort ?? ""} disabled={!defaultChoice}
              onChange={e => setPolicy({ ...policy, default_effort: e.target.value || null })}>
              <option value="">{t("Model default")}</option>
              {policy.default_effort && !defaultChoice?.efforts.includes(policy.default_effort) &&
                <option disabled value={policy.default_effort}>{policy.default_effort}</option>}
              {defaultChoice?.efforts.map(e => <option key={e}>{e}</option>)}
            </select></label>
            <label>{t("Default permission")}<select value={policy.default_permission}
              onChange={e => setPolicy({ ...policy, default_permission: e.target.value })}>{permissionOptions}</select></label>
          </div>
          <p className="field-hint">{t("Defaults apply to new tasks for this tool. Each task still needs authorization.")}</p>
          {["full-access", "turbo"].includes(policy.default_permission) && <PermissionWarning />}
          <label className="ai-concurrency">{t("Concurrent jobs")}<input type="number" required min="1" max="8" value={policy.concurrency ?? 2}
            onChange={e => setPolicy({ ...policy, concurrency: Number(e.target.value) })} /></label>
          <label>{t("Allowed model IDs")}<span className="field-hint">{t("One model ID per line. Leave blank to allow all.")}</span><textarea rows="3" value={allow} onChange={e => setAllow(e.target.value)} /></label>
          <label>{t("Task preferences")}<span className="field-hint">{t("One task=model pair per line.")}</span><textarea rows="3" value={preferences} onChange={e => setPreferences(e.target.value)} /></label>
          <button className="button" disabled={busy || loading}>{t("Save settings")}</button>
        </form>
        </FeedbackDisclosure>
      </div>
      {row.status === "listed" && row.models && <>
        <div className="ai-search-block">
          <div className="ai-search"><Icon name="search" size={15} />
            <input type="search" aria-label={t("Filter by provider, model or effort")} placeholder={t("Filter by provider, model or effort")}
              value={draft.filter} onChange={e => editDraft({ filter: e.target.value })} />
            {draft.filter && <button type="button" className="icon-button ai-search-clear" aria-label={t("Clear search")}
              onClick={() => editDraft({ filter: "" })}><Icon name="close" size={13} /></button>}
          </div>
          {draft.filter && <div className="ai-filter-status" role="status">
            {t("Showing {shown} of {total} models", { shown: matches.length, total: allModels.length })}
          </div>}
        </div>
        <div className="ai-models">{matches.map(m =>
          <button type="button" key={m.id} aria-pressed={chosen === m} disabled={busy || !allowed(m)}
            onClick={() => editDraft(prev => ({ models: { ...prev.models, [rowId]: m.id }, effort: null }))}>
            <span className="ai-tick">{chosen === m && <Icon name="check" size={12} />}</span>
            <span><strong>{m.name}</strong>{m.name !== m.id && <code>{m.id}</code>}</span>
            <span className="ai-provider">{m.provider}{m.efforts.length > 0 && <small>{m.efforts.join(" / ")}</small>}</span>
          </button>)}
          {!matches.length && <p className="ai-models-empty">{t("No matching models")}</p>}
        </div>
        <form className="ai-delegate" onSubmit={submit}>
          <div className="ai-label">
            <h3>{t("Delegate a task")}</h3>
            <div className="ai-delegate-meta">
              <output className={chosen ? "feedback-badge" : "feedback-muted"} aria-label={t("Selected model")}>{chosen?.id ?? t("Select a model above")}</output>
              {hasDraftInput && <button type="button" className="text-action" disabled={busy} onClick={clearDraft}>{t("Clear draft")}</button>}
            </div>
          </div>
          <label>{t("Git project directory")}<input name="cwd" list={recentWorkspaces.length ? "ai-workspaces" : undefined} required
            value={draft.cwd} onChange={e => editDraft({ cwd: e.target.value })} placeholder={t("Absolute path to a Git repository")} /></label>
          {recentWorkspaces.length > 0 && <datalist id="ai-workspaces">{recentWorkspaces.map(cwd => <option key={cwd} value={cwd} />)}</datalist>}
          <div className="ai-options">
            <label>{t("Reasoning effort")}<select name="effort" key={chosen?.id} value={effort}
              onChange={e => editDraft({ effort: e.target.value })}>
              <option value="">{t("Model default")}</option>
              {staleEffort && <option disabled value={effort}>{effort}</option>}
              {chosen?.efforts.map(e => <option key={e} value={e}>{e}</option>)}</select></label>
            <label>{t("Timeout (seconds)")}<input name="seconds" type="number" min="1" max="604800" value={draft.seconds}
              onChange={e => editDraft({ seconds: e.target.value })} required /></label>
            <label>{t("Permission")}<select name="permission" value={permission}
              onChange={e => editDraft({ permission: e.target.value })}>{permissionOptions}</select></label>
          </div>
          {elevated ? <PermissionWarning /> : tool === "agy" && <p className="field-hint">
            {permission === "sandbox-edit"
              ? t("Requests automatic approval for sandboxed commands. Commands needing review may still be denied.")
              : t("Gemini will be asked to use file tools. This background task cannot answer permission prompts.")}
          </p>}
          <label className="checkbox"><input type="checkbox" checked={draft.isolated}
            onChange={e => editDraft({ isolated: e.target.checked })} />{t("Use a separate Git worktree")}</label>
          <p className="field-hint">{draft.isolated ? t("Starts from the last commit. Review and remove the worktree when finished.")
            : t("Keep this workspace unchanged until all shared reviews finish.")}</p>
          <div hidden={readOnly}>
            <label>{t("Allowed files")}<span className="field-hint">{t("One exact file path per line, relative to the project. Leave blank to allow edits throughout the workspace.")}</span>
              <textarea rows="3" name="paths" disabled={readOnly} value={draft.paths} onChange={e => editDraft({ paths: e.target.value })} /></label>
          </div>
          <label>{t("Task instructions")}<textarea rows="4" name="prompt" required maxLength="32768"
            value={draft.prompt} onChange={e => editDraft({ prompt: e.target.value })} placeholder={t("Describe the task, constraints, and expected output")} /></label>
          <p className="ai-boundary">{t("Running this task may send project content to the model provider and incur usage or cost. Git changes are checked after execution.")}</p>
          <div className="ai-label ai-delegate-submit">
            <label className="checkbox"><input type="checkbox" name="consent" required checked={consent}
              disabled={!chosen || busy || loading || !!probeError} onChange={e => authorize(e.target.checked ? draft : null)} />{t("I authorize this task and model with {permission} permission.", { permission: permissionName(tool, permission, t) })}</label>
            <button className="button primary" disabled={Boolean(hint)}>{t("Start delegation")}</button>
          </div>
          {hint && <p className="ai-readiness" aria-live="polite">{hint}</p>}
        </form>
      </>}
    </div>
  </section>;
}

function PermissionWarning() {
  const { t } = useLocale();
  return <p className="ai-warning" role="alert">{t("This permission removes sandbox protection and skips approval prompts. Commands may affect files outside the project. A Git worktree does not prevent this.")}</p>;
}
