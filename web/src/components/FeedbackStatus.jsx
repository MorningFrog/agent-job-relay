import React from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { ruleSummary } from "../view.js";
import { FeedbackDisclosure, FeedbackHeading } from "./FeedbackLayout.jsx";
import { Icon } from "./Icons.jsx";

const statuses = {
  not_configured: "No intermediate feedback configured", local_only: "Local alerts only", inbox_only: "Feedback goes to the inbox",
  configured: "Same-chat feedback configured", unbound: "No notification target bound", binding_unavailable: "Check notification binding",
  exhausted: "Feedback rules exhausted", goal_completion_only: "Merged Goal completion notification only",
  goal_feedback: "Intermediate Goal feedback configured", goal_feedback_exhausted: "Goal feedback limit reached",
  goal_wait_closed: "Automatic Goal feedback closed", terminal: "Task ended",
};
const visibility = {
  awaiting_sample: "Awaiting first sample", unavailable: "Insufficient sample data", stale: "Sample is stale",
  observed: "Output captured", quiet: "No recent output captured", external: "Using remote observation evidence", terminal: "Final evidence retained",
};
const advisories = {
  quiet_output: "Check the output destination or buffering. The task may still be running.",
  no_mid_run_notification: "This long-running task has no intermediate notifications. Keep these settings if you only need a completion notification.",
};

function idleDuration(seconds, t) {
  if (seconds < 60) return t("{seconds} s", { seconds });
  if (seconds < 3600) return t("{value} min", { value: Math.floor(seconds / 60) });
  const minutes = Math.floor(seconds / 60) % 60;
  return [t("{value} hr", { value: Math.floor(seconds / 3600) }), minutes && t("{minutes} min", { minutes })].filter(Boolean).join(" ");
}

function RuleEvidence({ rule }) {
  const { t } = useLocale();
  const application = !rule.enabled ? t("Disabled") : {
    applied: t("Applied by runner"), terminal: t("Task ended"),
  }[rule.application] || t("Waiting for runner to apply");
  return <li>
    <div className="feedback-row">
      <strong>{ruleSummary({ condition: rule.condition }, t)}</strong>
      <span className="feedback-badge">{application}</span>
    </div>
    <div className="feedback-rule-meta">
      {rule.sample_observed != null && <span>{rule.sample_observed ? t("Progress source observed") : t("No data from this source yet")}</span>}
      {rule.enabled && rule.application !== "terminal" && rule.can_trigger_again === false && <span>{t("No further triggers")}</span>}
      {rule.pending_stage != null && <span>{t("Pending stage: {pendingStage}", { pendingStage: rule.pending_stage })}</span>}
    </div>
  </li>;
}

export function FeedbackStatus({ feedback, active, external, configure }) {
  const { t, date } = useLocale();
  if (!feedback) return null;
  const rules = feedback.rules || [];
  const targets = feedback.targets || [];
  const output = feedback.visibility;
  const quiet = output?.status === "quiet";
  const advisoriesToShow = (output?.advisories || []).filter(item => item.code !== "quiet_output" || !quiet);
  const pausedStages = feedback.activity?.pending_stages;
  const hasActivity = Boolean(output || pausedStages || advisoriesToShow.length);
  const hasRules = feedback.configured_rules > 0 || feedback.notifying_rules > 0;
  return <section className="feedback-card" aria-label={t("Intermediate feedback status")}>
    <FeedbackHeading icon="pulse" title={t("Intermediate feedback")} status={t(statuses[feedback.status]) || t("Status unverified")}
      tone={["unbound", "binding_unavailable"].includes(feedback.status) ? "warning" : undefined} />
    {(hasRules || hasActivity || active) && <div className="feedback-body">
      {hasRules && <dl className="feedback-facts">
        <div><dt>{t("Enabled rules")}</dt><dd>{t("{value}", { value: feedback.configured_rules ?? 0 })}</dd></div>
        <div><dt>{t("Notifying rules")}</dt><dd>{t("{value}", { value: feedback.notifying_rules ?? 0 })}</dd></div>
      </dl>}
      {hasActivity && <div className="feedback-signals">
        {output && <div className={`feedback-signal${quiet || output.status === "stale" ? " warning" : ""}`}>
          <Icon name={quiet ? "clock" : "terminal"} size={15} />
          <div>
            <strong>{quiet && output.output_idle_seconds != null
              ? t("No output captured for {outputIdleSeconds}", { outputIdleSeconds: idleDuration(output.output_idle_seconds, t) })
              : t(visibility[output.status]) || t("Output status unverified")}</strong>
            {quiet && <p>{t(advisories.quiet_output)}</p>}
          </div>
        </div>}
        {pausedStages > 0 && <div className="feedback-signal"><Icon name="clock" size={15} />
          <strong>{t("Stage reports to merge after cooldown: {pausedStages}", { pausedStages })}</strong>
        </div>}
        {advisoriesToShow.map(item => <p key={item.code} className="feedback-muted">{t(advisories[item.code]) || item.message}</p>)}
      </div>}
      {active && <div className="feedback-actions">
        {!external && <button className="button" onClick={() => configure("stage")}><Icon name="plus" size={14} />{t("Set up stage feedback")}</button>}
        {external === "remote" && <button className="button" onClick={() => configure("remote")}><Icon name="plus" size={14} />{t("Set up remote alert feedback")}</button>}
        <button className="button" onClick={() => configure("elapsed")}><Icon name="clock" size={14} />{t("Set up an elapsed-time checkpoint")}</button>
        <button className="button feedback-manage" onClick={() => configure("manage")}>{t("Manage rules")}<Icon name="arrow" size={13} /></button>
      </div>}
    </div>}
    {(rules.length > 0 || targets.length > 0 || feedback.reason || output?.sampled_at != null) &&
      <div className="feedback-disclosures">
        {rules.length > 0 && <FeedbackDisclosure title={t("Rule application and data sources")} count={rules.length}>
          <ul className="feedback-records">{rules.map(rule => <RuleEvidence key={rule.rule_id} rule={rule} />)}</ul>
        </FeedbackDisclosure>}
        {(targets.length > 0 || feedback.reason || output?.sampled_at != null) && <FeedbackDisclosure title={t("Notification targets and feedback diagnostics")}>
          {targets.length > 0 && <ul className="feedback-records">{targets.map(target => <li key={target.target_id}>
            <p>{target.status === "configured" ? target.can_resume ? t("Same-chat continuation registered") : t("Inbox only") :
              target.status === "lease_expired" ? t("Lease expired. Renewal must be verified at delivery.") : t("Binding expired")}</p>
          </li>)}</ul>}
          {output?.sampled_at != null && <p>{t("Sampled at {sampledAt}", { sampledAt: date(output.sampled_at) })}{output.output_idle_seconds != null && t(" · At sampling, no output for {outputIdleSeconds}", { outputIdleSeconds: idleDuration(output.output_idle_seconds, t) })}</p>}
          {feedback.reason && <p>{feedback.reason}</p>}
        </FeedbackDisclosure>}
      </div>}
  </section>;
}
