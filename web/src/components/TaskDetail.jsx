import React from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { Icon, Badge } from "./Icons.jsx";
import { NotificationStatus } from "./NotificationStatus.jsx";
import { FeedbackStatus } from "./FeedbackStatus.jsx";
import { RuleForm } from "./RuleForm.jsx";
import { TaskProgress } from "./TaskProgress.jsx";
import { TerminalOutput } from "./TerminalOutput.jsx";
import "./TaskDetail.css";
import "./FeedbackView.css";
import { queueHint, terminal, names, phaseNames, elapsed, command, taskTitle, taskType, submittingSession, ruleSummary, isWorkflow } from "../view.js";

function eventName(kind, t) {
  switch (kind) {
    case "started": return t("Task started");
    case "chain_ready": return t("Upstream task ready");
    case "monitor_alert": return t("Monitoring rule triggered");
    case "progress": return t("Progress update");
    case "ai_target": return t("AI tool and settings");
    case "ai_result": return t("AI task result");
    default: return t(names[kind]) || kind;
  }
}

const nonDefaultTriggers = {
  failed: "on failure",
  terminal: "on end",
};

function feedbackHint(detail, t) {
  const notification = detail.notifications, feedback = detail.feedback;
  if (notification?.goal?.status === "attention" || notification?.goal?.continuation?.action === "host_control") return { text: t("Goal needs attention"), attention: true };
  if (notification?.goal?.host_pause_required || ["native_pause", "confirm_pause", "report_then_pause"].includes(notification?.goal?.continuation?.action)) return { text: t("Goal handoff pending"), attention: true };
  if (notification?.status === "dead_letter" || notification?.latest_problem?.failure_kind === "rebind_required") return { text: t("Notification needs attention"), attention: true };
  if (feedback?.visibility?.advisories?.length) return { text: t("Check output and feedback"), attention: true };
  const labels = { local_only: t("Local alerts only"), inbox_only: t("Feedback goes to the inbox"), configured: t("Intermediate feedback configured"),
    not_configured: t("No intermediate feedback configured"), goal_completion_only: t("Merged completion feedback only"), goal_feedback: t("Goal feedback configured"),
    goal_feedback_exhausted: t("Goal feedback limit reached"), goal_wait_closed: t("Goal feedback closed"), exhausted: t("Feedback limit reached"),
    unbound: t("Feedback is unbound"), binding_unavailable: t("Check feedback binding") };
  if (labels[feedback?.status]) return { text: labels[feedback.status], attention: ["unbound", "binding_unavailable"].includes(feedback.status) };
  if (notification?.status === "accepted_by_host") return { text: t("Host accepted notification"), attention: false };
  if (notification?.status === "retry_wait") return { text: t("Notification retry scheduled"), attention: false };
  return { text: t("Feedback and notifications"), attention: false };
}

export function TaskDetail({ selected, token, detail, knownJobs, busy, tab, streamName, form, grace,
  mutate, setForm, setStreamName, setTab, setGrace, closeDetail, onOpenAi, onShowChat, onSelectJob }) {
  const { t, date } = useLocale();
  const job = detail?.job;
  const active = job && !terminal.has(job.status);
  const jobById = React.useMemo(() => {
    const map = new Map();
    for (const item of knownJobs || []) map.set(item.job_id, item);
    return map;
  }, [knownJobs]);
  const [notifyOnStop, setNotifyOnStop] = React.useState(true);
  React.useEffect(() => {
    setNotifyOnStop(true);
  }, [job?.job_id]);
  const hasSessionTarget = Boolean(job?.session || detail?.feedback?.targets?.length);
  const editing = React.useRef(null);
  const rulesView = React.useRef(null);
  React.useEffect(() => {
    const previous = editing.current;
    editing.current = form;
    // Saving or cancelling removes the focused control. Leave focus alone if
    // the user moved to another control while the save was in flight.
    if (previous && !form && rulesView.current && document.activeElement === document.body) {
      const buttons = rulesView.current.querySelectorAll("[data-edit-rule]");
      const trigger = Array.from(buttons).find(button => button.dataset.editRule === (previous.id || ""));
      (trigger || document.getElementById("task-tab-rules"))?.focus();
    }
  }, [form]);
  const rules = (detail?.rules || []).filter(rule => !rule.deleted);
  const alerts = (detail?.events || []).filter(event => event.kind === "monitor_alert");
  const external = detail?.observation?.external;
  const remote = job?.command?.kind === "remote" ? job.command.remote : null;
  const remoteSpec = remote?.intent?.kind === "launch" ? remote.intent.spec : null;
  const remoteRun = external?.run || (remote?.intent?.kind === "attach" ? remote.intent.run : null);
  const hint = detail ? feedbackHint(detail, t) : null;
  const stopObservation = isWorkflow(job?.command?.kind) ||
    (job?.command?.kind === "remote" && job.command.remote?.intent?.kind === "attach" && !job.command.remote.intent.allow_stop);
  const stale = active && detail.observation?.sampled_at && Date.now() - detail.observation.sampled_at > 5000;
  return selected && <section className="panel detail" id="task-detail" aria-label={t("Task details")}
    onKeyDown={event => {
      if (event.key !== "Escape" || event.defaultPrevented || form) return;
      if (["INPUT", "TEXTAREA", "SELECT"].includes(event.target?.tagName)) return;
      event.preventDefault();
      closeDetail();
    }}>
    <div className="section-heading detail-heading">
      <div>
        {detail?.workflow ? (
          <div className="detail-breadcrumb">
            <Icon name="workflow" size={13} />
            <span className="breadcrumb-prefix">{t("Workflow")}</span>
            <span className="breadcrumb-name">{detail.workflow.title || detail.workflow.workflow_id.slice(0, 8)}</span>
            {detail.workflow.status !== "completed" && <>
              <span className="breadcrumb-sep">·</span>
              <span className={`breadcrumb-status ${detail.workflow.status}`}>{t(names[detail.workflow.status] || detail.workflow.status)}</span>
            </>}
            {detail.workflow.counts?.total != null && <>
              <span className="breadcrumb-sep">·</span>
              <span className="breadcrumb-count">{t("{completed}/{total} completed", { completed: detail.workflow.counts.completed || 0, total: detail.workflow.counts.total })}</span>
            </>}
          </div>
        ) : (
          <span className="eyebrow">{t("Task details")}</span>
        )}
        <h2>{job ? taskTitle(job, t) : t("Loading…")}</h2>
      </div>
      <button className="icon-button" aria-label={t("Close task details")} onClick={closeDetail}><Icon name="close" /></button>
    </div>
    {job && <>
      <div className="detail-overview">
        <div className="detail-status"><Badge status={job.status} />
          <span className="detail-meta">
            <span>{taskType(job, t)}</span>
            <span>{elapsed(job, t)}</span>
            {(job.scheduling || job.reconnecting || (job.status === "queued" && job.queue)) && <span>
              {queueHint(job, t) || t("Queue position {position}", { position: job.queue?.position })}
              {job.queue && !job.run?.started_at && job.scheduling?.reason !== "waiting_on_upstream" && <> · {t("Deadline {expiresAt}", { expiresAt: date(job.queue.expires_at) })}</>}
            </span>}
            {job.exit_code != null && <span className={job.exit_code !== 0 ? "detail-exit-fail" : undefined}>{t("Exit code {exitCode}", { exitCode: job.exit_code })}</span>}
            {(job.deps?.state === "skipped" || job.deps?.state === "cancelled") && <span className="detail-skip-reason">{t(job.deps.state === "skipped" ? "Skipped by upstream" : "Chain cancelled")}</span>}
            {detail.stop && <span>{active ? t(phaseNames[detail.observation?.stop_phase]) || t("Stop requested") : detail.observation?.stop_phase === "forced" ? t("Force stopped") : t("Ended")}</span>}
            {!job.session && <span className="detail-no-session"><bdi>{submittingSession(job, t)}</bdi></span>}
          </span>
        </div>
        {active ? <div className="detail-stop">
          {hasSessionTarget && <label className="stop-notify" title={t("Send a message to the session when this task stops")}>
            <input type="checkbox" disabled={busy} checked={notifyOnStop} onChange={event => setNotifyOnStop(event.target.checked)} />
            <span>{t("Notify session")}</span>
          </label>}
          <select aria-label={t("Stop grace period")} title={t("Grace period before forced stop")} value={grace} onChange={event => setGrace(Number(event.target.value))}>
            <option value="5">{t("5 s grace period")}</option><option value="30">{t("30 s grace period")}</option><option value="60">{t("60 s grace period")}</option><option value="0">{t("Force stop now")}</option>
          </select>
          <button className="button danger" disabled={busy} onClick={() => mutate({
            op: "stop",
            job_id: job.job_id,
            grace_seconds: grace,
            wait_seconds: 0,
            ...(hasSessionTarget && !notifyOnStop ? { notify: false } : {}),
          })}>
            <Icon name="stop" size={13} />{stopObservation ? t("Stop observing") : t("Stop task")}
          </button>
        </div> : (hint && !hint.attention && tab !== "feedback" && (
          <button className="detail-feedback-link subtle" onClick={() => setTab("feedback")}>
            {hint.text}<Icon name="arrow" size={12} />
          </button>
        ))}
      </div>
      {job.session && <div className="detail-origin">
        <span className="detail-origin-label"><Icon name="chat" size={13} />{t("Submitting session") + " · "}<bdi>{submittingSession(job, t)}</bdi></span>
        <button className="text-action" onClick={() => onShowChat(job)}>{t("Show chat tasks")}</button>
      </div>}
      {job.queue && job.status === "timeout" && !job.run?.started_at && <p className="sample-warning detail-warning">{t("The queue deadline expired before the task started.")}</p>}
      {((hint?.attention && tab !== "feedback") || stale || external?.evidence_stale) && <div className="detail-signals">
        {hint?.attention && tab !== "feedback" && <button className="detail-feedback-link needs-attention" onClick={() => setTab("feedback")}>
          <Icon name="bell" size={13} />{hint.text}<Icon name="arrow" size={12} />
        </button>}
        {(stale || external?.evidence_stale) && <span className="sample-warning">{external ? t("Remote evidence unverified") : t("Runner sample unverified")}</span>}
      </div>}
      {(job.deps?.root_cause || job.deps?.edges?.length > 0 || detail.downstream?.length > 0) && <div className="detail-relations">
        {job.deps?.root_cause && (() => {
          const cause = job.deps.root_cause;
          const causeJob = jobById.get(cause.job_id);
          const causeLabel = causeJob ? taskTitle(causeJob, t) : cause.job_id.slice(0, 8);
          const causeContent = <>
            <i className={`status-dot ${cause.status}`} />
            <span className="rel-title">{causeLabel}</span>
            {causeJob && <code className="rel-id">{cause.job_id.slice(0, 8)}</code>}
            {onSelectJob && <Icon name="arrow" size={12} />}
          </>;
          return (
            <div className="relation-row">
              <span className="relation-label relation-cause-label">{t("Root cause: {status}", { status: t(names[cause.status] || cause.status) })}</span>
              <div className="relation-value relation-cause-value">
                {cause.exit_code != null && <span className="relation-cause-code">{t("Exit code {exitCode}", { exitCode: cause.exit_code })}</span>}
                {onSelectJob
                  ? <button type="button" className="rel-link cause" onClick={() => onSelectJob(cause.job_id)}>{causeContent}</button>
                  : <span className="rel-link cause static">{causeContent}</span>}
              </div>
            </div>
          );
        })()}
        {job.deps?.edges?.length > 0 && <div className="relation-row">
          <span className="relation-label">
            {job.deps.edges.length > 1 && job.deps.join === "any"
              ? t("Any upstream ({count})", { count: job.deps.edges.length })
              : t("Upstream ({count})", { count: job.deps.edges.length })}
          </span>
          <div className="relation-value relation-links">
            {job.deps.edges.map((edge) => {
              const upJob = jobById.get(edge.after_job_id);
              const knownStatus = edge.outcome?.status || upJob?.status || null;
              const dotStatus = knownStatus || (edge.state === "waiting" ? "queued" : "completed");
              const upLabel = upJob ? taskTitle(upJob, t) : t("Upstream {id}", { id: edge.after_job_id.slice(0, 8) });
              const triggerNote = nonDefaultTriggers[edge.on] ? t(nonDefaultTriggers[edge.on]) : null;
              const content = <>
                <i className={`status-dot ${dotStatus}`} />
                <span className="rel-title">{upLabel}</span>
                {knownStatus && <span className={`rel-status ${knownStatus}`}>{t(names[knownStatus] || knownStatus)}</span>}
                {triggerNote && <span className="rel-meta">{triggerNote}</span>}
              </>;
              return onSelectJob ? (
                <button key={edge.after_job_id} type="button" className="rel-link" onClick={() => onSelectJob(edge.after_job_id)}>
                  {content}
                </button>
              ) : (
                <span key={edge.after_job_id} className="rel-link static">{content}</span>
              );
            })}
          </div>
        </div>}
        {detail.downstream?.length > 0 && <div className="relation-row">
          <span className="relation-label">{t("Downstream tasks ({count})", { count: detail.downstream.length })}</span>
          <div className="relation-value relation-links">
            {detail.downstream.map((child) => {
              const content = <>
                <i className={`status-dot ${child.status}`} />
                <span className="rel-title">{child.title || child.key || child.job_id.slice(0, 8)}</span>
                <span className={`rel-status ${child.status}`}>{t(names[child.status] || child.status)}</span>
              </>;
              return onSelectJob ? (
                <button key={child.job_id} type="button" className="rel-link" onClick={() => onSelectJob(child.job_id)}>
                  {content}
                </button>
              ) : (
                <span key={child.job_id} className="rel-link static">{content}</span>
              );
            })}
          </div>
        </div>}
      </div>}
      <div className="tabs detail-tabs" role="tablist" aria-label={t("Task detail tabs")}>
        {[["output", t("Output")], ["progress", t("Progress")], ["feedback", t("Feedback")], ["rules", t("Rules")], ["events", t("Events")]].map(([id, label]) =>
          <button key={id} role="tab" id={`task-tab-${id}`} aria-selected={tab === id} aria-controls="task-tab-content"
            className={tab === id ? "active" : ""} tabIndex={tab === id ? 0 : -1}
            onKeyDown={event => {
              const tabs = [...event.currentTarget.parentElement.querySelectorAll('[role="tab"]')];
              const index = tabs.indexOf(event.currentTarget);
              const next = event.key === "ArrowRight" ? (index + 1) % tabs.length : event.key === "ArrowLeft" ? (index + tabs.length - 1) % tabs.length : event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : null;
              if (next != null) { event.preventDefault(); tabs[next].click(); tabs[next].focus(); }
            }} onClick={() => setTab(id)}>
            {label}{id === "rules" && rules.length > 0 && <span className="tab-count">{rules.filter(rule => rule.enabled).length}</span>}
            {((id === "feedback" && hint?.attention) || (id === "events" && alerts.length > 0)) && <span className="tab-dot" aria-label={t("Review needed")} />}
          </button>)}
      </div>
      <div id="task-tab-content" role="tabpanel" aria-labelledby={`task-tab-${tab}`}>
        {tab === "output" && <TerminalOutput key={job.job_id} job={job} observation={detail.observation} active={active}
          streamName={streamName} setStreamName={setStreamName} token={token} onOpenAi={onOpenAi} />}
        {tab === "progress" && <TaskProgress detail={detail} />}
        {tab === "feedback" && <div className="feedback-view" key={job.job_id}>
          <NotificationStatus detail={detail} token={token} />
          <FeedbackStatus feedback={detail.feedback} active={active}
            external={job.command?.kind === "remote" || isWorkflow(job.command?.kind) ? job.command.kind : null}
            configure={preset => { setTab("rules"); setForm(preset === "manage" ? null : { preset }); }} />
          {!detail.notifications && !detail.feedback && <p className="feedback-muted">{t("No feedback or notification information")}</p>}
        </div>}
        {tab === "rules" && (
          <div className="rules-view" ref={rulesView}>
            {active && !form && (
              <button
                className="button primary"
                data-edit-rule=""
                onClick={() => setForm({})}
              >
                <Icon name="plus" size={16} />{t("Add rule")}</button>
            )}
            {form && (
              <RuleForm
                externalKind={
                  job.command?.kind === "remote" ||
                  isWorkflow(job.command?.kind)
                    ? job.command.kind
                    : null
                }
                key={form.id || form.preset || "new"}
                existing={form.id ? form : null}
                preset={form.preset}
                close={() => setForm(null)}
                busy={busy}
                save={(spec) =>
                  mutate({
                    op: "monitor",
                    job_id: job.job_id,
                    mutation: form.id
                      ? {
                          kind: "update",
                          rule_id: form.id,
                          expected_revision: form.revision,
                          rule: spec,
                        }
                      : { kind: "add", rule: spec },
                  })
                }
              />
            )}
            {!rules.length && !form && (
              <div className="empty compact">
                <Icon name="shield" size={28} />
                <h3>{t("Monitor with runner rules")}</h3>
                <p>{t("Set rules based on silence, output text or elapsed runtime. The runner can monitor while the Agent is offline.")}</p>
              </div>
            )}
            {rules.map((r) => (
              <article className="rule-card" key={r.id}>
                <div className="rule-top">
                  <strong>{ruleSummary(r.spec, t)}</strong>
                  <span
                    className={`rule-state ${r.triggered_revision === r.revision ? "triggered" : ""}`}
                  >
                    {!r.enabled
                      ? t("Disabled")
                      : r.applied_revision !== r.revision
                        ? t("Waiting to apply")
                        : r.triggered_revision === r.revision
                          ? r.spec.condition.kind === "progress"
                            ? t("Monitoring · Feedback sent or recorded")
                            : t("Triggered")
                          : t("Applied")}
                  </span>
                </div>
                <p>
                  {r.spec.action === "stop"
                    ? t("Stop task · {graceSeconds} s grace period", { graceSeconds: r.spec.grace_seconds })
                    : t("Record a local alert")}
                  {r.spec.notify_agent ? t(" · Notify Agent") : ""}
                </p>
                <small className="muted">{t("Revision {revision}", { revision: r.revision })} ·{" "}
                  {r.triggered_at
                    ? t("Last triggered at {triggeredAt}", { triggeredAt: date(r.triggered_at) })
                    : t("Applied at {appliedAt}", { appliedAt: date(r.applied_at) })}
                </small>
                {active && (
                  <div className="rule-actions">
                    <button data-edit-rule={r.id} disabled={busy} onClick={() => setForm(r)}>{t("Edit")}</button>
                    <button
                      disabled={busy}
                      onClick={() =>
                        mutate({
                          op: "monitor",
                          job_id: job.job_id,
                          mutation: {
                            kind: "enable",
                            rule_id: r.id,
                            expected_revision: r.revision,
                            enabled:
                              r.triggered_revision === r.revision &&
                              r.spec.condition.kind !== "progress"
                                ? true
                                : !r.enabled,
                          },
                        })
                      }
                    >
                      {r.triggered_revision === r.revision &&
                      r.spec.condition.kind !== "progress"
                        ? t("Rearm")
                        : r.enabled
                          ? t("Disable")
                          : t("Enable")}
                    </button>
                    <button
                      disabled={busy}
                      onClick={() =>
                        mutate({
                          op: "monitor",
                          job_id: job.job_id,
                          mutation: {
                            kind: "remove",
                            rule_id: r.id,
                            expected_revision: r.revision,
                          },
                        })
                      }
                    >{t("Remove")}</button>
                  </div>
                )}
              </article>
            ))}
          </div>
        )}
        {tab === "events" && (
          <div className="events-view">
            {!detail.events?.length && <p className="muted">{t("No events yet.")}</p>}
            {detail.events?.map((e) => (
              <article
                className={`event ${e.kind === "monitor_alert" ? "alert-event" : ""}`}
                key={e.event_id}
              >
                <span className="event-dot" />
                <details>
                  <summary>
                    <strong>{eventName(e.kind, t)}</strong>
                    <small>{date(e.at)}</small>
                    <Icon name="arrow" size={16} />
                  </summary>
                  {e.kind === "monitor_alert" && <p>{ruleSummary(e.payload.rule, t)}</p>}
                  <pre tabIndex={0}>{JSON.stringify(e.kind === "monitor_alert" ? e.payload.evidence : e.payload, null, 2)}</pre>
                </details>
              </article>
            ))}
          </div>
        )}
      </div>
      <details className="execution-info">
        <summary><Icon name="terminal" size={13} />{t("Command and execution details")}</summary>
        <dl><dt>{t("Task ID")}</dt><dd className="mono">{job.job_id}</dd>
          {job.workflow_id && <><dt>{t("Workflow ID")}</dt><dd className="mono">{job.workflow_id}</dd></>}
          {job.session && <><dt>{t("Session key")}</dt><dd className="mono">{job.session}</dd>
            <dt>{t("Host ID")}</dt><dd className="mono">{job.origin?.host_id}</dd></>}
          <dt>{t("Run ID")}</dt><dd className="mono">{job.run_id || job.run?.run_id || "—"}</dd>
          <dt>{remote ? t("Local observation directory") : t("Working directory")}</dt><dd className="mono">{job.cwd}</dd>
          {remote && <><dt>{t("Remote target ID")}</dt><dd className="mono">{remote.target_id}</dd>
            <dt>{t("Remote working directory")}</dt><dd className="mono">{remoteSpec?.cwd || t("Unavailable for attached observation")}</dd>
            <dt>{t("Remote task ID")}</dt><dd className="mono">{remoteRun?.job_id || t("Unconfirmed")}</dd>
            <dt>{t("Remote run ID")}</dt><dd className="mono">{remoteRun?.run_id || t("Unconfirmed")}</dd>
            <dt>{t("Remote attempt")}</dt><dd>{remoteRun?.attempt ?? t("Unconfirmed")}</dd>
            {remoteSpec?.command?.kind === "shell" && <><dt>{t("Remote interpreter")}</dt><dd className="mono">{remoteSpec.command.interpreter}</dd></>}
          </>}
          <dt>{t("Started at")}</dt><dd>{date(job.run?.started_at)}</dd>
          {job.run?.ended_at && <><dt>{t("Ended at")}</dt><dd>{date(job.run.ended_at)}</dd></>}
        </dl>
        {remoteSpec && <p className="small">{t("Submitted remote command")}</p>}
        <pre className="execution-command">{command(job, t)}</pre>
        {job.detail && <p className="execution-detail">{job.detail}</p>}
      </details>
    </>}
  </section>;
}
