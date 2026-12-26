import React, { useEffect, useRef, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { api } from "../transport.js";
import { groupTasks, selectableRuns, selectedRuns, submittingSession, taskTitle, taskType } from "../view.js";
import { Icon } from "./Icons.jsx";
import "./TaskGroups.css";

function StopReview({ jobs, busy, onCancel, onConfirm }) {
  const { t } = useLocale();
  const dialog = useRef(null);
  useEffect(() => {
    const node = dialog.current;
    node.showModal();
    return () => node.close();
  }, []);
  return (
    <dialog className="stop-review" ref={dialog} aria-labelledby="review-title"
      onCancel={event => { event.preventDefault(); if (!busy) onCancel(); }}>
      <h2 id="review-title">{t("Review {count} selected runs", { count: jobs.length })}</h2>
      <p>{t("Stopping a Goal member cancels automatic continuation for its group. Other tasks keep running.")}</p>
      {jobs.some(job => job.observation_only) &&
        <p>{t("Ending observation leaves the external work running.")}</p>}
      <ul>{jobs.map(job => (
        <li key={job.job_id}>
          <strong><bdi>{taskTitle(job, t)}</bdi></strong>
          <span>{taskType(job, t)} · {job.observation_only ? t("Stop observing") : t("Stop task")}</span>
          <small><bdi>{submittingSession(job, t)}</bdi> · <bdi>{job.cwd}</bdi></small>
          <code>{job.job_id} / {job.run_id}</code>
        </li>
      ))}</ul>
      <div className="form-actions">
        <button className="button" autoFocus disabled={busy} onClick={onCancel}>{t("Cancel")}</button>
        <button className="button danger" disabled={busy} onClick={onConfirm}>
          <Icon name="stop" size={13} />{t("Confirm stop")}
        </button>
      </div>
    </dialog>
  );
}

export function TaskGroups({ jobs, token, grouped, setGrouped, disabled, children }) {
  const { t, formatError } = useLocale();
  const [selection, setSelection] = useState(null);
  const [review, setReview] = useState(null);
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState(null);
  const groups = grouped ? groupTasks(jobs) : [{ key: "all", jobs }];
  const eligible = selectableRuns(jobs);
  const chosen = selection ? selectedRuns(jobs, selection) : [];
  const busy = disabled || pending;
  function toggle(runs) {
    const next = new Map(selection);
    const remove = runs.every(job => next.get(job.job_id) === job.run_id);
    for (const job of runs) {
      if (remove) next.delete(job.job_id);
      else next.set(job.job_id, job.run_id);
    }
    setSelection(next);
  }
  async function stop() {
    setPending(true);
    const runs = review.map(({ job_id, run_id }) => ({ job_id, run_id }));
    try {
      const { results } = await api({ op: "stop_batch", runs }, token);
      setNotice({ pending: results.filter(r => r.stop_outcome === "requested").length, total: results.length });
      setSelection(null);
    } catch (error) {
      setNotice({ error });
    } finally {
      setPending(false);
      setReview(null);
    }
  }
  return (
    <>
      <div className="task-actions">
        <label><input type="checkbox" checked={grouped} onChange={e => setGrouped(e.target.checked)} />{t("Group by chat")}</label>
        {selection ? <>
          {!grouped && eligible.length > 0 && <button className="text-action" disabled={busy} onClick={() => toggle(eligible)}>
            {chosen.length === eligible.length ? t("Clear selection") : t("Select displayed active tasks")}
          </button>}
          <button className="text-action" disabled={pending} onClick={() => setSelection(null)}>{t("Cancel")}</button>
          <button className="button danger" disabled={!chosen.length || busy} onClick={() => setReview(chosen)}>
            {t("Review stop ({count})", { count: chosen.length })}
          </button>
        </> : eligible.length > 0 &&
          <button className="text-action" disabled={busy} onClick={() => { setSelection(new Map()); setNotice(null); }}>{t("Select tasks")}</button>}
      </div>
      {notice && <div className="batch-notice" role="status">
        {notice.error ? <span>{formatError(notice.error)} {t("Check the selected runs before trying again.")}</span> :
          t("{ended} ended · {pending} stop requests pending at submission", { ended: notice.total - notice.pending, pending: notice.pending })}
        <button className="icon-button" aria-label={t("Dismiss message")} onClick={() => setNotice(null)}><Icon name="close" size={13} /></button>
      </div>}
      {review && <StopReview jobs={review} busy={pending} onCancel={() => setReview(null)} onConfirm={stop} />}
      <div className="task-table">
        <div className="table-heading">
          <span>{t("Task / Working directory")}</span>
          <span>{t("Status")}</span>
          <span>{t("Elapsed time")}</span>
        </div>
        {groups.map(group => {
          const active = selectableRuns(group.jobs);
          const activeSet = new Set(active);
          const first = group.jobs[0];
          return <React.Fragment key={group.key}>
            {grouped && <div className="task-group">
              <strong><bdi>{submittingSession(first, t)}</bdi>{first.origin && <> · <bdi>{first.origin.host_id}</bdi></>}</strong>
              <span>{t("{total} shown · {active} active · {issues} need review", { total: group.jobs.length, active: group.active, issues: group.issues })}</span>
              {selection && active.length > 0 && <button className="text-action" disabled={busy} onClick={() => toggle(active)}>
                {active.every(j => selection.get(j.job_id) === j.run_id) ? t("Clear selection") : t("Select displayed active tasks")}
              </button>}
            </div>}
            {group.jobs.map(job => <React.Fragment key={job.job_id}>
              {children(job, selection && activeSet.has(job) && <input type="checkbox" className="task-check"
                aria-label={t("Select {title} ({id})", { title: taskTitle(job, t), id: job.job_id.slice(0, 8) })}
                disabled={busy} checked={selection.get(job.job_id) === job.run_id} onChange={() => toggle([job])} />)}
            </React.Fragment>)}
          </React.Fragment>;
        })}
      </div>
    </>
  );
}
