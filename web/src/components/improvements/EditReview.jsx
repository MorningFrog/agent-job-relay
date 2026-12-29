import React, { useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { toolName } from "../../ai.js";
import { editImpact, proposalCountLabel } from "../../insights.js";
import { Badge, Dialog, Fact, JumpLink, Path, Paths, Problem, QueryState, useAction, useData, useDesk } from "./Shared.jsx";
import { Icon } from "../Icons.jsx";
import { ModelPicker, ModelRecovery, useModel } from "./Model.jsx";
import { Directories } from "./Directories.jsx";

export function EditLocations({ groups, mode, remove }) {
  const { t } = useLocale();
  return groups.map(group => {
    const independent = group.is_git_repo && mode === "isolated";
    return <article className={"rv-inset rv-edit-location rv-stack tight" + (independent ? "" : " direct")} key={group.target_root}>
      <div className="rv-between">
        <div className="rv-row">
          <Badge tone={independent ? "accent" : "warning"}>{independent ? t("Independent Git copy") : t("Edits original files")}</Badge>
          {!group.is_git_repo && <strong>{t("This folder has no Git repository of its own.")}</strong>}
        </div>
        {groups.length > 1 && <button type="button" className="rv-link" onClick={() => remove(group.proposal_ids)}>{t("Skip this folder")}</button>}
      </div>
      <Path path={group.target_root} />
      {independent ? <p className="rv-safety"><Icon name="shield" size={18} />
        {t("Review the changes before merging. The original project stays unchanged until then.")}
      </p> : <div className="rv-direct-risk">
        <p>{t("This writes to the originals immediately. A failed task can still leave changes.")}</p>
        <p>{t("Back up important files first. Relay cannot undo these edits.")}</p>
      </div>}
      {group.suggestions.map(s => <div className="rv-stack tight rv-edit-item" key={s.id}>
        <div className="rv-between">
          <div className="rv-row"><h4>{s.title}</h4><Paths paths={s.paths} /></div>
          <Badge>{s.status === "approved" ? t("Already accepted")
            : s.status === "apply_failed" ? t("Retry edit") : t("Accept on confirmation")}</Badge>
        </div>
        <p>{s.change}</p>
        {s.note && <div><strong>{t("Your instructions")}</strong><p>{s.note}</p></div>}
        {s.summary && <details>
          <summary>{t("Why change this?")}</summary><p>{s.summary}</p>
        </details>}
      </div>)}
    </article>;
  });
}

export function EditReview({ ids }) {
  const { t } = useLocale();
  const { jump, show, openPage, setSelection } = useDesk();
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
    });
  }
  function reload() { action.clear(); setGranted(null); review.retry(); }
  const button = copies && direct ? t("Edit copies and original files") : direct
    ? t("Edit original files directly") : copies > 1 ? t("Edit separate copies") : t("Edit a separate copy");
  return <Dialog title={t("Review edits")} wide busy={action.busy} footer={<>
    {review.data && <div className="rv-confirm-meta">
      <div className="rv-row rv-recipient">
        <strong>{groups.length === 1 ? t("Starts 1 AI task") : t("Starts {count} AI tasks", { count: groups.length })}</strong>
        {chosen.length > 1 && <span>{proposalCountLabel(chosen.length, t)}</span>}
      </div>
      {model.ready ? <div className="rv-row">
        <span>{toolName(model.target.tool, t)} · {model.target.model}</span>
        <span>{groups.length > 1 ? t("Each task may use quota.") : t("May use quota")}</span>
      </div> : <ModelRecovery model={model} />}
      {direct > 0 && copies > 0 && <strong className="rv-warning">{t("Independent copies {copies} · Original folders {direct}", { direct, copies })}</strong>}
      {extra && model.ready && granted !== stamp && <JumpLink target={confirmation}>{t("Review and authorize these settings")}</JumpLink>}
    </div>}
    <button type="button" className={"button primary" + (direct ? " caution" : "")} disabled={!ready} onClick={submit}>
      {action.busy ? t("Submitting…") : button}
    </button>
  </>}>
    <QueryState query={review}>{t("Checking folders and files…")}</QueryState>
    {missing && <p role="alert" className="rv-note warn">{t("A folder is no longer listed. Add it again or adjust the suggestion’s destination.")}</p>}
    {(review.error || missing) && <button type="button" className="rv-link" onClick={() => show(Directories, { onRefresh: reload })}>{t("Manage folders")}</button>}
    {review.data && <fieldset className="rv-stack" disabled={action.busy}>
      <div className="rv-between rv-edit-options">
        {git ? <label>{t("Where to edit Git projects")}
          <select value={mode} onChange={e => { setMode(e.target.value); setCommit(false); setGranted(null); }}>
            <option value="isolated">{t("Separate copy · merge later (recommended)")}</option>
            <option value="workspace-edit">{t("Original project · apply immediately")}</option>
          </select>
        </label> : <h3>{t("Files to edit")}</h3>}
        {chosen.length < ids.length && <button type="button" className="rv-link" onClick={() => setChosen(ids)}>{t("Restore skipped folders")}</button>}
      </div>
      <EditLocations groups={groups} mode={mode} remove={removed => {
        setGranted(null);
        setChosen(chosen.filter(id => !removed.includes(id)));
      }} />
      <ModelPicker model={model} onChange={() => setGranted(null)} />
      <dl className="rv-facts rv-edit-effects">
        <Fact label={t("Shared with AI")}>{t("Suggestions, reasons, file paths and your instructions.")}</Fact>
        <Fact label={t("Project access")}>{t("The tool can read project content and create missing files on the list.")}</Fact>
        <Fact label={t("File checks")}>{t("Relay checks files after editing and cannot prevent every unexpected write.")}</Fact>
        {git && <Fact label="Git">{gitCommit ? t("Local commits allowed. No push.") : t("No Git commit or push")}</Fact>}
      </dl>
      <details open={!validTime || undefined}><summary>{t("Additional instructions and advanced settings")}</summary>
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
      {model.elevated && <p className="rv-note danger">{t("This permission removes command restrictions. The tool may change files outside these folders and run commands without asking.")}</p>}
      {extra && <label className="rv-check"><input type="checkbox" ref={confirmation} checked={granted === stamp} disabled={!model.ready} onChange={e => setGranted(e.target.checked ? stamp : null)} />
        {copies && direct
          ? t("I authorize the selected permissions and immediate edits to the folders marked as originals.")
          : t("I have checked the locations and authorize the file and permission settings shown above.")}
      </label>}
      <span className="rv-muted">{t("Cancel to keep suggestions and files as they are.")}</span>
    </fieldset>}
    <Problem error={action.error} action>
      <button type="button" className="button" onClick={() => jump("changes")}>{t("View edit history")}</button>
      <button type="button" className="rv-link" onClick={reload}>{t("Refresh preview")}</button>
      <button type="button" className="rv-link" onClick={() => openPage("ai")}>{t("AI task delegation")}</button>
    </Problem>
  </Dialog>;
}
