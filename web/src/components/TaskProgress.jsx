import React from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { ActionsProgress } from "./ActionsProgress.jsx";
import { isWorkflow, names } from "../view.js";

export function TaskProgress({ detail }) {
  const { t, date } = useLocale();
  const job = detail.job, external = detail.observation?.external;
  const retired = job.command?.kind === "retired_observation";
  const progress = detail.observation?.progress || external?.observation?.progress;
  return <div className="progress-view">
    {job.command?.kind === "github_actions" && <ActionsProgress
      spec={job.command.workflow} workflow={external?.workflow} stale={external?.evidence_stale} />}
    {external && <section className="job-summary">
      <strong>{isWorkflow(job.command?.kind) ? t("Workflow observation") : t("Remote task")}</strong>
      <p className="execution-detail">{retired ? t("Historical observation") : t("Connection: {connection}", { connection: external.connection })}{t(" · Last successful update: {time}", { time: date(external.last_success_at) })}</p>
      {external.run && <p className="execution-detail mono">{t("Remote run {runId} · Attempt {attempt} · {status}", { runId: external.run.run_id, attempt: external.run.attempt, status: t(names[external.status]) || external.status || t("Unverified") })}</p>}
      {!retired && !external.can_stop && <p className="execution-detail">{t("Read-only observation. The remote run continues if observation stops.")}</p>}
      {external.last_error && <p className="execution-detail">{t("{lastError} · Remote outcome unverified.", { lastError: external.last_error })}</p>}
    </section>}
    {detail.observation?.remote_feedback && <section className="job-summary" aria-label={t("Remote feedback evidence")}>
      <strong>{t("Remote alert feedback")}</strong>
      <p className="small">{t("Recorded: {alerts} · Merged: {coalesced} · Suppressed: {suppressed}", { alerts: detail.observation.remote_feedback.alerts, coalesced: detail.observation.remote_feedback.coalesced, suppressed: detail.observation.remote_feedback.suppressed })}</p>
      {(detail.observation.remote_feedback.milestones || []).map(m => <div key={`${m.rule_id}:${m.at}`}>
        <p className="small">{t("{at} · Remote event {eventId}", { at: date(m.at), eventId: m.evidence.remote.event_id })}</p>
        <pre>{JSON.stringify(m.evidence.source_evidence, null, 2)}</pre>
      </div>)}
    </section>}
    {progress ? <section className="job-summary">
      <strong>{t("Progress and milestones")}</strong>
      {Object.values(progress.sources || {}).map(source => <div className="progress-source" key={source.source}>
        <p className="execution-detail">{source.source} · {source.stage || t("In progress now")}
          {source.step != null && t(" · Step {step}{value}", { step: source.step, value: source.total ? ` / ${source.total}` : "" })}</p>
        {source.total && <progress aria-label={t("{source} progress", { source: source.source })} max={source.total} value={source.step} />}
        <p className="execution-detail">{Object.entries(source.metrics || {}).map(([key, value]) => `${key}: ${value}`).join(" · ")}</p>
        {source.observed_run && <p className="execution-detail mono">{t("Observed run: {observedRun}", { observedRun: source.observed_run })}</p>}
      </div>)}
      {progress.milestones?.map((milestone, i) => <p className="execution-detail" key={i}>
        {date(milestone.at)} · {milestone.sample.source} · {milestone.sample.stage || ""}
        {milestone.sample.step != null && t(" · Step {step}", { step: milestone.sample.step })}
        {milestone.notification_superseded && t(" · Included with the final result only")}
      </p>)}
      <details className="progress-counters"><summary>{t("Sample statistics")}</summary><p className="muted small">{t("Accepted: {accepted} · Alerts: {alerts} · Suppressed: {suppressed} · Dropped: {dropped} · Rejected: {rejected}. Output is displayed as data.", { accepted: progress.accepted, alerts: progress.alerts, suppressed: progress.suppressed, dropped: progress.dropped, rejected: progress.rejected })}</p></details>
    </section> : !external && <div className="empty compact"><h3>{t("No structured progress yet")}</h3><p>{t("Terminal output is available in Output.")}</p></div>}
  </div>;
}
