import React, { useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { toolName } from "../../ai.js";
import {
  PROPOSAL_CATEGORIES, PROPOSAL_STATUSES, PROPOSAL_TARGET_KINDS, categoryLabel, fileListIssue, parseLines, proposalStatusLabel,
  selectableForDispatch, selectedCountLabel, severityLabel, targetKindLabel,
} from "../../insights.js";
import { Icon } from "../Icons.jsx";
import { Badge, Dialog, Empty, Fact, FolderPath, Pager, Path, Paths, Problem, QueryState, Search, SessionTitle, Time, useAction, useDebounced, useDesk, useFocusAfterRender, usePage, visibleText } from "./Shared.jsx";
import { SummaryDialog } from "./Analysis.jsx";
import { Directories } from "./Directories.jsx";
import { EditReview } from "./EditReview.jsx";

function LatestVersion({ id, compare }) {
  const { t } = useLocale();
  const page = usePage("suggestions", { ids: [id] }, 0, 1);
  const current = page.data?.items[0];
  return <div className="rv-stack tight">
    <QueryState query={page} />
    {current && <>
      <strong>{t("Latest version · {status}", { status: proposalStatusLabel(current.status, t) })}</strong>
      <dl className="rv-facts">
        <Fact label={t("Suggestion title")}>{current.title}</Fact>
        <Fact label={t("Why change this?")}>{current.summary}</Fact>
        <Fact label={t("Proposed change")}>{current.proposed_change}</Fact>
        <Fact label={t("Folder to edit")}><Path path={current.target_root} /><Paths paths={current.target_paths} /></Fact>
        {current.reviewer_note && <Fact label={t("Your instructions")}>{current.reviewer_note}</Fact>}
      </dl>
      {selectableForDispatch(current) ? <>
        <p>{t("Keep what you typed and refresh untouched fields. Check the combined draft before saving again.")}</p>
        <button type="button" className="button" onClick={() => compare(current)}>{t("Update draft and review")}</button>
      </> : <p>{t("This suggestion is no longer editable. Copy any text you want to keep before closing.")}</p>}
    </>}
  </div>;
}

function Adjust({ item }) {
  const { t } = useLocale();
  const { show, close, workspace, notify } = useDesk();
  const action = useAction();
  const [base, setBase] = useState(item);
  const heading = useRef(null);
  const focusAfterRender = useFocusAfterRender();
  const stale = /suggestion changed since review/i.test(action.error?.message);
  const [edit, setEdit] = useState({
    title: item.title, summary: item.summary, proposed_change: item.proposed_change, reviewer_note: item.reviewer_note || "",
    target_kind: item.target_kind, target_root: item.target_root, category: item.category, severity: item.severity,
  });
  const [paths, setPaths] = useState(item.target_paths.join("\n"));
  function compare(latest) {
    setEdit(Object.fromEntries(Object.entries(edit).map(([key, draft]) =>
      [key, draft === (base[key] ?? "") ? latest[key] ?? "" : draft])));
    if (paths === base.target_paths.join("\n")) setPaths(latest.target_paths.join("\n"));
    setBase(latest);
    action.clear();
    focusAfterRender(() => {
      heading.current?.focus({ preventScroll: true });
      heading.current?.scrollIntoView({ block: "start" });
    });
  }
  const files = parseLines(paths);
  const fileIssue = fileListIssue(files, t);
  const folders = workspace.targets.filter(d => d.enabled);
  const current = folders.find(f => f.root_path === edit.target_root);
  const field = key => ({ value: edit[key], onChange: e => setEdit({ ...edit, [key]: e.target.value }) });
  const required = !edit.title.trim() ? t("Suggestion title") : !edit.summary.trim() ? t("Why change this?")
    : !edit.proposed_change.trim() ? t("Proposed change") : "";
  const issue = required ? t("Complete the field “{field}”.", { field: required })
    : !current ? t("Choose an enabled folder or add one to continue.") : fileIssue;
  const ready = !stale && !issue;
  const save = () => action.run({ op: "edit_proposal", id: item.id, review: base.review, edit: { ...edit, target_paths: files } }, () => {
    close();
    notify("Suggestion updated. No files changed.", null, item.id);
  });
  return <Dialog title={t("Adjust suggestion")} busy={action.busy}
    footer={<>
      <div className="rv-confirm-meta">
        {issue ? <span className="rv-warning" role="status">{issue}</span>
          : <span className="rv-safety"><Icon name="shield" size={17} />{t("No file edits")}</span>}
      </div>
      <button className="button primary" type="button" disabled={!ready || action.busy} onClick={save}>{t("Save suggestion only")}</button>
    </>}>
    {base !== item && <p tabIndex={-1} ref={heading} className="rv-note">
      {t("Check the updated draft and destination before saving.")}
    </p>}
    <fieldset className="rv-stack" disabled={action.busy}>
      <label>{t("Suggestion title")}<input {...field("title")} maxLength={160} required /></label>
      <label>{t("Why change this?")}<textarea {...field("summary")} maxLength={1600} rows={3} required /></label>
      <label>{t("Proposed change")}<textarea {...field("proposed_change")} maxLength={8192} rows={5} required /></label>
      <label>{t("Folder to edit")}
        <select value={edit.target_root} onChange={e => {
          const folder = folders.find(row => row.root_path === e.target.value);
          setEdit({ ...edit, target_root: folder.root_path, target_kind: { project: "project_doc", doc_root: "workspace_doc", skill_root: "skill" }[folder.kind] });
        }}>
          {!current && <option value={edit.target_root} disabled>{visibleText(edit.target_root)}</option>}
          {folders.map(folder => <option key={folder.id} value={folder.root_path}>{visibleText(folder.name)} · {visibleText(folder.root_path)}</option>)}
        </select>
      </label>
      {!current && <p role="alert" className="rv-warning">{t("Choose an enabled folder or add one to continue.")}</p>}
      <div className="rv-between">
        <Path path={edit.target_root} />
        <button type="button" className="rv-link" onClick={() => show(Directories)}>{t("Manage folders")}</button>
      </div>
      <div className="rv-stack tight">
        <label>{t("Files in this folder, one per line")}
          <textarea value={paths} onChange={e => setPaths(e.target.value)} rows={2} required aria-invalid={!!fileIssue} />
        </label>
        <p className={fileIssue ? "rv-warning" : "rv-muted"}>{fileIssue || t("List 1–8 files, such as AGENTS.md or docs/testing.md.")}</p>
      </div>
      <details>
        <summary>{t("Instructions and classification")}</summary>
        <div className="rv-stack tight">
          <label>{t("Instructions for the editing tool (optional)")}<textarea {...field("reviewer_note")} maxLength={2000} rows={3} /></label>
          <label>{t("Document type")}
            <select {...field("target_kind")}>{PROPOSAL_TARGET_KINDS.map(k => <option value={k} key={k}>{targetKindLabel(k, t)}</option>)}</select>
          </label>
          <div className="rv-fields">
            <label>{t("Topic")}<select {...field("category")}>{PROPOSAL_CATEGORIES.map(k => <option key={k} value={k}>{categoryLabel(k, t)}</option>)}</select></label>
            <label>{t("Priority")}<select {...field("severity")}>{["high", "medium", "low"].map(k => <option value={k} key={k}>{severityLabel(k, t)}</option>)}</select></label>
          </div>
        </div>
      </details>
    </fieldset>
    <Problem error={action.error} action>
      {stale && <LatestVersion id={item.id} compare={compare} />}
    </Problem>
  </Dialog>;
}

function Ignore({ item }) {
  const { t } = useLocale();
  const { close, notify, setSelection } = useDesk();
  const action = useAction();
  const [reason, setReason] = useState(""), [period, setPeriod] = useState("30");
  const submit = () => action.run({ op: "set_proposal_status", id: item.id, review: item.review, status: "rejected",
    reason: reason.trim() || null, suppress_days: period === "forever" ? null : Number(period) }, () => {
    close();
    setSelection(ids => ids.filter(id => id !== item.id));
    notify("Suggestion ignored. Find it under Ignored to reopen it.", null, item.id);
  });
  return <Dialog compact title={t("Ignore suggestion")} busy={action.busy}
    footer={<>
      <div className="rv-confirm-meta"><span className="rv-safety"><Icon name="shield" size={17} />{t("No file edits")}</span></div>
      <button type="button" className="button primary" onClick={submit} disabled={action.busy}>{t("Ignore suggestion")}</button>
    </>}>
    <h3>{item.title}</h3>
    <p>{t("You can reopen this suggestion under Ignored.")}</p>
    <label>{t("When can the same suggestion appear again?")}
      <select value={period} onChange={e => setPeriod(e.target.value)} disabled={action.busy}>
        <option value="0">{t("At the next analysis")}</option>
        {[7, 30, 90].map(days => <option key={days} value={days}>{t("After {days} days", { days })}</option>)}
        <option value="forever">{t("Only if I reopen it")}</option>
      </select>
    </label>
    <label>{t("Reason (optional)")}
      <textarea maxLength={500} value={reason} onChange={e => setReason(e.target.value)} rows={3} disabled={action.busy} />
    </label>
    <p className="rv-muted">{period === "0"
      ? t("The reason stays in this record and will not be sent to AI.")
      : t("The reason may be shared with AI in future analyses of this folder. Avoid sensitive details.")}</p>
    <Problem error={action.error} action />
  </Dialog>;
}

function Source({ entry }) {
  const { t, date } = useLocale();
  const { show } = useDesk();
  const tool = [toolName(entry.distill_tool, t), entry.distill_model].filter(Boolean).join(" · ");
  return <div className="rv-evidence">
    <div className="rv-between">
      <h4>{!entry.excerpt ? t("No excerpt was supplied. Check the source summary.")
        : entry.quoted ? t("Session excerpt") : t("AI interpretation · check against the summary")}</h4>
      {entry.digest_id && <button type="button" className="rv-link" onClick={() => show(SummaryDialog, { id: entry.digest_id, summaryFirst: true })}>
        {t("View source summary")}
      </button>}
    </div>
    {entry.excerpt && <blockquote>{entry.excerpt}</blockquote>}
    <details>
      <summary><span>{visibleText(entry.session_name) || t("Source details")}</span> <Time value={entry.observed_at} compact /></summary>
      <dl className="rv-facts">
        <Fact label={t("Recorded")}>{date(entry.observed_at)}</Fact>
        {tool && <Fact label={t("AI tool and model")}>{tool}</Fact>}
      </dl>
    </details>
  </div>;
}

function Suggestion({ item, canSelect }) {
  const { t, date } = useLocale();
  const { show, selection, setSelection, jump, notify, workspace } = useDesk();
  const action = useAction();
  const selected = selection.includes(item.id);
  const editable = selectableForDispatch(item);
  const available = workspace.targets.some(row => row.enabled && row.root_path === item.target_root);
  const status = item.status;
  const evidence = [...(item.evidence || [])].reverse();
  function change(status, message) {
    action.run({ op: "set_proposal_status", id: item.id, review: item.review, status }, () => {
      setSelection(prev => prev.filter(id => id !== item.id));
      notify(message, null, item.id);
    });
  }
  return <article className={"rv-panel rv-stack rv-suggestion" + (selected ? " chosen" : "")}>
    <div className="rv-between">
      <div className="rv-suggestion-title">
        {editable && canSelect && <input type="checkbox" checked={selected} disabled={action.busy || !selected && (!available || selection.length >= 32)}
          title={t("Select for batch editing")} aria-label={t("Select {title} for batch editing", { title: item.title })}
          onChange={() => setSelection(prev => selected ? prev.filter(id => id !== item.id) : [...prev, item.id])} />}
        <h3>{item.title}</h3>
      </div>
      <Badge tone={status === "apply_failed" ? "negative" : status === "pending" ? "accent" : ["applied_in_worktree", "merged", "applied"].includes(status) ? "positive" : ""}>{status === "approved" && item.dispatch_id ? t("Accepted · check earlier edits") : proposalStatusLabel(status, t)}</Badge>
    </div>
    <div className="rv-file-block">
      <span className="rv-muted">{targetKindLabel(item.target_kind, t)}</span>
      <FolderPath path={item.target_root} />
      <Paths paths={item.target_paths} />
    </div>
    <div className="rv-reason"><h4>{t("Why change this?")}</h4><p>{item.summary}</p></div>
    <div className="rv-wording">
      <h4>{t("Proposed change")} {item.edited_by_user && <Badge>{t("Edited by you")}</Badge>}</h4>
      <p>{item.proposed_change}</p>
      {item.reviewer_note && <div className="rv-instructions"><h4>{t("Your instructions")}</h4><p>{item.reviewer_note}</p></div>}
    </div>
    {evidence.length > 0 ? <>
      <Source entry={evidence[0]} />
      {evidence.length > 1 && <details>
        <summary>{t("More evidence ({count})", { count: evidence.length - 1 })}</summary>
        {evidence.slice(1).map((entry, i) => <Source key={i} entry={entry} />)}
      </details>}
    </> : <p className="rv-muted">{t("This earlier suggestion has no saved excerpt. Check the project documents before editing.")}</p>}
    {status === "rejected" && <div className="rv-note">
      <p>{!item.suppressed_until ? t("Similar suggestions are hidden until you reopen this one.")
        : item.suppressed_until > Date.now() ? t("Similar suggestions can return after {date}.", { date: date(item.suppressed_until) })
        : t("Similar suggestions can appear again. This reason is no longer shared with AI.")}</p>
      {item.reject_reason && <div><strong>{t("Reason for ignoring")}</strong><p>{item.reject_reason}</p></div>}
    </div>}
    {editable && !available && <div className="rv-note warn">
      <span>{t("This folder is disabled or no longer listed. Adjust the destination or enable the folder before reviewing edits.")}</span>{" "}
      <button className="rv-link" type="button" onClick={() => show(Directories)}>{t("Manage folders")}</button>
    </div>}
    {status === "apply_failed" && <Problem action error={item.apply_error} />}
    <Problem action error={action.error} />
    <fieldset disabled={action.busy} className="rv-row rv-review-actions">
      {editable && <>
        <div className="rv-row rv-decisions">
          <button type="button" className="button primary" disabled={!available} onClick={() => show(EditReview, { ids: [item.id] })}
            title={t("Preview the files and choose where edits will go.")}>
            {t("Review edits")}<Icon name="arrow" size={16} />
          </button>
          {status !== "approved" && <button type="button" className="button" onClick={() => change("approved",
            "Accepted. This step made no file changes.")}>{t("Accept only · no edits")}</button>}
        </div>
        <button type="button" className="rv-link" onClick={() => show(Adjust, { item })}>{t("Adjust")}</button>
        {status !== "snoozed" && <button type="button" className="rv-link" onClick={() => change("snoozed",
          "Deferred. Find this under Deferred when you are ready.")}>{t("Defer")}</button>}
        <button type="button" className="rv-link" onClick={() => show(Ignore, { item })}>{t("Ignore…")}</button>
      </>}
      {["snoozed", "approved", "rejected", "superseded"].includes(status) &&
        <button type="button" className="rv-link" onClick={() => change("pending", "Moved back to pending review.")}>{t("Reopen")}</button>}
      {item.dispatch_id && <button className="button" type="button" onClick={() => jump("changes", { dispatch_id: item.dispatch_id })}>
        {status === "applied_in_worktree" ? t("View changes") : t("View edit history")}
      </button>}
    </fieldset>
  </article>;
}

export function Suggestions({ view, update }) {
  const { t } = useLocale();
  const { workspace, selection, setSelection, show, jump } = useDesk();
  const { ids, source, reviewed, search = "", status = "", kind = "", category = "", offset = 0 } = view;
  const query = useDebounced(search);
  const page = usePage("suggestions", { query, ids, status: status || undefined, target_kind: kind || undefined, category: category || undefined }, offset);
  const filtered = !!(status || kind || category || search || ids);
  const reset = () => update({ search: "", status: "", kind: "", category: "", ids: undefined, source: undefined, reviewed: undefined, offset: 0 });
  const first = page.data?.total === 0 && !filtered && !selection.length && !query;
  return <div className="rv-stack">
    {ids && <div className="rv-context rv-between">
      <SessionTitle as="h2" key={source}>{reviewed ? t("Your last decision") : source ? t("Suggestions from {source}", { source }) : t("Suggestions for this task")}</SessionTitle>
      <button type="button" className="rv-link" onClick={reset}>{t("Show all suggestions")}</button>
    </div>}
    {!first && (!ids || ids.length > 1 || !!(search || kind || category || status)) && <div className="rv-filters">
      <Search label={t("Search suggestions or files")} value={search} onChange={search => update({ search, offset: 0 })} />
      <select value={status} aria-label={t("Suggestion status")} onChange={e => update({ status: e.target.value, offset: 0 })}>
        <option value="">{t("All statuses")}</option>
        {PROPOSAL_STATUSES.map(k => <option value={k} key={k}>{proposalStatusLabel(k, t)}{k === "pending" && !ids && !query && !kind && !category ? " (" + workspace.pending_count + ")" : ""}</option>)}
      </select>
      <details>
        <summary>{t("More filters")}{(kind || category) && " · " + t("Active")}</summary>
        <div className="rv-row">
          <select value={kind} aria-label={t("Document type")} onChange={e => update({ kind: e.target.value, offset: 0 })}>
            <option value="">{t("All document types")}</option>
            {PROPOSAL_TARGET_KINDS.map(k => <option key={k} value={k}>{targetKindLabel(k, t)}</option>)}
          </select>
          <select value={category} aria-label={t("Topic")} onChange={e => update({ category: e.target.value, offset: 0 })}>
            <option value="">{t("All topics")}</option>
            {PROPOSAL_CATEGORIES.map(k => <option key={k} value={k}>{categoryLabel(k, t)}</option>)}
          </select>
        </div>
      </details>
      {(status || search || category || kind) && <button type="button" className="rv-link" onClick={() => update({ search: "", status: "", kind: "", category: "", offset: 0 })}>{t("Clear filters")}</button>}
    </div>}
    {selection.length > 0 && <div className="rv-batch rv-between">
      <strong>{selectedCountLabel(selection.length, t)}</strong>
      <div className="rv-row">
        <button type="button" className="rv-link" onClick={() => setSelection([])}>{t("Clear selection")}</button>
        <button type="button" className="button primary" onClick={() => show(EditReview, { ids: selection })}>{t("Review selected edits")}</button>
      </div>
      {page.data && selection.some(id => !page.data.items.some(item => item.id === id)) &&
        <p>{t("The selection includes suggestions outside this page. Check all folders and files in the preview.")}</p>}
      {selection.length === 32 && <p>{t("Up to 32 suggestions per batch.")}</p>}
    </div>}
    <QueryState query={page} />
    {page.data?.items.map(item => <Suggestion key={item.id} item={item} canSelect={ids?.length !== 1 || selection.length > 0} />)}
    {first && <div className="rv-panel"><Empty title={t("No suggestions yet")} icon="spark">
      <p>{t("Choose a session, then select Generate suggestions with AI.")}</p>
      <button type="button" className="button primary" onClick={() => jump("analyze")}>{t("Choose a Codex session")}</button>
    </Empty></div>}
    {page.data && !page.data.total && !first && <div className="rv-panel"><Empty title={t("No matching suggestions")} icon="filter">
      <button className="button" type="button" onClick={reset}>{t("Show all suggestions")}</button>
    </Empty></div>}
    <Pager data={page.data} onChange={offset => update({ offset })} />
  </div>;
}
