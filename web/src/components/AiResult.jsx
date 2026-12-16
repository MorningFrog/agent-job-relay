import React, { useEffect, useState } from "react";
import { postJson } from "../transport.js";
import { permissionName } from "../ai.js";
import { terminal } from "../view.js";
import { useLocale } from "../LocaleProvider.jsx";
import { FeedbackDisclosure, FeedbackHeading } from "./FeedbackLayout.jsx";
import { Icon } from "./Icons.jsx";

function TextBlock({ text }) {
  const { t } = useLocale();
  const [copy, setCopy] = useState(null);
  async function copyText() {
    try { await navigator.clipboard.writeText(text); setCopy(true); }
    catch { setCopy(false); }
  }
  return <div className="ai-text">
    <button type="button" className="text-action" onClick={copyText}>{copy ? t("Copied") : t("Copy text")}</button>
    {copy === false && <span role="status">{t("Select the text to copy it manually.")}</span>}
    <pre tabIndex={0}>{text}</pre>
  </div>;
}

function Answer({ job, token }) {
  const { t, formatError } = useLocale();
  const [open, setOpen] = useState(false);
  const [data, setData] = useState(null);
  const { result } = job.ai;
  const shortAnswer = !result?.summary_truncated && result?.summary;
  const { job_id, run_id } = job;
  useEffect(() => {
    if (!open || shortAnswer || data) return;
    const ctrl = new AbortController();
    postJson("/api/ai", { op: "transcript", job_id, run_id }, token, fetch, ctrl.signal).then(value => {
      if (!ctrl.signal.aborted && value.job_id === job_id && value.run_id === run_id) setData(value);
    }).catch(error => { if (!ctrl.signal.aborted) setData({ failure: error }); });
    return () => ctrl.abort();
  }, [open, data, shortAnswer, job_id, run_id, token]);
  const answer = shortAnswer || data?.response;
  return <FeedbackDisclosure title={t("Final answer")} onToggle={e => setOpen(e.currentTarget.open)}>
    {data?.failure ? <p className="feedback-problem">{formatError(data.failure)} <button type="button"
      className="text-action" onClick={() => setData(null)}>{t("Retry")}</button></p>
      : answer ? <TextBlock text={answer} />
      : data ? <p className="feedback-problem">{t("No final answer available.")} {data.denied_actions?.join(", ")} {data.error}</p>
      : <p role="status">{t("Loading…")}</p>}
  </FeedbackDisclosure>;
}

export function AiResult({ job, onOpenAi, token }) {
  const { t } = useLocale();
  const { target, result } = job.ai;
  const task = job.command.task;
  const model = [target.binary.tool, target.model, target.effort].filter(Boolean).join(" · ");
  const matched = task.target?.model && task.target.model === result?.reported_model;
  const paths = result?.changed_files ?? [];
  const remaining = result?.changed_count - paths.length;
  const mode = {
    "read-only": t("Read only"),
    "workspace-edit": t("Edit current workspace"),
    isolated: t("Separate Git worktree"),
    "isolated-read-only": t("Read-only worktree"),
  }[target.mode ?? task.mode];
  const permission = target.permission ?? (target.mode === "read-only" ? "read-only" : "edit");
  const summary = result?.summary_truncated ? result.summary + "…" : result?.summary;
  const preview = Array.from((summary ?? "").split("\n").slice(0, 4).join("\n")).slice(0, 240).join("");
  const longSummary = summary && summary !== preview;
  const revision = result?.base_commit === result?.head
    ? result?.head : [result?.base_commit, result?.head].filter(Boolean).join(" → ");
  const fields = [
    [t("Reported permission"), result?.permission_mode, true],
    [t("Task preference"), task.preference, false],
    [matched ? t("Requested and reported model") : t("Requested model"), task.target?.model, true],
    [t("Configured model"), result?.configured_model, true],
    [t("Reported model"), matched ? null : result?.reported_model ?? "—", true],
    [t("Origin session"), job.session, true],
    [t("Previous job"), task.previous_job, true],
    [t("Target session"), result?.session_id, true],
    [target.worktree ? t("Worktree directory") : t("Project directory"), target.worktree ?? job.cwd, true],
    [t("Git revision"), revision, true],
    [t("Token usage"), Object.entries(result?.usage ?? {}).map(([k, v]) => `${k} ${v}`).join(" · "), false],
    [t("Cost (USD)"), result?.cost_usd, false],
  ];
  const title = result ? t("Delegation result") : t("AI task delegation");
  return <section className="feedback-card ai-result" aria-label={title}>
    <FeedbackHeading icon="chat" title={title} status={mode} />
    <div className="feedback-body">
      {result?.denied_actions?.length > 0 && <p className="feedback-problem">
        {t("Tool request denied: {tools}", { tools: result.denied_actions.join(", ") })}</p>}
      {result?.error && <p className="feedback-problem"><strong>{t("CLI error")}</strong> · {result.error}</p>}
      {result?.audit_error && <p className="feedback-problem"><strong>{t("Workspace audit")}</strong> · {result.audit_error === "read-only task modified workspace" || result.audit_error.startsWith("Workspace changed during read-only")
        ? t("Files changed during this read-only task. Check the diff to determine who made the changes.") : result.audit_error}</p>}
      {result?.audit_error && summary && <p>{t("An answer is available for review despite the failed workspace check.")}</p>}
      {summary && <p className="ai-summary">{preview}{longSummary && "…"}</p>}
      <dl className="feedback-facts">
        <div><dt>{t("Selected model")}</dt><dd>{model}</dd></div>
        <div><dt>{t("Permission")}</dt><dd>{permissionName(target.binary.tool, permission, t)}</dd></div>
      </dl>
      {result?.changed_count === 0 && <p className="feedback-signal">
        <Icon name="check" size={14} />{t("No file changes")}
      </p>}
      {onOpenAi && <div className="ai-result-actions">
        <button type="button" className="button" onClick={onOpenAi}>{t("Open AI task delegation")}<Icon name="arrow" size={13} /></button>
      </div>}
    </div>
    <div className="feedback-disclosures">
      <FeedbackDisclosure title={t("Task input")}>
        <TextBlock text={task.prompt} />
        {task.context && <><strong>{t("Context")}</strong><TextBlock text={task.context} /></>}
        {task.files?.length > 0 && <><strong>{t("Reference files")}</strong><TextBlock text={task.files.join("\n")} /></>}
        {task.write_paths?.length > 0 && <><strong>{t("Allowed files")}</strong><TextBlock text={task.write_paths.join("\n")} /></>}
        {task.base_commit && <p>{t("Base commit")} · <code>{task.base_commit}</code></p>}
        {task.git_commit && <p>{t("Local commit authorized")}</p>}
      </FeedbackDisclosure>
      {(result || terminal.has(job.status)) && <Answer job={job} token={token} />}
      {result?.changed_count > 0 && <FeedbackDisclosure title={t("Changed files")} count={result.changed_count}>
        <ul className="ai-files">
          {paths.map((path, i) => <li key={i}><code>{path}</code></li>)}
        </ul>
        {remaining > 0 && <p className="feedback-muted">{t("{count} more files. Review the Git diff.", { count: remaining })}</p>}
      </FeedbackDisclosure>}
      <FeedbackDisclosure title={t("Delegation details")}>
        <dl className="ai-evidence">
          {fields.filter(([, value]) => value != null && value !== "").map(([label, value, mono]) =>
            <React.Fragment key={label}><dt>{label}</dt><dd className={mono ? "mono" : undefined}>{value}</dd></React.Fragment>)}
        </dl>
      </FeedbackDisclosure>
    </div>
  </section>;
}
