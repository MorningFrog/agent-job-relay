import React, { useEffect, useState } from "react";
import { api, observeTask, streamSessions } from "../transport.js";
import { Icon } from "./Icons.jsx";
import {
  date,
  sessionNames,
  resumeNames,
  quotaQueryNames,
  windowLabel,
  filterSessions,
  bulkTargets,
} from "../view.js";
import "./SessionsPage.css";

function SessionBadge({ state }) {
  return (
    <span className={`badge session-state ${state}`}>
      <i />
      {sessionNames[state] || state}
    </span>
  );
}

export function QuotaPanel({ quota }) {
  const windows = quota?.snapshot?.windows || [];
  const status = quota?.query_status || "pending";
  return (
    <section className="panel sessions-quota" aria-label="账户额度">
      <div className="section-heading">
        <h2>账户额度</h2>
        <span className={`badge quota-status ${status}`}>
          <i />
          {quotaQueryNames[status] || status}
        </span>
      </div>
      {!quota && (
        <p className="muted small sessions-quota-empty">尚未获取额度快照；运行时连接后自动查询。</p>
      )}
      {quota && (
        <div className="quota-body">
          <p className="muted small">
            账户 {quota.account_id ? quota.account_id.slice(0, 8) : "未知"} · 查询于 {date(quota.fetched_at)}
            {quota.ordinary_usage_allowed === false && " · 普通使用权限受限"}
          </p>
          {quota.detail && <p className="notice" role="alert">{quota.detail}</p>}
          {!windows.length && <p className="muted small">当前响应未包含额度窗口。</p>}
          <ul className="quota-windows">
            {windows.map((w, i) => (
              <li key={`${w.limit_id}-${w.label}-${i}`} className={w.exhausted ? "exhausted" : ""}>
                <div className="quota-window-head">
                  <strong>{windowLabel(w)}</strong>
                  <span>{w.used_percent}%{w.exhausted ? " · 已耗尽" : ""}</span>
                </div>
                <div className="quota-bar" aria-hidden="true">
                  <span style={{ width: `${Math.min(100, Math.max(0, w.used_percent))}%` }} />
                </div>
                <small className="muted">重置时间 {date(w.resets_at)}</small>
              </li>
            ))}
          </ul>
          {quota.earliest_reset_at && (
            <p className="muted small">最早可能恢复：{date(quota.earliest_reset_at)}（重置后仍需重新验证实际额度）</p>
          )}
        </div>
      )}
    </section>
  );
}

export function SessionDetail({ session, busy, mutate, close }) {
  const resume = session?.resume;
  const attempts = session?.resume_attempts || [];
  return (
    <aside className="panel session-detail" id="session-detail" aria-label="会话详情">
      <div className="section-heading">
        <h2 title={session.name}>{session.name || session.thread_id}</h2>
        <button className="icon-button" aria-label="关闭详情" onClick={close}>
          <Icon name="close" />
        </button>
      </div>
      <div className="session-detail-body">
        <div className="session-detail-state">
          <SessionBadge state={session.state} />
          <span className="muted small">{session.state_basis}</span>
        </div>
        <dl className="session-facts">
          <div><dt>Thread</dt><dd><code>{session.thread_id}</code></dd></div>
          <div><dt>工作区</dt><dd title={session.cwd}>{session.cwd || "—"}</dd></div>
          <div><dt>来源</dt><dd>{[session.originator, session.source].filter(Boolean).join(" · ") || "—"}</dd></div>
          <div><dt>模式</dt><dd>{session.mode === "goal" ? "Goal" : "Normal"}{session.goal_status ? ` · ${session.goal_status}` : ""}</dd></div>
          <div><dt>创建</dt><dd>{date(session.created_at)}</dd></div>
          <div><dt>更新</dt><dd>{date(session.updated_at)}</dd></div>
          <div><dt>最后 Turn</dt><dd>{session.last_turn_id ? <code>{session.last_turn_id}</code> : "—"}{session.last_turn_status ? ` · ${session.last_turn_status}` : ""}</dd></div>
          {session.last_error_kind && <div><dt>错误类型</dt><dd>{session.last_error_kind}</dd></div>}
          <div><dt>策略来源</dt><dd>{session.policy_source === "manual" ? "用户手动设置" : session.policy_source === "inherited" ? "继承创建时默认" : "历史会话默认关闭"}</dd></div>
        </dl>
        <label className="session-policy-toggle">
          <input
            type="checkbox"
            checked={Boolean(session.auto_resume)}
            disabled={busy}
            onChange={(e) => mutate({ op: "codex_session_policy", thread_id: session.thread_id, enabled: e.target.checked })}
          />
          额度耗尽后自动恢复此会话
        </label>
        <h3>恢复计划</h3>
        {resume ? (
          <dl className="session-facts">
            <div><dt>状态</dt><dd>{resumeNames[resume.status] || resume.status}</dd></div>
            <div><dt>中断标识</dt><dd><code>{resume.interruption_id}</code></dd></div>
            <div><dt>中断时间</dt><dd>{date(resume.interrupted_at)}</dd></div>
            <div><dt>预计恢复</dt><dd>{date(resume.earliest_resume_at)}</dd></div>
            <div><dt>尝试次数</dt><dd>{resume.attempts}</dd></div>
            {resume.resume_turn_id && <div><dt>恢复 Turn</dt><dd><code>{resume.resume_turn_id}</code></dd></div>}
            {resume.detail && <div><dt>说明</dt><dd>{resume.detail}</dd></div>}
          </dl>
        ) : (
          <p className="muted small">当前没有恢复任务；仅额度耗尽且启用自动恢复的会话会进入队列。</p>
        )}
        <div className="session-detail-actions">
          <button className="button" disabled={busy} onClick={() => mutate({ op: "codex_session_refresh" })}>刷新状态</button>
          {resume?.status === "waiting" && (
            <button className="button danger" disabled={busy} onClick={() => mutate({ op: "codex_resume_cancel", thread_id: session.thread_id })}>取消等待恢复</button>
          )}
          {resume?.status === "attention" && (
            <button className="button primary" disabled={busy} onClick={() => mutate({ op: "codex_resume_retry", thread_id: session.thread_id })}>显式重试</button>
          )}
        </div>
        {attempts.length > 0 && (
          <>
            <h3>最近恢复记录</h3>
            <ul className="resume-attempts">
              {attempts.map((a, i) => (
                <li key={i}>
                  <strong>{a.action} · {a.outcome}</strong>
                  <small className="muted">{date(a.at)}</small>
                  {a.evidence && <p>{a.evidence}</p>}
                </li>
              ))}
            </ul>
          </>
        )}
      </div>
    </aside>
  );
}

export function SessionsPage({ token, onConnection }) {
  const [overview, setOverview] = useState(null);
  const [detail, setDetail] = useState(null);
  const [selected, setSelected] = useState(null);
  const [error, setError] = useState("");
  const [actionError, setActionError] = useState("");
  const [busy, setBusy] = useState(false);
  const [filters, setFilters] = useState({ state: "all", source: "", workspace: "", mode: "all" });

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
            <input aria-label="筛选来源" placeholder="来源…" value={filters.source} onChange={(e) => setFilters({ ...filters, source: e.target.value })} />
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
              <span>来源</span>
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
                <span className="session-source" title={s.originator}>{s.source || s.originator || "—"}</span>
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
                      {s.resume.status === "waiting" && <small>{date(s.resume.earliest_resume_at)}</small>}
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
                  ? "试试其他状态、来源或工作区筛选。"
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