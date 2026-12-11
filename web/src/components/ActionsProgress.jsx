import React from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { Icon } from "./Icons.jsx";
export function ActionsProgress({ spec, workflow, stale }) {
  const { t } = useLocale();
  const states = {
    queued: t("In queue"),
    pending: t("Waiting"),
    waiting: t("Waiting"),
    requested: t("Requested"),
    in_progress: t("Running"),
    completed: t("Completed"),
    success: t("Succeeded"),
    failure: t("Failed"),
    cancelled: t("Cancelled"),
    timed_out: t("Timed out"),
    skipped: t("Skipped"),
    neutral: t("Neutral"),
    action_required: t("Action required"),
    stale: t("Expired"),
    startup_failure: t("Startup failed"),
  };
  const url = `https://${spec.hostname || "github.com"}/${spec.repository.split("/").map(encodeURIComponent).join("/")}/actions/runs/${spec.run_id}/attempts/${spec.attempt}`;
  return (
    <div className="job-summary actions-progress">
      <strong>{t("GitHub Actions progress")}</strong>
      <p className="execution-detail">
        {t("{repository} · Run {runId} · Attempt {attempt}", {
          repository: spec.repository, runId: spec.run_id, attempt: spec.attempt,
        })}
      </p>
      <p className="execution-detail">
        {states[workflow?.status] || workflow?.status || t("Awaiting first query")}
        {workflow?.conclusion &&
          ` · ${states[workflow.conclusion] || workflow.conclusion}`}
      </p>
      <a
        className="button actions-link"
        href={url}
        target="_blank"
        rel="noopener noreferrer"
      >{t("View this run on GitHub") + " "}<Icon name="arrow" size={14} />
      </a>
      {stale && (
        <p className="execution-detail">{t("Connection lost. Showing the last available results.")}</p>
      )}
      {workflow?.jobs?.items?.length > 0 && (
        <ul className="actions-jobs">
          {workflow.jobs.items.map((j) => (
            <li key={j.id}>
              <strong>{j.name}</strong>
              <span>
                {states[j.status] || j.status}
                {j.conclusion && ` · ${states[j.conclusion] || j.conclusion}`}
              </span>
              <p>{t("Completed steps: {completedSteps} of {totalSteps}", { completedSteps: j.completed_steps, totalSteps: j.total_steps })}{j.current_step && t(" · Current step: {currentStep}", { currentStep: j.current_step })}
              </p>
            </li>
          ))}
        </ul>
      )}
      {workflow?.jobs?.truncated && (
        <p className="execution-detail">{t("Showing {length} of {totalCount} jobs. View the full list on GitHub.", { length: workflow.jobs.items.length, totalCount: workflow.jobs.total_count })}</p>
      )}
      {workflow?.jobs_error && (
        <p className="execution-detail">{t("Step details are temporarily unavailable here. View them on GitHub.")}</p>
      )}
      <p className="execution-detail">{t("The step count may change during the run and does not measure elapsed time.")}</p>
    </div>
  );
}
