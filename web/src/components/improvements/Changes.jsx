import React, { useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { toolName, permissionName } from "../../ai.js";
import { Badge, Dialog, Empty, Fact, FolderPath, Loading, Pager, Path, Paths, Problem, QueryState, Time, useAction, useData, useDesk, usePage, visibleText } from "./Shared.jsx";
import { Icon } from "../Icons.jsx";
import { EditReview } from "./EditReview.jsx";

const states = {
  running: "Editing",
  ready: "Ready to merge",
  applied: "Originals edited",
  merged: "Merged",
  failed: "Edit failed",
  past_failure: "Earlier failure",
  closed: "Closed",
};

export function FileDiff({ file }) {
  const { t } = useLocale();
  let added = 0, removed = 0, hunk = false;
  const lines = [];
  for (const line of file.diff.split("\n")) {
    if (!line) continue;
    if (line.startsWith("@@")) hunk = true;
    if (!hunk && !/^(old|new|deleted) (file )?mode /.test(line)) continue;
    let tone = "";
    if (line[0] === "+") { tone = "added"; added++; }
    else if (line[0] === "-") { tone = "removed"; removed++; }
    else if (line.startsWith("@@")) tone = "hunk";
    let display = line;
    const range = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
    const mode = /^(old|new|deleted) (?:file )?mode (\d+)$/.exec(line);
    if (range) {
      const [, before, after] = range;
      display = before === "0" || after === "0" || before === after
        ? t("From line {line}", { line: before === "0" ? after : before })
        : t("Original line {before} → Updated line {after}", { before, after });
    } else if (mode) {
      const [, kind, code] = mode;
      const permission = code === "100755" ? t("Executable") : code === "100644" ? t("Regular file") : code;
      display = kind === "new" ? t("New permissions · {permission}", { permission })
        : t("Original permissions · {permission}", { permission });
    } else if (line === "\\ No newline at end of file") {
      display = t("No newline at the end of this file");
    }
    // Keep the patch marker separate from Markdown bullets in the text.
    if (hunk && /^[+ -]/.test(line)) display = line[0] + "  " + line.slice(1);
    const text = visibleText(display) + "\n";
    // Group contiguous lines to keep long changes usable with a keyboard.
    if (lines.at(-1)?.tone === tone) lines.at(-1).text += text;
    else lines.push({ tone, text });
  }
  return <details className="rv-diff" open>
    <summary><Path path={file.path} /> {file.new_file || file.diff.includes("\nnew file mode ") ? t("New file") : file.diff.includes("\ndeleted file mode ") ? t("Deleted file") : ""}
      {" · "} <strong className="positive">+{added}</strong> <strong className="negative">−{removed}</strong>
    </summary>
    <pre dir="ltr" tabIndex={0} aria-label={t("Changes in {file}", { file: visibleText(file.path) })}>
      {lines.map(({ tone, text }, i) => <span className={tone} key={i}>{text}</span>)}
    </pre>
  </details>;
}

function MergeReceipt({ result }) {
  const { t } = useLocale();
  return <div className="rv-stack tight">
    <strong>{t("Merged into the original project · Files changed {count}", { count: result.applied_paths.length })}</strong>
    {result.worktree_removed ? <span>{t("The independent copy was removed.")}</span>
      : <div>{t("Independent copy kept at")} <Path path={result.worktree_path} /></div>}
  </div>;
}

function Merge({ item }) {
  const { t } = useLocale();
  const { close, notify, jump, openPage } = useDesk();
  const action = useAction();
  const [keep, setKeep] = useState(false);
  const id = item.ready_id || item.proposal_ids[0];
  const query = useData({ op: "preview_merge", id }, { live: false });
  const review = query.data;
  const ready = !!review?.review && !review.blocking_error && !query.updating && !action.busy && !action.error;
  function submit() {
    if (ready) action.run({ op: "merge_reviewed", id, review: review.review, keep_worktree: keep }, result => {
      close();
      notify(<MergeReceipt result={result} />);
    });
  }
  return <Dialog title={t("Review changes before merging")} busy={action.busy} wide
    cancelLabel={t("Leave unmerged")}
    footer={<>
      {review?.review && <div className="rv-confirm-meta">
        <label className="rv-check">
          <input type="checkbox" disabled={action.busy} checked={keep} onChange={e => setKeep(e.target.checked)} />
          {t("Keep the independent copy after merging")}
        </label>
        {!keep && <span>{t("Otherwise Relay removes the copy only if safe.")}</span>}
      </div>}
      <button className="button primary" disabled={!ready} type="button" onClick={submit}>
        {action.busy ? t("Merging…") : review?.files.length === 1 ? t("Merge this file into the project") : review ? t("Merge all {count} files into the project", { count: review.files.length }) : t("Merge into project")}
      </button>
    </>}>
    <div className="rv-stack tight">
      <h3>{t("Write all changes to the original project")}</h3>
      <Path path={item.target_root} />
      <div className="rv-row rv-safety"><Icon name="shield" size={18} />
        <span>{t("Merging does not use AI")}</span><span>{t("No Git commit or push")}</span>
      </div>
    </div>
    <QueryState query={query}>{t("Checking both folders and reading the changes…")}</QueryState>
    {review?.blocking_error && <div className="rv-stack tight">
      <strong>{t("You can inspect this copy now. Merging is blocked.")}</strong>
      <Problem error={review.blocking_error}>
        <button className="button" type="button" onClick={query.retry}>{t("Check again")}</button>
        {/active Codex/i.test(review.blocking_error) &&
          <button className="rv-link" type="button" onClick={() => openPage("sessions")}>{t("Check Codex sessions")}</button>}
      </Problem>
    </div>}
    {review && <>
      {review.target_head !== review.base && <div className="rv-note warn">
        <strong>{t("The original project has new commits.")}</strong>
        <p>{t("This preview compares the copy with its starting point. Git will check that the changes still apply.")}</p>
      </div>}
      <div className="rv-merge-subject">
        {review.suggestions.length > 1 && <h3>{t("Suggestions merged together ({count})", { count: review.suggestions.length })}</h3>}
        {review.suggestions.map(s => <div key={s.id}><strong>{s.title}</strong></div>)}
      </div>
      <div className="rv-stack tight">
        <div className="rv-between">
          <h3>{t("File changes")}</h3>
          <div className="rv-row rv-change-key">
            <span>{t("+ Added")}</span><span>{t("− Removed")}</span>
          </div>
        </div>
        {review.files.map(file => <FileDiff key={file.path} file={file} />)}
      </div>
      <details className="rv-merge-source">
        <summary>{t("Independent copy and original requests")}</summary>
        <Path path={item.worktree_path} />
        {review.suggestions.map(s => <div className="rv-row" key={s.id}><strong>{s.title}</strong><Paths paths={s.paths} /></div>)}
      </details>
      <span className="rv-muted">{t("If the files change, review them again before merging.")}</span>
    </>}
    <Problem action error={action.error}>
      <button type="button" className="button" onClick={() => { action.clear(); query.retry(); }}>{t("Refresh preview")}</button>
      <button type="button" className="rv-link" onClick={() => jump("changes", { dispatch_id: item.dispatch_id })}>{t("View edit history")}</button>
    </Problem>
  </Dialog>;
}

function EditTask({ item }) {
  const { t } = useLocale();
  const { show, jump, openJob, openPage } = useDesk();
  const { state } = item;
  const direct = item.mode !== "isolated" && !item.worktree_path;
  const failed = state === "failed" || state === "past_failure";
  const changed = item.changed_files || [];
  const retry = item.retry_ids || [];
  const task = item.target || {};
  return <article className="rv-panel rv-stack rv-task">
    <div className="rv-between">
      <div className="rv-heading">
        <Badge tone={failed ? "negative" : state === "running" || state === "ready" ? "accent" : "positive"}>{t(states[state])}</Badge>
        <strong>{direct ? t("Direct edit") : t("Independent Git copy")}</strong>
        <FolderPath path={item.target_root} />
      </div>
      <Time value={item.created_at} />
    </div>
    <div className="rv-stack tight">
      {item.titles.map((title, index) => <h3 key={index}>{title}</h3>)}
      {changed.length > 0 && <div className="rv-row rv-changed-files">
        <span className="rv-muted">{t("Changed files ({count})", { count: item.changed_count ?? changed.length })}</span>
        <Paths paths={changed} />
        {item.changed_count > changed.length && <span className="rv-muted">{t("Only some names were recorded. Check the folder for all changes.")}</span>}
      </div>}
    </div>
    {state === "running" && <Loading>{item.job_status === "queued" ? t("Queued") : direct
      ? t("Editing original files. A failed or stopped task may leave changes.")
      : t("Editing an independent copy. Your project stays unchanged until you merge.")}</Loading>}
    {state === "ready" && <div className="rv-next rv-between">
      <span className="rv-safety"><Icon name="shield" size={18} />{t("Only the copy changed. Review it before merging.")}</span>
      <button type="button" className="button primary" onClick={() => show(Merge, { item })}>{t("View changes")}<Icon name="arrow" size={16} /></button>
    </div>}
    {state === "applied" && <p>{t("Original files were edited directly. No merge is needed.")}</p>}
    {state === "merged" && <p>{t("Review the original files before committing. Nothing was committed or pushed by the merge.")}</p>}
    {failed && <>
      <Problem action error={item.error || "Edit task failed"} />
      {direct && !!item.job_id && <p className="rv-warning">{t("Check original files for partial changes before retrying.")}</p>}
      {state === "past_failure" && <p className="rv-muted">{t("The suggestions have moved on. Check their current status before taking action.")}</p>}
    </>}
    <details>
      <summary>{t("Locations, authorized files and task settings")}</summary>
      <dl className="rv-facts">
        <Fact label={t("Original project")}><Path path={item.target_root} /></Fact>
        {item.worktree_path && <Fact label={state === "merged" ? t("Copy at edit time") : t("Independent Git copy")}><Path path={item.worktree_path} /></Fact>}
        <Fact label={t("Authorized files")}><Paths paths={item.write_paths} /></Fact>
        <Fact label={t("AI tool and model")}>{[toolName(task.tool, t), task.model].filter(Boolean).join(" · ")}</Fact>
        {item.permission && <Fact label={t("Command permission")}>{permissionName(task.tool, item.permission, t)}</Fact>}
      </dl>
    </details>
    <div className="rv-row">
      {state === "failed" && retry.length > 0 && <button type="button" className="button primary" onClick={() => show(EditReview, { ids: retry })}>{t("Review retry for this folder")}</button>}
      <button type="button" className="rv-link" onClick={() => jump("suggestions", { ids: item.proposal_ids })}>{t("Related suggestions")}</button>
      {item.job_id && <button className="rv-link" type="button" onClick={() => openJob(item.job_id)}>{t("View AI task")}</button>}
      {failed && <button type="button" className="rv-link" onClick={() => openPage("ai")}>{t("AI task delegation")}</button>}
    </div>
  </article>;
}

export function Changes({ view, update }) {
  const { t } = useLocale();
  const { jump, refresh } = useDesk();
  const { state = "", dispatch_id, offset = 0 } = view;
  const page = usePage("changes", { state: state || undefined, dispatch_id }, offset);
  const filtered = !!(state || dispatch_id);
  const clear = () => update({ state: "", dispatch_id: undefined, offset: 0 });
  return <div className="rv-stack">
    {(filtered || page.data?.total > 0) && <div className="rv-context rv-between">
      <h2>{dispatch_id ? t("Tasks in this edit request") : t("Edit history")}</h2>
      <div className="rv-row">
        <select value={state} aria-label={t("Edit status")} onChange={e => update({ state: e.target.value, offset: 0 })}>
          <option value="">{t("All statuses")}</option>
          {Object.entries(states).map(([key, label]) => <option value={key} key={key}>{t(label)}</option>)}
        </select>
        <button type="button" className="rv-link" onClick={refresh}>{t("Refresh")}</button>
        {filtered && <button type="button" className="rv-link" onClick={clear}>{t("Show all edit history")}</button>}
      </div>
    </div>}
    <QueryState query={page} />
    {page.data?.items.map(item => <EditTask item={item} key={item.dispatch_id + item.target_root} />)}
    {page.data && !page.data.total && <div className="rv-panel">
      {filtered ? <Empty icon="filter" title={t("No matching edits")}><button className="button" onClick={clear}>{t("Clear filters")}</button></Empty>
        : <Empty icon="clock" title={t("No files edited yet")}>
          <p>{t("Choose Review edits on a suggestion and confirm to start an edit task.")}</p>
          <button className="button primary" type="button" onClick={() => jump("suggestions")}>{t("Review suggestions")}</button>
        </Empty>}
    </div>}
  </div>;
}
