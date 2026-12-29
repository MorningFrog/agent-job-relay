import React, { useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { analysisReasons, digestStatusLabel, proposalStatusLabel } from "../../insights.js";
import { toolName } from "../../ai.js";
import { Icon } from "../Icons.jsx";
import { Badge, Dialog, Fact, FolderPath, JumpLink, Loading, Path, Problem, QueryState, SessionTitle, Time, useAction, useData, useDesk, visibleText } from "./Shared.jsx";
import { DirectoryChoices } from "./Directories.jsx";
import { ModelPicker, ModelRecovery, useModel } from "./Model.jsx";

export function SessionIdentity({ row, compact = false, showFolder = true }) {
  const { t } = useLocale();
  return <div className="rv-identity">
    <div className="rv-row">
      <SessionTitle key={row.thread_id}>{(row.session_name || row.name)?.trim() || t("Untitled session")}</SessionTitle>
      <Time value={row.created_at || row.updated_at} />
    </div>
    {showFolder && (row.cwd ? compact ? <FolderPath path={row.cwd} /> : <Path path={row.cwd} /> : <span className="rv-warning">{t("No project folder reported")}</span>)}
  </div>;
}

export function Summary({ row }) {
  const { t, date } = useLocale();
  const { digest: d = {}, metrics: m = {} } = row;
  const failures = d.failure_clusters || [];
  const user = d.user_messages || [], agent = d.agent_messages || [];
  const files = d.top_file_churn || [];
  const jobs = d.relay_jobs;
  const matches = d.steering_matches || [];
  const excerpts = [
    ...user.map(msg => ({ ...msg, speaker: t("You") })),
    ...agent.map(msg => ({ ...msg, speaker: "Codex" })),
  ].sort((a, b) => a.at_ms - b.at_ms);
  return <div className="rv-stack tight rv-summary">
    <p className="rv-muted">{m.since
      ? t("Since {date} · New events {count}", { date: date(m.since), count: m.new_items ?? 0 })
      : t("Recent activity ({count})", { count: m.new_items ?? 0 })}
      {m.new_turns > 0 && " · " + (m.new_turns === 1 ? t("1 new turn") : t("{count} new turns", { count: m.new_turns }))}
    </p>
    {m.truncated && <p className="rv-warning">{t("Some activity falls outside the reading limit. This summary covers only part of the session.")}</p>}
    {failures.length > 0 && <div className="rv-stack tight">
      <strong>{t("Commands that failed")}</strong>
      {failures.map((f, i) => <div key={i} className="rv-row">
        <Badge tone="warning">{f.count === 1 ? t("1 failure") : t("{count} failures", { count: f.count })}</Badge><code>{f.command_prefix}</code>
      </div>)}
    </div>}
    {!!user.length && <div>
      <strong>{t("Latest saved request")}</strong>
      <blockquote>{user.at(-1).excerpt}</blockquote>
    </div>}
    {excerpts.length > 0 ? <details>
      <summary>{t("Read session excerpts ({count})", { count: excerpts.length })}</summary>
      {excerpts.map((x, i) => <div className="rv-excerpt" key={i}>
        <strong>{x.speaker}</strong> <span className="rv-muted">{x.at_ms ? date(x.at_ms) : ""}</span>
        <blockquote>{x.excerpt}</blockquote>
      </div>)}
    </details> : <p className="rv-muted">{t("No message text was available. Commands and file activity can still inform suggestions.")}</p>}
    {matches.length > 0 && <details>
      <summary>{t("Messages matching keywords ({count})", { count: matches.length })}</summary>
      {matches.map((x, i) => <div key={i}><span>{x.patterns?.join(" · ")}</span><blockquote>{x.excerpt}</blockquote></div>)}
    </details>}
    {!!files.length && <details>
      <summary>{t("File activity ({count})", { count: files.length })}</summary>
      {files.map(([file, count], i) => <p key={i}><Path path={file} /> × {count}</p>)}
    </details>}
    {jobs && (jobs.completed > 0 || jobs.failed > 0 || jobs.active > 0) && <details>
      <summary>{t("Relay tasks in this folder and its subfolders")}</summary>
      <p>{t("{completed} completed · {failed} failed · {active} active", jobs)}</p>
      {jobs.failed_samples?.map((job, i) => <p key={i}>{job.title} {job.detail}</p>)}
    </details>}
    <details>
      <summary>{t("Full summary data and identifiers")}</summary>
      <pre>{JSON.stringify({ thread_id: row.thread_id, cwd: row.cwd, trigger_reasons: row.trigger_reasons, metrics: m, digest: d }, null, 2)}</pre>
    </details>
  </div>;
}

function Materials({ preview, heading, contents }) {
  const { t } = useLocale();
  const files = preview.documents;
  return <section className="rv-materials rv-stack tight" ref={contents}>
    <div className="rv-between">
      <h3 ref={heading} tabIndex={-1}>{t("What your AI provider may receive")}</h3>
      <span className="rv-muted">{t("Check for private information before sharing.")}</span>
    </div>
    <details>
      <summary>
        {t("Session summary")}
        <span>{t("Messages, commands, file activity and task details")}</span>
      </summary>
      <dl className="rv-facts">
        <Fact label={t("Session data")}>{t("Message excerpts, commands, tools used, file activity and document counts.")}</Fact>
        <Fact label={t("Related tasks")}>{t("Recent Relay tasks in the session folder and its subfolders.")}</Fact>
      </dl>
      <Summary row={preview.summary} />
    </details>
    <details>
      <summary>{t("Document copies ({count})", { count: files.length })}
        <span>{files.slice(0, 2).map(doc => visibleText(doc.path)).join(" · ")}{files.length > 2 && " …"}</span>
      </summary>
      {files.map(doc => <details className="rv-document" key={doc.snapshot_file}>
        <summary>{preview.targets.find(row => row.id === doc.target_id)?.name} / {visibleText(doc.path)}
          {doc.truncated && " · " + t("Excerpt only")}
        </summary>
        <pre>{doc.text}</pre>
      </details>)}
      {!files.length && <p>{t("No matching documents. AI may still suggest creating a file.")}</p>}
    </details>
    {(preview.omitted > 0 || files.some(d => d.truncated)) && <p className="rv-warning">
      {t("Some files were skipped or shortened. Only the copies shown here are included.")}
    </p>}
    {!!preview.existing.length && <details>
      <summary>{t("Earlier suggestions and reasons for ignoring them ({count})", { count: preview.existing.length })}</summary>
      {preview.existing.map(item => <div className="rv-excerpt" key={item.id}>
        <strong>{item.title}</strong> · {proposalStatusLabel(item.status, t)}
        <p>{item.reject_reason}</p>
      </div>)}
    </details>}
    <details className="rv-identifiers">
      <summary>{t("Folder paths and identifiers")}</summary>
      <pre>{JSON.stringify({ digest_id: preview.summary.digest_id, thread_id: preview.summary.thread_id, cwd: preview.summary.cwd, targets: preview.targets, existing: preview.existing }, null, 2)}</pre>
    </details>
  </section>;
}

// Launch errors and saved rule failures use the existing plain-text error
// field. This label is only appropriate before an AI job has been admitted.
function inputFailure(message) {
  const prefix = "cannot read file or directory ";
  if (!message?.startsWith(prefix)) return null;
  return message.slice(prefix.length).replace(/: [^:\n]* \(os error \d+\)$/, "").split(": cannot access target root ")[0];
}

export function AnalysisReview({ row, previous = false }) {
  const { t, locale } = useLocale();
  const { dismiss, show, openPage, refresh } = useDesk();
  const materials = useRef(null);
  const contents = useRef(null);
  function inspect() {
    // Open the top-level material groups, leaving file text and raw IDs optional.
    for (const group of contents.current.querySelectorAll(":scope > details:not(.rv-identifiers)")) group.open = true;
  }
  const blockedInput = useRef(null);
  const [ids, setIds] = useState(undefined);
  const [seconds, setSeconds] = useState("300");
  const query = useData({ op: "preview_analysis", digest_id: row.id, target_ids: ids }, { live: false });
  const action = useAction();
  const folders = useRef(null);
  const blocked = query.data?.blocking_error;
  const preview = query.data?.review ? query.data : null;
  const selected = ids ?? query.data?.targets.map(item => item.id) ?? [];
  // Keep the model selection stable while a folder change or retry rebuilds the preview.
  const model = useModel();
  const validTime = Number.isInteger(Number(seconds)) && Number(seconds) >= 30 && Number(seconds) <= 1800;
  const unknown = action.error && !action.error.status;
  const failedInput = action.error?.status === 400 && inputFailure(action.error.message);
  const ready = model.ready && validTime && selected.length > 0 && preview && !query.updating && !query.error && !action.busy && !action.error;
  function checkAnalysis() {
    dismiss();
    show(SummaryDialog, { id: row.id });
  }
  function submit() {
    if (!ready) return;
    action.run({
      op: "start_analysis", digest_id: row.id, review: preview.review, target_ids: selected, language: locale,
      distill_target: { target: model.target, timeout_seconds: Number(seconds) },
    }, checkAnalysis);
  }
  return <Dialog title={t("Review before AI analysis")} busy={action.busy}
    footer={<>
      <div className="rv-confirm-meta">
        {blocked || query.error ? <>
          <span className="rv-warning">{t("Preview unavailable. Nothing has been sent.")}</span>
          {blocked && <JumpLink target={blockedInput}>{t("Show the file or folder")}</JumpLink>}
        </>
          : model.ready && selected.length > 0 ? <>
          <strong className="rv-recipient">{toolName(model.target.tool, t)} · {model.target.model}</strong>
          <div className="rv-row">
            <span>{t("May use quota")}</span>
            <span className="rv-safety"><Icon name="shield" size={17} />{t("No file edits")}</span>
          </div>
          {preview && <div className="rv-row rv-preview-link">
            <JumpLink target={materials} onReveal={inspect}>{t("Inspect what will be sent")}</JumpLink>
            <span>{t("Folders {folders} · File copies {files}", { folders: selected.length, files: preview.documents.length })}</span>
          </div>}
        </> : query.loading ? <span>{t("Preparing…")}</span>
          : !selected.length ? <JumpLink target={folders}>{t("Choose a folder first")}</JumpLink>
          : <ModelRecovery model={model} />}
      </div>
      <button type="button" className="button primary" disabled={!ready} onClick={submit}>
      {action.busy ? t("Submitting…") : t("Send to AI for suggestions")}
    </button></>}>
    <div className="rv-stack tight">
      <SessionIdentity row={row} showFolder={!preview?.targets.some(dir => dir.root_path === row.cwd)} />
      {previous && <p className="rv-muted">{t("No new activity. You are reviewing the previous summary.")}</p>}
    </div>
    {row.distill_job_id && <p className="rv-note warn">{t("This summary was submitted before. Running it again may use more quota.")}</p>}
    <fieldset disabled={action.busy} className="rv-stack">
      <div className="rv-stack tight">
        <Problem error={blocked} retry={query.retry} title={t("Cannot read this file or folder")} heading={blockedInput} hint={<>
          <Path path={query.data?.blocked_path} />
          <p>{t("Check its location and permissions, then retry or choose another folder.")}</p>
        </>} />
        <DirectoryChoices manual heading={folders} values={selected} items={query.data?.targets} expanded={!selected.length && !!preview}
          onChange={value => { setIds(value); action.clear(); }} onRefresh={query.retry} />
      </div>
      <QueryState query={query}>{t("Preparing a local preview. Nothing has been sent.")}</QueryState>
      {preview && selected.length > 0 && <Materials preview={preview} heading={materials} contents={contents} />}
      {selected.length > 0 && <ModelPicker model={model} invalidOption={!validTime}>
        <label>{t("Maximum run time in seconds (30–1,800)")}
          <input type="number" min={30} max={1800} required value={seconds} onChange={e => setSeconds(e.target.value)} />
        </label>
        {!validTime && <p className="rv-warning">{t("Enter a whole number in the range shown.")}</p>}
      </ModelPicker>}
    </fieldset>
    <Problem error={action.error} action title={failedInput && t("Cannot read the selected material")} hint={failedInput && <>
      <Path path={failedInput} />
      <p>{t("Check the path and permissions, then choose Refresh preview.")}</p>
      <p>{t("Nothing was sent to AI.")}</p>
    </>}>
      {unknown ? <button className="button primary" type="button" onClick={checkAnalysis}>{t("Check this analysis")}</button>
        : <button className="button" type="button" onClick={() => { action.clear(); query.retry(); refresh(); }}>{t("Refresh preview")}</button>}
      {!unknown && !failedInput && /model|tool|installation|instance|login|provider/i.test(action.error?.message) && <button className="button" type="button" onClick={() => openPage("ai")}>{t("AI task delegation")}</button>}
    </Problem>
  </Dialog>;
}

function Outcome({ outcome = {}, label, expanded = false }) {
  const { t } = useLocale();
  const { jump } = useDesk();
  const { linked, created = [], updated = [], suppressed = [] } = outcome;
  const ids = Array.from(new Set(linked || [...created, ...updated, ...suppressed]));
  if (!ids.length) {
    const message = linked ? t("No suggestions are linked to this older analysis.")
      : t("AI found no new changes to recommend.");
    if (!expanded) return <p className="rv-muted">{message}</p>;
    return <div className="rv-row rv-outcome">
      <div>
        <strong>{message}</strong>
        <p>{linked ? t("Search for the topic in your suggestions.")
          : t("Try a session with repeated corrections or failed commands.")}</p>
      </div>
      <button type="button" className="button" onClick={() => linked ? jump("suggestions") : jump("analyze")}>
        {linked ? t("Review suggestions") : t("Choose another session")}
      </button>
    </div>;
  }
  const counts = [
    created.length && t("{count} new", { count: created.length }),
    updated.length && t("{count} updated", { count: updated.length }),
    suppressed.length && t("{count} previously ignored", { count: suppressed.length }),
  ].filter(Boolean);
  return <div className="rv-row rv-outcome">
    {!!counts.length && <strong>{counts.join(" · ")}</strong>}
    <button type="button" className="button primary" onClick={() => jump("suggestions", { ids, source: label })}>
      {t("View suggestions ({count})", { count: ids.length })}
    </button>
  </div>;
}

function analysisFailure(row, t) {
  if (!row.distill_job_id || /backup restored/i.test(row.error)) return {};
  if (row.job_status === "timeout") return {
    label: t("Analysis timed out"),
    hint: t("Choose fewer folders or increase the time limit in Model options."),
  };
  if (row.job_status === "cancelled") return {
    cancelled: true,
    label: t("Analysis cancelled"),
    hint: t("You can use the saved summary again."),
  };
  if (row.job_status === "orphaned") return {
    label: t("Result unknown"),
    hint: t("Relay could not confirm the result. Check the AI task before trying again."),
  };
  if (row.job_status === "failed") return {
    hint: t("Check the task output before retrying."),
  };
  if (row.error?.startsWith("proposal references unauthorized target_root")) return {
    hint: t("AI suggested a change in a folder you did not select. No suggestions from this analysis were saved."),
  };
  return {};
}

export function AnalysisCard({ row, expanded = false, summaryFirst = false, previous = false }) {
  const { t, date } = useLocale();
  const { show, openJob, openPage, jump } = useDesk();
  const pending = row.automatic_pending;
  const reasons = analysisReasons(row.trigger_reasons, t);
  const running = row.status === "distilling";
  const finished = row.status === "distilled";
  const failed = row.status === "distill_failed";
  const skipped = row.status?.startsWith("skipped_");
  const failure = failed ? analysisFailure(row, t) : {};
  const needsHelp = failed && !failure.cancelled;
  const failedInput = failed && !row.distill_job_id && inputFailure(row.error);
  const prior = (row.attempts || []).filter(a => a.job_id !== row.distill_job_id);
  const source = row.session_name || row.cwd || date(row.created_at);
  const modelName = [toolName(row.distill_tool, t), row.distill_model].filter(Boolean).join(" · ");
  const local = row.status === "created" && !pending;
  const task = row.distill_job_id && <div className="rv-row rv-muted">
    <span>{modelName}</span>
    {!needsHelp && <button className="rv-link" type="button" onClick={() => openJob(row.distill_job_id)}>{t("View AI task")}</button>}
  </div>;
  return <article className={"rv-stack rv-record" + (expanded ? " expanded" : "")}>
    <div className="rv-between">
      <SessionIdentity row={row} compact />
      <div className="rv-row">
        {row.rule_name && <Badge>{t("Rule · {name}", { name: row.rule_name })}</Badge>}
        {(!expanded || !local) && <Badge tone={needsHelp ? "negative" : finished ? "positive" : running || pending ? "accent" : skipped ? "warning" : ""}>
          {pending ? t("Waiting for automatic AI analysis") : failure.label || digestStatusLabel(row.status, t)}
        </Badge>}
      </div>
    </div>
    {reasons.length > 0 && <div className="rv-row rv-muted">
      <strong>{t("Why this rule ran")}</strong>
      {reasons.map(reason => <span key={reason}>{reason}</span>)}
    </div>}
    {previous && <p className="rv-note">{t("No new activity. Showing your latest summary.")}</p>}
    {running && <Loading>{row.job_status === "queued" ? t("Waiting for an AI task slot. You can leave and return later.")
      : t("AI is checking the summary and documents. Results will appear here automatically.")}</Loading>}
    {pending && <div className="rv-note">
      <p>{t("This rule may use quota as soon as an AI task slot is available.")}</p>
      <div className="rv-row">
        <span>{modelName}</span>
        <button type="button" className="rv-link" onClick={() => jump("automation")}>{t("Review rules")}</button>
      </div>
    </div>}
    {!finished && task}
    {finished && !summaryFirst && <Outcome outcome={row.outcome || {}} label={source} expanded={expanded} />}
    {failure.cancelled && <p role="status" className="rv-note">{failure.hint}</p>}
    {needsHelp && <Problem error={row.error || "No analysis output"} action title={failedInput && t("Nothing was sent to AI.")} hint={failedInput ? <>
      <Path path={failedInput} />
      <p>{t("Check the path and read permissions, or update the rule.")}</p>
    </> : failure.hint}>
      {row.distill_job_id && <button type="button" className="button" onClick={() => openJob(row.distill_job_id)}>{t("View AI task")}</button>}
      {failedInput && <button type="button" className="rv-link" onClick={() => jump("automation")}>{t("Review rules")}</button>}
      {!failedInput && (!row.distill_job_id || row.job_status === "failed") &&
        <button type="button" className="rv-link" onClick={() => openPage("ai")}>{t("AI task delegation")}</button>}
    </Problem>}
    {skipped && <p className="rv-note warn">{t("Your summary is saved. Wait for quota to recover or review a manual analysis when ready.")}
      {" "}<button className="rv-link" type="button" onClick={() => openPage("quota")}>{t("Quota")}</button>
    </p>}
    {expanded && (local || summaryFirst) && <div className="rv-row rv-safety">
      <Icon name="shield" size={18} />
      <span>{t("Saved locally")}</span>
      {local && <span>{t("No AI quota used")}</span>}
      {local && <span>{t("No file edits")}</span>}
    </div>}
    {expanded && (!summaryFirst && (finished || running) ? <details>
      <summary>{t("View local summary")}</summary>
      <Summary row={row} />
    </details> : <Summary row={row} />)}
    {finished && summaryFirst && <Outcome outcome={row.outcome || {}} label={source} expanded={expanded} />}
    {expanded && finished && task}
    {expanded && !!row.analysis_targets?.length && <details><summary>{t("Folders used for analysis")}</summary>
      {row.analysis_targets.map(tg => <p key={tg.id}><Path path={tg.root_path} /></p>)}
    </details>}
    {expanded && prior.length > 0 && <details><summary>{t("Earlier AI runs ({count})", { count: prior.length })}</summary>
      {prior.map(item => <div key={item.job_id} className="rv-excerpt">
        <button type="button" className="rv-link" onClick={() => openJob(item.job_id)}>
          {date(item.created_at)} · {toolName(item.tool, t)} · {item.model}
        </button>
        {item.outcome && <Outcome outcome={item.outcome} label={source} />}
        {item.job_status === "cancelled" ? <Badge>{t("Analysis cancelled")}</Badge> : <Problem action error={item.error} />}
      </div>)}
    </details>}
    <div className="rv-row rv-record-actions">
      {!expanded && <button type="button" className="rv-link" onClick={() => show(SummaryDialog, { id: row.id })}>
        {finished || running || pending ? t("Analysis details") : t("View local summary")}
      </button>}
      {!running && !pending && (expanded || !finished) && <>
        <button type="button" className={finished ? "rv-link" : expanded ? "button primary" : "button"} onClick={() => show(AnalysisReview, { row, previous })}>
          {finished ? t("Analyze again…") : failed || skipped ? t("Review and try AI analysis…") : expanded ? t("Generate suggestions with AI…") : t("Analyze this summary…")}
        </button>
        {expanded && !finished && <span className="rv-muted">{t("Review first. May use quota.")}</span>}
      </>}
    </div>
  </article>;
}

export function SummaryDialog({ id, previous, summaryFirst = false }) {
  const { t } = useLocale();
  const { jump } = useDesk();
  const result = useData({ op: "browse", page: { section: "analyses", id }, limit: 1 });
  const row = result.data?.items[0];
  return <Dialog title={summaryFirst || row?.status === "created" && !row.automatic_pending ? t("Local summary") : t("Session summary and analysis")}>
    <QueryState query={result} />
    {row && <AnalysisCard row={row} expanded previous={previous} summaryFirst={summaryFirst} />}
    {result.data && !row && <div className="rv-note warn">
      <p>{t("The original summary is unavailable.")}</p>
      <button className="rv-link" type="button" onClick={() => jump("analyze", { allHistory: true, historyOnly: true })}>
        {t("View analysis history")}
      </button>
    </div>}
  </Dialog>;
}
