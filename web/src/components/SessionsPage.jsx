import React, { useEffect, useRef, useState } from "react";
import { pathLabels, visibleText } from "../paths.js";
import { useLocale } from "../LocaleProvider.jsx";
import { api, observeTask, streamSessions } from "../transport.js";
import { Icon } from "./Icons.jsx";
import {
  sessionNames,
  resumeNames,
  filterSessions,
  bulkTargets,
} from "../view.js";
import { SessionDetail, SessionBadge } from "./SessionDetail.jsx";
import { QuotaPanel } from "./QuotaPanel.jsx";
import { DeferredMessages } from "./DeferredMessages.jsx";
import "./SessionsPage.css";

export function SessionsPage({ openQuota, token, onConnection }) {
  const { t, date, formatError } = useLocale();
  const [overview, setOverview] = useState(null);
  const [sample, setSample] = useState(null);
  const [selected, setSelected] = useState(null);
  const detail = sample?.thread_id === selected ? sample : null;
  const [error, setError] = useState("");
  const [actionError, setActionError] = useState("");
  const [busy, setBusy] = useState(false);
  const [filters, setFilters] = useState({ state: "all", workspace: "", mode: "all" });
  const returnFocusSession = useRef(null);
  const scrolledSession = useRef(null);
  const sessionsFiltered = filters.state !== "all" || filters.mode !== "all" || Boolean(filters.workspace);
  function clearFilters() {
    setFilters({ state: "all", workspace: "", mode: "all" });
  }
  function closeSessionDetail() {
    returnFocusSession.current = selected;
    scrolledSession.current = null;
    setSelected(null);
    setSample(null);
  }
  useEffect(() => {
    if (selected && detail) {
      returnFocusSession.current = null;
      if (scrolledSession.current !== selected) {
        scrolledSession.current = selected;
        if (globalThis.matchMedia?.("(max-width: 1250px)")?.matches) {
          const behavior = globalThis.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches ? "auto" : "smooth";
          document.getElementById("session-detail")?.scrollIntoView?.({ block: "nearest", behavior });
        }
      }
    } else if (!selected) {
      scrolledSession.current = null;
      if (returnFocusSession.current) {
        const id = returnFocusSession.current;
        returnFocusSession.current = null;
        const row = [...document.querySelectorAll(".session-main[data-thread-id]")].find(
          (el) => el.dataset.threadId === id,
        );
        row?.focus?.({ preventScroll: !globalThis.matchMedia?.("(max-width: 1250px)")?.matches });
      }
    }
  }, [selected, detail]);

  useEffect(
    () =>
      observeTask({
        job: selected,
        token,
        onSample: (value) => {
          setOverview(value.overview);
          setSample(value.detail);
        },
        onConnection,
        onError: setError,
        open: streamSessions,
      }),
    [token, selected, onConnection],
  );

  const settings = overview?.settings;
  const quota = overview?.quota;
  const sessions = overview?.sessions || [];
  const displayed = filterSessions(sessions, filters);
  const folders = pathLabels(displayed.map(session => session.cwd)).map(visibleText);
  const targets = bulkTargets(displayed);
  const runtime = settings?.runtime_connection;

  async function mutate(body) {
    setBusy(true);
    setActionError("");
    try {
      await api(body, token);
      return true;
    } catch (e) {
      setActionError(e);
      return false;
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="sessions-layout">
      <section className="panel sessions-settings" aria-label={t("Global auto-resume settings")}>
        <div className="section-heading">
          <h2>{t("Auto-resume")}</h2>
          {runtime && (
            <span className={`badge runtime-connection ${runtime.state}`}>
              <i />
              {runtime.state === "connected" ? t("Codex connected") : runtime.state === "disconnected" ? t("Codex disconnected") : t("Codex status unknown")}
            </span>
          )}
        </div>
        <div className="sessions-settings-body">
          <div className="session-default-policy">
            <label className="session-policy-toggle">
              <input
                type="checkbox"
                checked={Boolean(settings?.default_auto_resume)}
                disabled={busy || !settings}
                onChange={(e) => mutate({ op: "codex_session_settings", default_auto_resume: e.target.checked })}
              />
              {t("Enable auto-resume for new sessions by default")}
            </label>
            <p className="muted small">{t("Applies to future sessions. Existing sessions keep their settings, including those waiting for quota. Sessions from before the first installation default to off.")}</p>
          </div>
          <label className="sessions-concurrency">{t("Concurrent resumes per account")}<select
              aria-label={t("Concurrent resumes per account")}
              value={settings?.resume_concurrency ?? 1}
              disabled={busy || !settings}
              onChange={(e) => mutate({ op: "codex_session_settings", resume_concurrency: Number(e.target.value) })}
            >
              {[1, 2, 3, 4, 5, 6, 7, 8].map((n) => <option key={n} value={n}>{n}</option>)}
            </select>
          </label>
          {runtime?.state === "disconnected" && runtime.detail && (
            <p className="notice" role="alert">{runtime.detail}</p>
          )}
        </div>
      </section>
      <QuotaPanel quota={quota} openQuota={openQuota} />
      <DeferredMessages token={token} quota={quota} messages={overview?.messages || []} sessions={sessions} />
      {(error || actionError) && (
        <div className="error" role="alert">
          <span>{formatError(actionError || error)}</span>
          <button className="icon-button" aria-label={t("Dismiss message")} onClick={() => { setError(""); setActionError(""); }}>
            <Icon name="close" />
          </button>
        </div>
      )}
      <div className={`workspace ${selected && detail ? "with-detail" : ""}`}>
        <section className="panel task-panel" aria-label={t("Codex session list")}>
          <div className="section-heading">
            <h2>{t("Sessions")}<span className="count">{sessionsFiltered ? `${displayed.length} / ${sessions.length}` : sessions.length}</span></h2>
            <button className="button" disabled={busy} onClick={() => mutate({ op: "codex_session_refresh" })}>
              <Icon name="pulse" size={14} />{t("Scan now")}</button>
          </div>
          <div className="toolbar sessions-filters">
            <select aria-label={t("Filter by session status")} value={filters.state} onChange={(e) => setFilters({ ...filters, state: e.target.value })}>
              <option value="all">{t("All statuses")}</option>
              {Object.entries(sessionNames).map(([key, label]) => <option key={key} value={key}>{t(label)}</option>)}
            </select>
            <select aria-label={t("Filter by session mode")} value={filters.mode} onChange={(e) => setFilters({ ...filters, mode: e.target.value })}>
              <option value="all">{t("All modes")}</option>
              <option value="normal">{t("Normal chat")}</option>
              <option value="goal">Goal</option>
            </select>
            <input aria-label={t("Filter by workspace")} placeholder={t("Workspace directory…")} value={filters.workspace} onChange={(e) => setFilters({ ...filters, workspace: e.target.value })} />
            {sessionsFiltered && displayed.length > 0 && <button type="button" className="button" onClick={clearFilters}>{t("Clear filters")}</button>}
          </div>
          {sessionsFiltered && (
            <p className="muted small sessions-filter-status" aria-live="polite">
              {t("Showing {shown} of {total} sessions", { shown: displayed.length, total: sessions.length })}
            </p>
          )}
          {targets.length > 0 && (
            <div className="sessions-bulk">
              <span className="muted small">{t("Sessions paused by quota: {length}", { length: targets.length })}</span>
              <button className="button primary" disabled={busy} onClick={() => mutate({ op: "codex_sessions_bulk_policy", thread_ids: targets, enabled: true })}>{t("Enable auto-resume for these sessions")}</button>
              <button className="button" disabled={busy} onClick={() => mutate({ op: "codex_sessions_bulk_policy", thread_ids: targets, enabled: false })}>{t("Disable for these sessions")}</button>
            </div>
          )}
          <div className="task-table sessions-table">
            <div className="table-heading">
              <span>{t("Session / Workspace")}</span>
              <span>{t("Mode")}</span>
              <span>{t("Status")}</span>
              <span>{t("Auto-resume")}</span>
              <span>{t("Resume plan")}</span>
              <span>{t("Updated")}</span>
            </div>
            {displayed.map((s, index) => (
              <div key={s.thread_id} className={`session-row ${selected === s.thread_id ? "chosen" : ""}`}>
                <button
                  data-thread-id={s.thread_id}
                  className="session-main"
                  aria-label={`${s.name || s.thread_id} · ${folders[index]} · ${t(sessionNames[s.state]) || s.state}`}
                  aria-expanded={selected === s.thread_id}
                  aria-controls={selected === s.thread_id ? "session-detail" : undefined}
                  onClick={() => selected === s.thread_id ? closeSessionDetail() : setSelected(s.thread_id)}
                >
                  <span className="command-icon"><Icon name="chat" /></span>
                  <span>
                    <strong title={s.name || s.thread_id}>{s.name?.trim() || t("Untitled session")}</strong>
                    <small title={visibleText(s.cwd)}><Icon name="folder" size={15} /><bdi>{folders[index] || t("No project folder reported")}</bdi></small>
                  </span>
                </button>
                <span className="session-mode">{s.mode === "goal" ? "Goal" : t("Normal chat")}</span>
                <SessionBadge state={s.state} />
                <input
                  type="checkbox"
                  className="session-auto"
                  aria-label={t("Auto-resume {value}", { value: [s.name || s.thread_id, folders[index]].filter(Boolean).join(" · ") })}
                  checked={Boolean(s.auto_resume)}
                  disabled={busy}
                  onChange={(e) => mutate({ op: "codex_session_policy", thread_id: s.thread_id, enabled: e.target.checked })}
                />
                <span className="session-resume">
                  {s.resume ? (
                    <>
                      <strong className={`resume-status ${s.resume.status}`}>{t(resumeNames[s.resume.status]) || s.resume.status}</strong>
                      {s.resume.status === "waiting" && s.resume.earliest_resume_at > 0 && (
                        <small>{s.resume.attempts ? t("Retry") : t("Estimated reset")} {date(s.resume.earliest_resume_at)}</small>
                      )}
                    </>
                  ) : (
                    <span className="muted">—</span>
                  )}
                </span>
                <span className="session-updated muted small">{date(s.updated_at)}</span>
              </div>
            ))}
          </div>
          {!displayed.length && (
            <div className="empty">
              <Icon name="terminal" size={32} />
              <h3>{sessionsFiltered || sessions.length ? t("No matching sessions") : t("No Codex sessions discovered yet")}</h3>
              <p>
                {sessionsFiltered || sessions.length
                  ? t("Try a different status, mode or workspace filter.")
                  : t("The runtime finds sessions when it connects to local Codex.")}
              </p>
              {sessionsFiltered && <button type="button" className="button empty-action" onClick={clearFilters}>{t("Clear filters")}</button>}
            </div>
          )}
        </section>
        {selected && detail && (
          <SessionDetail
            session={detail}
            busy={busy}
            mutate={mutate}
            close={closeSessionDetail}
          />
        )}
      </div>
    </div>
  );
}
