import React, { useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { permissionName, toolName } from "../../ai.js";
import { editImpact, proposalCountLabel } from "../../insights.js";
import { Badge, Dialog, JumpLink, Path, Paths, Problem, QueryState, useAction, useData, useDesk } from "./Shared.jsx";
import { ModelPicker, useModel } from "./Model.jsx";
import { Directories } from "./Directories.jsx";

export function EditLocations({ groups, mode, remove }) {
  const { t } = useLocale();
  return groups.map(group => {
    const independent = group.is_git_repo && mode === "isolated";
    return <article className={"rv-inset rv-stack" + (independent ? "" : " direct")} key={group.target_root}>
      <div className="rv-between">
        <Badge tone={independent ? "accent" : "warning"}>{independent ? t("Independent Git copy") : t("Edits original files")}</Badge>
        {groups.length > 1 && <button type="button" className="rv-link" onClick={() => remove(group.proposal_ids)}>{t("Skip this folder")}</button>}
      </div>
      <Path path={group.target_root} />
      <p>{independent
        ? t("Edits go into a separate Git worktree. Check the actual changes before merging them into your project.")
        : group.is_git_repo
          ? t("This will write directly into the original Git project. There is no separate merge.")
          : t("This folder has no Git repository of its own. Changes take effect here immediately. Relay cannot undo them. Back up important files first.")}
      </p>
      {group.suggestions.map(s => <div className="rv-stack tight rv-edit-item" key={s.id}>
        <h4>{s.title}</h4>
        <Paths paths={s.paths} />
        <p>{s.change}</p>
        {s.note && <p>{t("Your instructions · {note}", { note: s.note })}</p>}
      </div>)}
    </article>;
  });
}

export function EditReview({ ids }) {
  const { t } = useLocale();
  const { jump, show, openPage, setSelection, notify } = useDesk();
  const [chosen, setChosen] = useState(ids);
  const [mode, setMode] = useState("isolated");
  const [note, setNote] = useState(""), [commit, setCommit] = useState(false), [seconds, setSeconds] = useState("600");
  const confirmation = useRef(null);
  const [granted, setGranted] = useState(null);
  const action = useAction();
  const review = useData({ op: "preview_dispatch", proposal_ids: chosen }, { live: false });
  const model = useModel({ edit: true });
  const groups = review.data?.groups || [];
  const missing = groups.some(g => !g.registered);
  const git = groups.some(g => g.is_git_repo);
  const { copies, direct } = editImpact(groups, mode);
  const gitCommit = commit && git;
  const extra = model.elevated || !!(copies && direct) || gitCommit;
  const request = { proposal_ids: chosen, target: model.target, mode, permission: model.permission,
    reviewer_note: note.trim() || null, git_commit: gitCommit, timeout_seconds: Number(seconds) };
  const stamp = JSON.stringify([request, review.data?.review]);
  const validTime = Number.isInteger(Number(seconds)) && Number(seconds) >= 60 && Number(seconds) <= 3600;
  const ready = !missing && model.ready && validTime && !!review.data && !review.updating && !action.busy && !action.error && (!extra || granted === stamp);
  function submit() {
    if (!ready) return;
    action.run({ op: "dispatch_reviewed", request: { ...request, user_authorized: true }, review: review.data.review }, ({ dispatch }) => {
      setSelection(prev => prev.filter(id => !chosen.includes(id)));
      jump("changes", { dispatch_id: dispatch.id });
      const failed = dispatch.group_jobs.filter(job => job.status === "failed").length;
      notify(failed ? "Some folders could not be edited. Check each task below before retrying."
        : "Edit request submitted. Each folder has its own task below.");
    });
  }
  function reload() { action.clear(); setGranted(null); review.retry(); }
  const button = copies && direct ? t("Edit copies and original files") : direct
    ? t("Edit original files directly") : t("Edit in a separate worktree");
  return <Dialog title={t("Review edits")} wide busy={action.busy} footer={<>
    {review.data && <div className="rv-confirm-meta">
      <strong>{model.ready ? toolName(model.target.tool, t) + " · " + model.target.model + " · " + permissionName(model.target.tool, model.permission, t) : t("Choose an available tool and model.")}</strong>
      <span>{t("Independent copies {copies} · Original folders {direct}", { direct, copies })} · {t("May use quota")}</span>
      {extra && model.ready && granted !== stamp && <JumpLink target={confirmation}>{t("Review and authorize these settings")}</JumpLink>}
    </div>}
    <button type="button" className={"button primary" + (direct ? " caution" : "")} disabled={!ready} onClick={submit}>
      {action.busy ? t("Submitting…") : button}
    </button>
  </>}>
    <div className="rv-note rv-stack tight">
      <p>{t("Confirming accepts these suggestions and starts one AI task per folder. Cancel to leave suggestions and files as they are.")}</p>
      <p>{t("AI receives the suggestions, reasons, file paths and your instructions. It may read project content and use quota for each task. File checks detect unexpected changes after editing and cannot prevent every write.")}</p>
    </div>
    <QueryState query={review}>{t("Checking folders and files…")}</QueryState>
    {missing && <p role="alert" className="rv-note warn">{t("A folder is no longer listed. Add it again or adjust the suggestion’s destination.")}</p>}
    {(review.error || missing) && <button type="button" className="rv-link" onClick={() => show(Directories, { onRefresh: reload })}>{t("Manage folders")}</button>}
    {review.data && <fieldset className="rv-stack" disabled={action.busy}>
      <div className="rv-between">
        <h3>{proposalCountLabel(chosen.length, t)} · {groups.length === 1 ? t("1 AI task") : t("{count} AI tasks", { count: groups.length })}</h3>
        {chosen.length < ids.length && <button type="button" className="rv-link" onClick={() => setChosen(ids)}>{t("Restore skipped folders")}</button>}
      </div>
      <ModelPicker model={model} onChange={() => setGranted(null)} />
      {git && <label>{t("Where to edit Git projects")}
        <select value={mode} onChange={e => { setMode(e.target.value); setCommit(false); setGranted(null); }}>
          <option value="isolated">{t("Separate worktree · merge later (recommended)")}</option>
          <option value="workspace-edit">{t("Original project · apply immediately")}</option>
        </select>
      </label>}
      {direct > 0 && <p className="rv-note warn">{t("Original files may change immediately, even if a task fails. Relay cannot undo these edits. Check the marked folders below.")}</p>}
      <EditLocations groups={groups} mode={mode} remove={removed => {
        setGranted(null);
        setChosen(chosen.filter(id => !removed.includes(id)));
      }} />
      <details><summary>{t("Additional instructions, time limit and Git options")}</summary>
        <div className="rv-stack">
          <label>{t("Instructions for all folders (optional)")}
            <textarea rows={3} maxLength={2000} value={note} onChange={e => { setNote(e.target.value); setGranted(null); }} />
          </label>
          <label>{t("Maximum seconds per task (60–3,600)")}
            <input type="number" min={60} max={3600} required value={seconds} onChange={e => { setSeconds(e.target.value); setGranted(null); }} />
          </label>
          {git && <label className="rv-check"><input type="checkbox" checked={commit} onChange={e => { setCommit(e.target.checked); setGranted(null); }} />
            {copies ? t("Allow a local Git commit in each independent copy")
              : t("Allow a local Git commit in each original project")}
          </label>}
        </div>
      </details>
      {!validTime && <p className="rv-warning">{t("Enter a whole number in the range shown.")}</p>}
      {model.ready && <p className="rv-muted">{toolName(model.target.tool, t)} · {model.target.model} · {permissionName(model.target.tool, model.permission, t)} · {gitCommit ? t("Local Git commit enabled") : t("No Git commit or push")}</p>}
      {model.elevated && <p className="rv-note danger">{t("This permission removes command restrictions. The tool may change files outside these folders and run commands without asking.")}</p>}
      {extra && <label className="rv-check"><input type="checkbox" ref={confirmation} checked={granted === stamp} disabled={!model.ready} onChange={e => setGranted(e.target.checked ? stamp : null)} />
        {t("I have checked the locations and authorize the file and permission settings shown above.")}
      </label>}
    </fieldset>}
    <Problem error={action.error} action>
      <button type="button" className="button" onClick={() => jump("changes")}>{t("View edit history")}</button>
      <button type="button" className="rv-link" onClick={reload}>{t("Refresh preview")}</button>
      <button type="button" className="rv-link" onClick={() => openPage("ai")}>{t("AI task delegation")}</button>
    </Problem>
  </Dialog>;
}
