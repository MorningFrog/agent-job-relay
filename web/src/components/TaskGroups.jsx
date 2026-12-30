import React, { useEffect, useId, useRef, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { api } from "../transport.js";
import { groupTasks, stopLimit, toggleRuns, selectableRuns, selectedRuns, submittingSession, taskTitle, taskType, terminal } from "../view.js";
import { Icon } from "./Icons.jsx";
import "./TaskGroups.css";

export function StopReview({ jobs, busy, onCancel, onConfirm }) {
  const { t } = useLocale();
  const dialog = useRef(null);
  const [notify, setNotify] = useState(true);
  const hasSession = jobs.some(job => job.session);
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
      {hasSession && (
        <label className="stop-notify">
          <input type="checkbox" disabled={busy} checked={notify} onChange={event => setNotify(event.target.checked)} />
          <span>{t("Notify bound sessions when tasks stop")}</span>
        </label>
      )}
      <div className="form-actions">
        <button className="button" autoFocus disabled={busy} onClick={onCancel}>{t("Cancel")}</button>
        <button className="button danger" disabled={busy} onClick={() => onConfirm(notify)}>
          <Icon name="stop" size={13} />{t("Confirm stop")}
        </button>
      </div>
    </dialog>
  );
}

function ChatGroup({ group, selected, closeDetail, revealInactive, selection, busy, toggle, children }) {
  const { t } = useLocale();
  const labelId = useId();
  const { jobs, active, issues } = group;
  const first = jobs[0];
  const inactive = jobs.length - active;
  const selectable = selection ? selectableRuns(jobs) : [];
  const inspecting = selected && jobs.some(job => job.job_id === selected && terminal.has(job.status));
  const [expanded, setExpanded] = useState(revealInactive);
  // Keep a linked task or a just-finished run visible, including its inline details.
  useEffect(() => {
    if (inspecting) setExpanded(true);
  }, [inspecting]);
  const open = expanded || Boolean(inspecting);
  function toggleInactive() {
    if (inspecting) closeDetail();
    setExpanded(!open);
  }
  return <>
    <div className="task-group">
      <strong id={labelId}><bdi>{submittingSession(first, t)}</bdi>{first.origin && <> · <bdi>{first.origin.host_id}</bdi></>}</strong>
      <span>{t("{total} total · {active} active", { total: jobs.length, active })}</span>
      {issues > 0 && <span className="group-issues">{t("Needs review ({count})", { count: issues })}</span>}
      {inactive > 0 && <button type="button" className="text-action inactive-toggle"
        aria-describedby={labelId} aria-expanded={open} onClick={toggleInactive}>
        <Icon name="arrow" size={14} />
        <span aria-hidden={open}>{t("Show inactive ({count})", { count: inactive })}</span>
        <span aria-hidden={!open}>{t("Hide inactive ({count})", { count: inactive })}</span>
      </button>}
      {selectable.length > 0 && <button type="button" className="text-action group-select-toggle" disabled={busy} onClick={() => toggle(selectable)}>
        {selectable.every(j => selection.get(j.job_id) === j.run_id) ? t("Clear selection") : t("Select displayed active tasks")}
      </button>}
    </div>
    {jobs.map(job => (open || !terminal.has(job.status)) && children(job))}
  </>;
}

export function TaskGroups({ jobs, token, grouped, setGrouped, selected, closeDetail, revealInactive = false, disabled, children }) {
  const { t, formatError } = useLocale();
  const [selection, setSelection] = useState(null);
  const [overLimit, setOverLimit] = useState(false);
  const [review, setReview] = useState(null);
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState(null);
  const eligible = selectableRuns(jobs);
  const eligibleSet = new Set(eligible);
  const chosen = selection ? selectedRuns(jobs, selection) : [];
  const busy = disabled || pending;
  function renderTask(job) {
    const check = !selection ? null : eligibleSet.has(job) ? (
      <label className="task-check-cell">
        <input type="checkbox" className="task-check"
          aria-label={t("Select {title} ({id})", { title: taskTitle(job, t), id: job.job_id.slice(0, 8) })}
          disabled={busy} checked={selection.get(job.job_id) === job.run_id} onChange={() => toggle([job])} />
      </label>
    ) : <span className="task-check-spacer" aria-hidden="true" />;
    return <React.Fragment key={job.job_id}>{children(job, check)}</React.Fragment>;
  }
  function toggle(runs) {
    const next = toggleRuns(chosen, runs);
    setOverLimit(!next);
    if (next) setSelection(next);
  }
  async function stop(notify = true) {
    setPending(true);
    const runs = review.map(({ job_id, run_id }) => ({ job_id, run_id }));
    try {
      const { results } = await api({ op: "stop_batch", runs, ...(notify ? {} : { notify: false }) }, token);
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
        {!selection && eligible.length > 0 &&
          <button type="button" className="text-action select-trigger" disabled={busy} onClick={() => { setSelection(new Map()); setOverLimit(false); setNotice(null); }}>{t("Select tasks")}</button>}
      </div>
      {selection && <div className="selection-bar" role="region" aria-label={t("Select tasks")}>
        <div className="selection-summary">
          <span className="selection-count">{t("{count} of {limit} selected", { count: chosen.length, limit: stopLimit })}</span>
          {!grouped && eligible.length > 0 && <button type="button" className="text-action selection-toggle" disabled={busy} onClick={() => toggle(eligible)}>
            {chosen.length === eligible.length ? t("Clear selection") : t("Select displayed active tasks")}
          </button>}
        </div>
        <div className="selection-controls">
          <button type="button" className="button" disabled={pending} onClick={() => setSelection(null)}>{t("Cancel")}</button>
          <button type="button" className="button danger" disabled={!chosen.length || busy} onClick={() => setReview(chosen)}>
            <Icon name="stop" size={13} />{t("Review stop ({count})", { count: chosen.length })}
          </button>
        </div>
      </div>}
      {selection && overLimit && <div className="batch-notice" role="alert">{t("Select at most {limit} runs. Narrow the filters or choose fewer tasks.", { limit: stopLimit })}</div>}
      {notice && <div className="batch-notice" role="status">
        {notice.error ? <span>{formatError(notice.error)} {t("Check the selected runs before trying again.")}</span> :
          t("{ended} ended · {pending} stop requests pending at submission", { ended: notice.total - notice.pending, pending: notice.pending })}
        <button className="icon-button" aria-label={t("Dismiss message")} onClick={() => setNotice(null)}><Icon name="close" size={13} /></button>
      </div>}
      {review && <StopReview jobs={review} busy={pending} onCancel={() => setReview(null)} onConfirm={stop} />}
      <div className={`task-table ${selection ? "selecting" : ""}`}>
        <div className="table-heading">
          <span>{t("Task / Working directory")}</span>
          <span>{t("Status")}</span>
          <span>{t("Elapsed time")}</span>
        </div>
        {grouped ? groupTasks(jobs).map(group => (
          <ChatGroup key={group.key} group={group} selected={selected} closeDetail={closeDetail}
            revealInactive={revealInactive} selection={selection} busy={busy} toggle={toggle}>
            {renderTask}
          </ChatGroup>
        )) : jobs.map(renderTask)}
      </div>
    </>
  );
}
