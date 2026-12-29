import React, { useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { analysisReasons, digestStatusLabel, proposalStatusLabel } from "../../insights.js";
import { toolName } from "../../ai.js";
import { Badge, Dialog, FolderPath, JumpLink, Loading, Path, Problem, QueryState, Time, useAction, useData, useDesk } from "./Shared.jsx";
import { DirectoryChoices } from "./Directories.jsx";
import { ModelPicker, useModel } from "./Model.jsx";

export function SessionIdentity({ row, compact = false }) {
  const { t } = useLocale();
  return <div className="rv-identity">
    <div className="rv-row">
      <h3>{(row.session_name || row.name)?.trim() || t("Untitled session")}</h3>
      <Time value={row.created_at || row.updated_at} />
    </div>
    {row.cwd ? (compact ? <FolderPath path={row.cwd} /> : <Path path={row.cwd} />) : <span className="rv-warning">{t("No project folder reported")}</span>}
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
  return <div className="rv-stack tight">
    <p>{m.since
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

function Materials({ preview, heading }) {
  const { t } = useLocale();
  return <div className="rv-inset rv-stack tight">
    <h3 ref={heading} tabIndex={-1}>{t("What the tool will receive")}</h3>
    <p>{t("Session excerpts, commands, file activity, tool counts, folder and session identifiers, and recent Relay task details from the session folder and its subfolders.")}</p>
    <details><summary>{t("Inspect the local summary")}</summary><Summary row={preview.summary} /></details>
    <details>
      <summary>{t("Document copies ({count})", { count: preview.documents.length })}</summary>
      {preview.documents.map(doc => <details className="rv-document" key={doc.snapshot_file}>
        <summary>{preview.targets.find(row => row.id === doc.target_id)?.name} / {doc.path}
          {doc.truncated && " · " + t("Excerpt only")}
        </summary>
        <pre>{doc.text}</pre>
      </details>)}
      {!preview.documents.length && <p>{t("No matching documents. AI may still suggest creating a file.")}</p>}
    </details>
    {(preview.omitted > 0 || preview.documents.some(d => d.truncated)) && <p className="rv-warning">
      {t("Some files were skipped or shortened. Only the copies shown here are included.")}
    </p>}
    {!!preview.existing.length && <details>
      <summary>{t("Earlier suggestions and reasons for ignoring them ({count})", { count: preview.existing.length })}</summary>
      {preview.existing.map(item => <div className="rv-excerpt" key={item.id}>
        <strong>{item.title}</strong> · {proposalStatusLabel(item.status, t)}
        <p>{item.reject_reason}</p>
      </div>)}
    </details>}
    <details>
      <summary>{t("Exact folder and suggestion lists")}</summary>
      <pre>{JSON.stringify({ digest_id: preview.summary.digest_id, targets: preview.targets, existing: preview.existing }, null, 2)}</pre>
    </details>
  </div>;
}

// Launch errors and saved rule failures use the existing plain-text error
// field. This label is only appropriate before an AI job has been admitted.
function inputFailure(message) {
  const prefix = "cannot read file or directory ";
  if (!message?.startsWith(prefix)) return null;
  return message.slice(prefix.length).replace(/: [^:\n]* \(os error \d+\)$/, "").split(": cannot access target root ")[0];
}

export function AnalysisReview({ row, previous = false, onStart }) {
  const { t, locale } = useLocale();
  const { dismiss, show, openPage, refresh } = useDesk();
  const materials = useRef(null);
  const blockedInput = useRef(null);
  const [ids, setIds] = useState(undefined);
  const [seconds, setSeconds] = useState("300");
  const query = useData({ op: "preview_analysis", digest_id: row.id, target_ids: ids }, { live: false });
  const action = useAction();
  const model = useModel();
  const blocked = query.data?.blocking_error;
  const preview = query.data?.review ? query.data : null;
  const selected = ids ?? query.data?.targets.map(item => item.id) ?? [];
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
    }, () => {
      if (onStart) { dismiss(); onStart(row.id); }
      else checkAnalysis();
    });
  }
  return <Dialog title={t("Review before AI analysis")} busy={action.busy}
    footer={<>
      <div className="rv-confirm-meta">
        {blocked || query.error ? <>
          <span className="rv-warning">{t("Preview unavailable. Nothing has been sent.")}</span>
          {blocked && <JumpLink target={blockedInput}>{t("Show the file or folder")}</JumpLink>}
        </>
          : model.ready && selected.length > 0 ? <>
          <strong>{toolName(model.target.tool, t)} · {model.target.model}</strong>
          <span>{t("Folders {folders} · File copies {files} · May use quota", { folders: selected.length, files: preview?.documents.length ?? "…" })}</span>
          {preview && <JumpLink target={materials}>{t("Inspect what will be sent")}</JumpLink>}
        </> : <span>{query.loading || model.loading ? t("Preparing…") : !selected.length
          ? t("Choose a folder first") : t("Choose an available tool and model.")}</span>}
      </div>
      <button type="button" className="button primary" disabled={!ready} onClick={submit}>
      {action.busy ? t("Submitting…") : t("Send to AI for suggestions")}
    </button></>}>
    <SessionIdentity row={row} />
    {previous && <p className="rv-note">{t("No new activity. You are reviewing the previous summary.")}</p>}
    {row.distill_job_id && <p className="rv-note warn">{t("This summary was submitted before. Running it again may use more quota.")}</p>}
    <p className="rv-note">{t("Your AI provider may receive session excerpts, task details, document copies and earlier suggestions. Check for private information first. Analysis can use quota and will not edit project files.")}</p>
    <fieldset disabled={action.busy} className="rv-stack">
      <ModelPicker model={model} />
      <div className="rv-stack tight">
        <h3 tabIndex={-1} ref={blockedInput}>{t("Folders AI can suggest edits for")}</h3>
        {preview && !selected.length && <div className="rv-note warn">{t("Choose at least one folder. If the project was not detected, use Manage folders to add or enable it.")}</div>}
        <Problem error={blocked} retry={query.retry} hint={<>
          {t("Cannot read this file or folder. Check its location and permissions, then retry or choose another folder.")}
          <br /><Path path={query.data?.blocked_path} />
        </>} />
        <DirectoryChoices values={selected} items={query.data?.targets} expanded={!selected.length && !!preview}
          onChange={value => { setIds(value); action.clear(); }} onRefresh={query.retry} />
      </div>
      <QueryState query={query}>{t("Preparing a local preview. Nothing has been sent.")}</QueryState>
      {preview && <Materials preview={preview} heading={materials} />}
      <details>
        <summary>{t("Time limit")}</summary>
        <label>{t("Maximum run time in seconds (30–1,800)")}
          <input type="number" min={30} max={1800} required value={seconds} onChange={e => setSeconds(e.target.value)} />
        </label>
        {!validTime && <p className="rv-warning">{t("Enter a whole number in the range shown.")}</p>}
      </details>
    </fieldset>
    <Problem error={action.error} action hint={failedInput && <>
      {t("Cannot read the selected material. Nothing was sent. Check the path and permissions, then choose Refresh preview.")}
      <br /><Path path={failedInput} />
    </>}>
      {unknown ? <button className="button primary" type="button" onClick={checkAnalysis}>{t("Check this analysis")}</button>
        : <button className="button" type="button" onClick={() => { action.clear(); query.retry(); refresh(); }}>{t("Refresh preview")}</button>}
      {!unknown && !failedInput && /model|tool|installation|instance|login|provider/i.test(action.error?.message) && <button className="button" type="button" onClick={() => openPage("ai")}>{t("AI task delegation")}</button>}
    </Problem>
  </Dialog>;
}

function Outcome({ outcome = {}, label }) {
  const { t } = useLocale();
  const { jump } = useDesk();
  const { linked, created = [], updated = [], suppressed = [] } = outcome;
  const ids = Array.from(new Set(linked || [...created, ...updated, ...suppressed]));
  if (!ids.length) return <p className="rv-note">{linked
    ? t("This older record has no linked suggestions. Search by topic in Review suggestions.")
    : t("AI found no new changes to recommend. Try a session with repeated corrections or failed commands.")}</p>;
  return <div className="rv-row">
    {!linked && <span>{t("{created} new · {updated} updated · {suppressed} previously ignored",
      { created: created.length, updated: updated.length, suppressed: suppressed.length })}</span>}
    <button type="button" className="button primary" onClick={() => jump("suggestions", { ids, source: label })}>
      {t("View suggestions ({count})", { count: ids.length })}
    </button>
  </div>;
}

export function AnalysisCard({ row, expanded = false, onStart, previous = false }) {
  const { t, date } = useLocale();
  const { show, openJob, openPage, jump } = useDesk();
  const pending = row.automatic_pending;
  const reasons = analysisReasons(row.trigger_reasons, t);
  const running = row.status === "distilling";
  const finished = row.status === "distilled";
  const failed = row.status === "distill_failed";
  const skipped = row.status?.startsWith("skipped_");
  const failedInput = failed && !row.distill_job_id && inputFailure(row.error);
  const prior = (row.attempts || []).filter(a => a.job_id !== row.distill_job_id);
  const source = row.session_name || row.cwd || date(row.created_at);
  return <article className={"rv-stack rv-record" + (expanded ? " expanded" : "")}>
    <div className="rv-between">
      <SessionIdentity row={row} />
      <div className="rv-row">
        {row.rule_name && <Badge>{t("Rule · {name}", { name: row.rule_name })}</Badge>}
        <Badge tone={failed ? "negative" : finished ? "positive" : running || pending ? "accent" : skipped ? "warning" : ""}>
          {pending ? t("Waiting for automatic AI analysis") : digestStatusLabel(row.status, t)}
        </Badge>
      </div>
    </div>
    {reasons.length > 0 && <div className="rv-stack tight">
      <strong>{t("Why this rule ran")}</strong>
      {reasons.map(reason => <p className="rv-muted" key={reason}>{reason}</p>)}
    </div>}
    {previous && <p className="rv-note">{t("No new activity. Showing your latest summary.")}</p>}
    {running && <Loading>{row.job_status === "queued" ? t("Waiting for an AI task slot. You can leave and return later.")
      : t("AI is checking the summary and documents. Results will appear here automatically.")}</Loading>}
    {pending && <div className="rv-note">
      <p>{t("The local summary is saved. This rule may use quota for AI suggestions when a slot is available. Turn it off to prevent new requests.")}</p>
      <div className="rv-row">
        <span>{[toolName(row.distill_tool, t), row.distill_model].filter(Boolean).join(" · ")}</span>
        <button type="button" className="rv-link" onClick={() => jump("automation")}>{t("Review rules")}</button>
      </div>
    </div>}
    {row.distill_job_id && <div className="rv-row rv-muted">
      <span>{[toolName(row.distill_tool, t), row.distill_model].filter(Boolean).join(" · ")}</span>
      <button className="rv-link" type="button" onClick={() => openJob(row.distill_job_id)}>{t("View AI task")}</button>
    </div>}
    {finished && <Outcome outcome={row.outcome || {}} label={source} />}
    {failed && <Problem error={row.error || "No analysis output"} action hint={failedInput && <>
      {t("Summary saved. Nothing was sent to AI. Check the path and read permissions before trying again, or update the rule.")}
      <br /><Path path={failedInput} />
    </>}>
      {failedInput ? <button type="button" className="rv-link" onClick={() => jump("automation")}>{t("Review rules")}</button>
        : <button type="button" className="rv-link" onClick={() => openPage("ai")}>{t("AI task delegation")}</button>}
    </Problem>}
    {skipped && <p className="rv-note warn">{t("Your summary is saved. Wait for quota to recover or review a manual analysis when ready.")}
      {" "}<button className="rv-link" type="button" onClick={() => openPage("quota")}>{t("Quota")}</button>
    </p>}
    {!pending && !row.distill_job_id && !skipped && !failed && <p className="rv-muted">
      {t("Saved locally. No AI used and no project files changed.")}
    </p>}
    {expanded ? <Summary row={row} /> : <details>
      <summary>{t("View local summary")}</summary><Summary row={row} />
    </details>}
    {!!row.analysis_targets?.length && <details><summary>{t("Folders used for analysis")}</summary>
      {row.analysis_targets.map(tg => <p key={tg.id}><Path path={tg.root_path} /></p>)}
    </details>}
    {prior.length > 0 && <details><summary>{t("Earlier AI runs ({count})", { count: prior.length })}</summary>
      {prior.map(item => <div key={item.job_id} className="rv-excerpt">
        <button type="button" className="rv-link" onClick={() => openJob(item.job_id)}>
          {date(item.created_at)} · {toolName(item.tool, t)} · {item.model}
        </button>
        {item.outcome && <Outcome outcome={item.outcome} label={source} />}
        <Problem action error={item.error} />
      </div>)}
    </details>}
    {!running && !pending && <div className="rv-row">
      <button type="button" className={finished ? "rv-link" : "button"} onClick={() => show(AnalysisReview, { row, previous, onStart })}>
        {finished ? t("Analyze again…") : failed || skipped ? t("Review and try AI analysis…") : expanded ? t("Generate suggestions with AI…") : t("Analyze this summary…")}
      </button>
      {!finished && <span className="rv-muted">{t("Review first. May use quota.")}</span>}
    </div>}
  </article>;
}

export function SummaryDialog({ id, previous, onStart }) {
  const { t } = useLocale();
  const result = useData({ op: "browse", page: { section: "analyses", id }, limit: 1 });
  const row = result.data?.items[0];
  return <Dialog title={t("Session summary and analysis")}>
    <QueryState query={result} />
    {row && <AnalysisCard row={row} expanded previous={previous} onStart={onStart} />}
    {result.data && !row && <p className="rv-note warn">{t("The original summary is unavailable. Check analysis history for this project.")}</p>}
  </Dialog>;
}
