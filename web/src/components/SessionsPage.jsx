import React, { useEffect, useState } from "react";
import { api, observeTask, streamSessions } from "../transport.js";
import { Icon } from "./Icons.jsx";
import {
  date,
  sessionNames,
  resumeNames,
  filterSessions,
  bulkTargets,
} from "../view.js";
import { SessionDetail, SessionBadge } from "./SessionDetail.jsx";
import { QuotaPanel } from "./QuotaPanel.jsx";
import { DeferredMessages } from "./DeferredMessages.jsx";
import "./SessionsPage.css";

export function SessionsPage({ token, onConnection }) {
  const [overview, setOverview] = useState(null);
  const [detail, setDetail] = useState(null);
  const [selected, setSelected] = useState(null);
  const [error, setError] = useState("");
  const [actionError, setActionError] = useState("");
  const [busy, setBusy] = useState(false);
  const [filters, setFilters] = useState({ state: "all", workspace: "", mode: "all" });

  useEffect(
    () =>
      observeTask({
        job: selected,
        token,
        onSample: (value) => {
          setOverview(value.overview);
          setDetail(value.detail);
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
  const targets = bulkTargets(displayed);
  const runtime = settings?.runtime_connection;

  async function mutate(body) {
    setBusy(true);
    setActionError("");
    try {
      await api(body, token);
      return true;
    } catch (e) {
      setActionError(e.message);
      return false;
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="sessions-layout">
      <section className="panel sessions-settings" aria-label="自动恢复全局设置">
        <div className="section-heading">
          <h2>自动恢复</h2>
          {runtime && (
            <span className={`badge runtime-connection ${runtime.state}`}>
              <i />
              {runtime.state === "connected" ? "Codex 已连接" : runtime.state === "disconnected" ? "Codex 连接中断" : "Codex 状态未知"}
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
              新会话默认启用自动恢复
            </label>
            <p className="muted small">仅影响之后创建的新会话；已有会话（包括等待额度恢复的会话）保持各自设置。首次安装前的历史会话默认关闭。</p>
          </div>
          <label className="sessions-concurrency">
            每账户同时恢复数
            <select
              aria-label="每账户同时恢复数"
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
      <QuotaPanel quota={quota} />
      <DeferredMessages token={token} quota={quota} messages={overview?.messages || []} sessions={sessions} />
      {(error || actionError) && (
        <div className="error" role="alert">
          <span>{actionError || error}</span>
          <button className="icon-button" aria-label="关闭提示" onClick={() => { setError(""); setActionError(""); }}>
            <Icon name="close" />
          </button>
        </div>
      )}
      <div className={`workspace ${selected && detail ? "with-detail" : ""}`}>
        <section className="panel task-panel" aria-label="Codex 会话列表">
          <div className="section-heading">
            <h2>会话<span className="count">{sessions.length}</span></h2>
            <button className="button" disabled={busy} onClick={() => mutate({ op: "codex_session_refresh" })}>
              <Icon name="pulse" size={14} />
              立即扫描
            </button>
          </div>
          <div className="toolbar sessions-filters">
            <select aria-label="筛选会话状态" value={filters.state} onChange={(e) => setFilters({ ...filters, state: e.target.value })}>
              <option value="all">所有状态</option>
              {Object.entries(sessionNames).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
            </select>
            <select aria-label="筛选会话模式" value={filters.mode} onChange={(e) => setFilters({ ...filters, mode: e.target.value })}>
              <option value="all">所有模式</option>
              <option value="normal">Normal</option>
              <option value="goal">Goal</option>
            </select>
            <input aria-label="筛选工作区" placeholder="工作区…" value={filters.workspace} onChange={(e) => setFilters({ ...filters, workspace: e.target.value })} />
          </div>
          {targets.length > 0 && (
            <div className="sessions-bulk">
              <span className="muted small">{targets.length} 个会话因额度耗尽暂停</span>
              <button className="button primary" disabled={busy} onClick={() => mutate({ op: "codex_sessions_bulk_policy", thread_ids: targets, enabled: true })}>批量启用自动恢复</button>
              <button className="button" disabled={busy} onClick={() => mutate({ op: "codex_sessions_bulk_policy", thread_ids: targets, enabled: false })}>批量禁用</button>
            </div>
          )}
          <div className="task-table sessions-table">
            <div className="table-heading">
              <span>会话 / 工作区</span>
              <span>模式</span>
              <span>状态</span>
              <span>自动恢复</span>
              <span>恢复计划</span>
              <span>更新</span>
            </div>
            {displayed.map((s) => (
              <div key={s.thread_id} className={`session-row ${selected === s.thread_id ? "chosen" : ""}`}>
                <button
                  className="session-main"
                  aria-label={`${s.name || s.thread_id} · ${sessionNames[s.state] || s.state}`}
                  aria-expanded={selected === s.thread_id}
                  aria-controls={selected === s.thread_id ? "session-detail" : undefined}
                  onClick={() => setSelected(selected === s.thread_id ? null : s.thread_id)}
                >
                  <span className="command-icon"><Icon name="terminal" /></span>
                  <span>
                    <strong title={s.name || s.thread_id}>{s.name || s.thread_id.slice(0, 8)}</strong>
                    <small title={s.cwd}>{s.cwd}</small>
                  </span>
                </button>
                <span className="session-mode">{s.mode === "goal" ? "Goal" : "Normal"}</span>
                <SessionBadge state={s.state} />
                <input
                  type="checkbox"
                  className="session-auto"
                  aria-label={`自动恢复 ${s.name || s.thread_id}`}
                  checked={Boolean(s.auto_resume)}
                  disabled={busy}
                  onChange={(e) => mutate({ op: "codex_session_policy", thread_id: s.thread_id, enabled: e.target.checked })}
                />
                <span className="session-resume">
                  {s.resume ? (
                    <>
                      <strong className={`resume-status ${s.resume.status}`}>{resumeNames[s.resume.status] || s.resume.status}</strong>
                      {s.resume.status === "waiting" && s.resume.earliest_resume_at > 0 && (
                        <small>{s.resume.attempts ? "重试" : "预计重置"} {date(s.resume.earliest_resume_at)}</small>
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
              <h3>{sessions.length ? "没有匹配的会话" : "尚未发现 Codex 会话"}</h3>
              <p>
                {sessions.length
                  ? "试试其他状态、模式或工作区筛选。"
                  : "运行时连接本机 Codex 后自动发现会话，无需手动注册 Thread ID。"}
              </p>
            </div>
          )}
        </section>
        {selected && detail && (
          <SessionDetail
            session={detail}
            busy={busy}
            mutate={mutate}
            close={() => { setSelected(null); setDetail(null); }}
          />
        )}
      </div>
    </div>
  );
}
