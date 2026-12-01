import React from "react";
import { Icon } from "./Icons.jsx";
import { date, sessionNames, resumeNames } from "../view.js";

export function SessionBadge({ state }) {
  return (
    <span className={`badge session-state ${state}`}>
      <i />
      {sessionNames[state] || state}
    </span>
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
            {resume.status === "waiting" && <div><dt>{resume.attempts ? "下次重试" : "预计额度重置"}</dt><dd>{date(resume.earliest_resume_at)}</dd></div>}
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
