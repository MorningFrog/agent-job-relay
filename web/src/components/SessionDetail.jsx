import React from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { Icon } from "./Icons.jsx";
import { sessionNames, resumeNames } from "../view.js";

export function SessionBadge({ state }) {
  const { t } = useLocale();
  return (
    <span className={`badge session-state ${state}`}>
      <i />
      {t(sessionNames[state]) || state}
    </span>
  );
}

export function SessionDetail({ session, busy, mutate, close }) {
  const { t, date } = useLocale();
  const resume = session?.resume;
  const attempts = session?.resume_attempts || [];
  return (
    <aside
      className="panel session-detail"
      id="session-detail"
      aria-label={t("Session details")}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.defaultPrevented) return;
        if (["INPUT", "TEXTAREA", "SELECT"].includes(event.target?.tagName)) return;
        event.preventDefault();
        close();
      }}
    >
      <div className="section-heading">
        <h2 title={session.name}>{session.name || session.thread_id}</h2>
        <button className="icon-button" aria-label={t("Close details")} onClick={close}>
          <Icon name="close" />
        </button>
      </div>
      <div className="session-detail-body">
        <div className="session-detail-state">
          <SessionBadge state={session.state} />
          <span className="muted small">{session.state_basis}</span>
        </div>
        <dl className="session-facts">
          <div><dt>{t("Thread ID")}</dt><dd><code>{session.thread_id}</code></dd></div>
          <div><dt>{t("Workspace directory")}</dt><dd title={session.cwd}>{session.cwd || "—"}</dd></div>
          <div><dt>{t("Mode")}</dt><dd>{session.mode === "goal" ? "Goal" : t("Normal chat")}{session.goal_status ? ` · ${session.goal_status}` : ""}</dd></div>
          <div><dt>{t("Created")}</dt><dd>{date(session.created_at)}</dd></div>
          <div><dt>{t("Updated")}</dt><dd>{date(session.updated_at)}</dd></div>
          <div><dt>{t("Last turn")}</dt><dd>{session.last_turn_id ? <code>{session.last_turn_id}</code> : "—"}{session.last_turn_status ? ` · ${session.last_turn_status}` : ""}</dd></div>
          {session.last_error_kind && <div><dt>{t("Error type")}</dt><dd>{session.last_error_kind}</dd></div>}
          <div><dt>{t("Policy source")}</dt><dd>{session.policy_source === "manual" ? t("Set manually") : session.policy_source === "inherited" ? t("Inherited at creation") : t("Off for existing sessions")}</dd></div>
        </dl>
        <label className="session-policy-toggle">
          <input
            type="checkbox"
            checked={Boolean(session.auto_resume)}
            disabled={busy}
            onChange={(e) => mutate({ op: "codex_session_policy", thread_id: session.thread_id, enabled: e.target.checked })}
          />
          {t("Automatically resume this session after quota exhaustion")}
        </label>
        <h3>{t("Resume plan")}</h3>
        {resume ? (
          <dl className="session-facts">
            <div><dt>{t("Status")}</dt><dd>{t(resumeNames[resume.status]) || resume.status}</dd></div>
            <div><dt>{t("Interruption ID")}</dt><dd><code>{resume.interruption_id}</code></dd></div>
            <div><dt>{t("Interrupted at")}</dt><dd>{date(resume.interrupted_at)}</dd></div>
            {resume.status === "waiting" && <div><dt>{resume.attempts ? t("Next retry") : t("Estimated quota reset")}</dt><dd>{date(resume.earliest_resume_at)}</dd></div>}
            <div><dt>{t("Attempts")}</dt><dd>{resume.attempts}</dd></div>
            {resume.resume_turn_id && <div><dt>{t("Resume turn")}</dt><dd><code>{resume.resume_turn_id}</code></dd></div>}
            {resume.detail && <div><dt>{t("Details")}</dt><dd>{resume.detail}</dd></div>}
          </dl>
        ) : (
          <p className="muted small">{t("No resume scheduled. A session enters the queue when its quota is exhausted and auto-resume is enabled.")}</p>
        )}
        <div className="session-detail-actions">
          <button className="button" disabled={busy} onClick={() => mutate({ op: "codex_session_refresh" })}>{t("Refresh status")}</button>
          {resume?.status === "waiting" && (
            <button className="button danger" disabled={busy} onClick={() => mutate({ op: "codex_resume_cancel", thread_id: session.thread_id })}>{t("Cancel scheduled resume")}</button>
          )}
          {resume?.status === "attention" && (
            <button className="button primary" disabled={busy} onClick={() => mutate({ op: "codex_resume_retry", thread_id: session.thread_id })}>{t("Retry explicitly")}</button>
          )}
        </div>
        {attempts.length > 0 && (
          <>
            <h3>{t("Recent resume history")}</h3>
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
