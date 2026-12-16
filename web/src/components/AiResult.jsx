import React from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { FeedbackDisclosure, FeedbackHeading } from "./FeedbackLayout.jsx";
import { Icon } from "./Icons.jsx";

export function AiResult({ job }) {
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
  }[target.mode ?? task.mode];
  const summary = result?.summary_truncated ? result.summary + "…" : result?.summary;
  const preview = Array.from((summary ?? "").split("\n").slice(0, 4).join("\n")).slice(0, 240).join("");
  const longSummary = summary && summary !== preview;
  const revision = result?.base_commit === result?.head
    ? result?.head : [result?.base_commit, result?.head].filter(Boolean).join(" → ");
  const fields = [
    [t("Task preference"), task.preference],
    [matched ? t("Requested and reported model") : t("Requested model"), task.target?.model],
    [t("Configured model"), result?.configured_model],
    [t("Reported model"), matched ? null : result?.reported_model ?? "—"],
    [t("Origin session"), job.session],
    [t("Previous job"), task.previous_job],
    [t("Target session"), result?.session_id],
    [t("Project directory"), target.worktree ?? job.cwd],
    [t("Git revision"), revision],
    [t("Token usage"), Object.entries(result?.usage ?? {}).map(([k,v]) => k+" "+v).join(" · ")],
    [t("Cost (USD)"), result?.cost_usd],
  ];
  return <section className="feedback-card ai-result" aria-label={t("Delegation details")}>
    <FeedbackHeading icon="chat" title={result ? t("Delegation result") : t("AI delegation")} status={mode} />
    <div className="feedback-body">
      {result?.error && <p className="feedback-problem">{t("CLI error")} · {result.error}</p>}
      {result?.audit_error && <p className="feedback-problem">{t("Workspace audit")} · {result.audit_error}</p>}
      {summary && <p className="ai-summary">{preview}{longSummary && "…"}</p>}
      <dl className="feedback-facts">
        <div><dt>{t("Selected model")}</dt><dd>{model}</dd></div>
      </dl>
      {result?.changed_count === 0 && <p className="feedback-signal">
        <Icon name="check" size={14} />{t("No file changes")}
      </p>}
    </div>
    <div className="feedback-disclosures">
      {longSummary && <FeedbackDisclosure title={t("Result summary")}><p className="ai-summary">{summary}</p></FeedbackDisclosure>}
      {result?.changed_count > 0 && <FeedbackDisclosure title={t("Changed files")} count={result.changed_count}>
        {paths.map((path, i) => <code key={i}>{path}</code>)}
        {remaining > 0 && <p className="feedback-muted">{t("{count} more files. Review the Git diff.", { count: remaining })}</p>}
      </FeedbackDisclosure>}
      <FeedbackDisclosure title={t("Delegation details")}>
        <dl className="ai-evidence">
          {fields.filter(([,value]) => value != null && value !== "").map(([label,value]) =>
            <React.Fragment key={label}><dt>{label}</dt><dd>{value}</dd></React.Fragment>)}
        </dl>
      </FeedbackDisclosure>
    </div>
  </section>;
}
