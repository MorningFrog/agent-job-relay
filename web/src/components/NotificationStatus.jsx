import React, { useEffect, useRef, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { api } from "../transport.js";
import { FeedbackDisclosure, FeedbackHeading } from "./FeedbackLayout.jsx";
import { Icon } from "./Icons.jsx";

const labels = {
  none: "No notifications", pending: "Pending delivery", leased: "Delivering",
  retry_wait: "Waiting to retry", dead_letter: "Notification needs attention", accepted_by_host: "Accepted by host",
  notification_recorded: "Written to inbox", inbox_only: "Inbox only", cancelled: "Notification closed",
};
const goalStates = {
  prepared: "Awaiting submission", sealed: "Awaiting pause", pausing: "Handoff in progress", waiting: "Waiting for task results",
  resuming: "Restoring", resumed: "Resumed", attention: "Needs attention", cancelled: "Closed", suppressed: "Stopped",
};
const nextSteps = {
  submit: "Continue submission from the originating chat",
  reconnect_request: "Continue the existing request from the originating chat",
  native_pause: "Wait for the originating chat to complete the pause handoff",
  confirm_pause: "The original Goal is paused. Check the existing pause receipt.",
  wait: "Wait for background task results",
  report_then_pause: "Pause again after the originating chat reports intermediate results",
  await_notification: "The Goal was restored. Wait for final notification confirmation.",
  inspect_results: "View task results",
  host_control: "Check the Goal and handle recovery in the originating chat",
  recover_binding: "Preview notification binding recovery from the originating chat",
  inspect_expired: "View attempt history for the expired notification",
  inspect_failure: "Check why delivery failed",
  wait_delivery: "Wait for automatic delivery",
  inspect_inbox: "Check the original session's inbox",
};
const attentionActions = new Set([
  "native_pause", "confirm_pause", "report_then_pause", "host_control",
  "recover_binding", "inspect_expired", "inspect_failure",
]);
const ATTEMPT_LIMIT = 20;

export function recoveryCommand(command, shell) {
  if (!command?.program || !Array.isArray(command.args)) return "";
  const quote = shell === "powershell" ? value => `'${String(value).replaceAll("'", "''")}'`
    : value => `'${String(value).replaceAll("'", "'\\''")}'`;
  return `${shell === "powershell" ? "& " : ""}${[command.program, ...command.args].map(quote).join(" ")}`;
}

function GoalDiagnostics({ goal }) {
  const { t, date } = useLocale();
  const { diagnostics, feedback } = goal;
  return <FeedbackDisclosure title={t("Goal control and notification linkage")}>
    <dl className="feedback-facts">
      <div><dt>{t("Status")}</dt><dd>{t(goalStates[goal.status]) || goal.status}</dd></div>
      {goal.revision != null && <div><dt>{t("Version")}</dt><dd>{goal.revision}</dd></div>}
      {diagnostics?.feedback_cycles_remaining != null &&
        <div><dt>{t("Feedback cycles remaining")}</dt><dd>{diagnostics.feedback_cycles_remaining}</dd></div>}
    </dl>
    {goal.detail && <p>{goal.detail}</p>}
    {diagnostics && <>
      <p>{diagnostics.phase === "feedback" ? t("This intermediate update") : t("Final result notification")}
        {feedback?.context?.coalesced_count > 0 && t(" · Earlier updates merged: {coalescedCount}", { coalescedCount: feedback.context.coalesced_count })}</p>
      {diagnostics.delivery?.delivery_id && <p>{t("{value} · Attempts: {attempts}", { value: t(labels[diagnostics.delivery.status]) || diagnostics.delivery.status, attempts: diagnostics.delivery.attempts })}</p>}
      {diagnostics.delivery?.error && <p>{diagnostics.delivery.error}</p>}
      {diagnostics.last_attempt?.error && diagnostics.last_attempt.error !== diagnostics.delivery?.error &&
        <p>{t("Last attempt: {error}", { error: diagnostics.last_attempt.error })}</p>}
      {diagnostics.delivery?.delivery_id && <p className="mono">{t("Delivery {deliveryId} · Task {jobId} · Run {runId}", { deliveryId: diagnostics.delivery.delivery_id, jobId: diagnostics.delivery.job_id, runId: diagnostics.delivery.run_id })}</p>}
      {diagnostics.last_control && <p>{t("Last control record: {at} · {detail}", { at: date(diagnostics.last_control.at), detail: diagnostics.last_control.detail })}</p>}
    </>}
    {goal.goal_wait_id && <p className="mono">{t("Wait group {goalWaitId} · Request {value}", { goalWaitId: goal.goal_wait_id, value: goal.request_id || "—" })}</p>}
  </FeedbackDisclosure>;
}

function RecoveryDetails({ recovery, plan, action }) {
  const { t } = useLocale();
  if (action === "recover_binding") return <FeedbackDisclosure title={t("Recover notification binding")}>
    <p>{t("Preview recovery in the chat that started the task. Review deliveries and expiration before applying. Accepted and expired notifications are excluded from automatic redelivery.")}</p>
    {recovery?.commands_available === false && <p>{t("The original runtime path is unavailable. Use the current verified launcher from the originating chat with this task's state directory.")}</p>}
    {recovery?.desktop_preview?.program ? <>
      <p>{t("ChatGPT Desktop · Preview in the originating chat's terminal")}</p>
      <pre className="log">{recoveryCommand(recovery.desktop_preview, recovery.shell)}</pre>
      <p>{t("Review, then apply in the same terminal")}</p>
      <pre className="log">{recoveryCommand(recovery.desktop_apply, recovery.shell)}</pre>
    </> : <p>{t("In ChatGPT Desktop, use the recorded launcher and state directory to run") + " "}<code>connect --recover</code>{t(", then review the preview and run") + " "}<code>connect --recover --apply</code>{t(".")}</p>}
    <p>{t("In OpenCode, use") + " "}<code>relay_recover</code>{" " + t("to preview and explicitly apply.")}</p>
  </FeedbackDisclosure>;
  if (!attentionActions.has(action)) return null;
  return <FeedbackDisclosure title={t("Recovery instructions")}>
    {plan?.expected_revision != null && <p>{t("Applicable Goal revision: {expectedRevision}", { expectedRevision: plan.expected_revision })}</p>}
    {["native_pause", "confirm_pause", "report_then_pause", "host_control"].includes(action) &&
      <p>{t("Check the native pause or restore result in the originating chat. If the outcome is uncertain, verify it with the host.")}</p>}
    {action === "inspect_expired" && <p>{t("Expired notifications are excluded from automatic redelivery. An explicit retry changes their expiration.")}</p>}
    {action === "inspect_failure" && <p>{t("Check the failure and host configuration before retrying explicitly.")}</p>}
    {plan?.reason && <p>{plan.reason}</p>}
  </FeedbackDisclosure>;
}

function DeliveryHistory({ detail, token, problem, counts, status }) {
  const { t, date, formatError } = useLocale();
  const [history, setHistory] = useState(null);
  const [request, setRequest] = useState(null);
  const [error, setError] = useState("");
  const generation = useRef(0);
  useEffect(() => () => { generation.current++; }, []);
  const deliveries = detail.deliveries?.deliveries || [];
  const hasProblem = problem?.delivery_id;
  const rows = hasProblem && !deliveries.some(d => d.id === problem.delivery_id)
    ? [{ id: problem.delivery_id, status: problem.status }, ...deliveries] : deliveries;
  async function attempts(id, after = 0) {
    const current = ++generation.current;
    setRequest(id);
    setError("");
    try {
      const page = await api({ op: "delivery_attempts", delivery_id: id, after, limit: ATTEMPT_LIMIT }, token);
      if (generation.current === current) setHistory(previous => ({
        id,
        cursor: page.next_cursor,
        more: page.attempts.length === ATTEMPT_LIMIT && page.next_cursor > after,
        attempts: after && previous?.id === id ? [...previous.attempts, ...page.attempts] : page.attempts,
      }));
    } catch (e) {
      if (generation.current === current) setError(e);
    } finally {
      if (generation.current === current) setRequest(null);
    }
  }

  function toggleAttempts(id) {
    if (history?.id !== id) {
      attempts(id);
      return;
    }
    setHistory(null);
    setError("");
  }

  const total = counts.reduce((sum, [, count]) => sum + count, 0);
  const showBreakdown = counts.length > 1 || (counts.length === 1 && labels[counts[0][0]] !== labels[status]);
  return <FeedbackDisclosure title={t("Delivery records and attempt history")} count={total || undefined}>
    {showBreakdown && <ul className="feedback-delivery-counts">
      {counts.map(([status, count]) => <li key={status}>{t(labels[status]) || status} {count}</li>)}
    </ul>}
    {hasProblem && <div className="feedback-problem">
      <strong>{t("Most recent unresolved notification")}</strong>
      {problem.failure_kind === "rebind_required" && <p>{t("Rebind from the originating chat.")}</p>}
      {problem.error && <p>{problem.error}</p>}
      {problem.expires_at != null && <p className="feedback-muted">{t("Expires at {expiresAt}", { expiresAt: date(problem.expires_at) })}</p>}
      {problem.next_attempt_at != null && <p className="feedback-muted">{t("Next attempt at {nextAttemptAt}", { nextAttemptAt: date(problem.next_attempt_at) })}</p>}
    </div>}
    {rows.length === 0 ? <p className="feedback-muted">{t("No delivery records")}</p> :
      <ul className="feedback-records">{rows.map(d => <li key={d.id}>
        <div className="feedback-row">
          <div><strong>{t(labels[d.status]) || d.status || t("Unresolved")}</strong><code>{d.id}</code></div>
          <button className="button" type="button" aria-expanded={history?.id === d.id}
            aria-label={t("View attempts for delivery {id}", { id: d.id })} disabled={request != null}
            onClick={() => toggleAttempts(d.id)}>
            {request === d.id && history?.id !== d.id ? t("Loading attempts…") :
              history?.id === d.id ? t("Hide attempts") : d.attempts != null ? t("View attempts ({attempts})", { attempts: d.attempts }) : t("View attempts")}
          </button>
        </div>
        {history?.id === d.id && <div className="feedback-attempts">
          {history.attempts.length === 0 ? <p className="feedback-muted">{t("No attempts")}</p> :
            <ul className="feedback-records">{history.attempts.map(a => <li key={a.attempt}>
              <strong>{t("Attempt {attempt} · {status}", { attempt: a.attempt, status: t(labels[a.outcome]) || a.outcome || t("In progress") })}</strong>
              <p className="feedback-muted">{date(a.started)}</p>
              {a.error && <p>{a.error}</p>}
            </li>)}</ul>}
          {history.more && <button className="button" disabled={request != null} onClick={() => attempts(d.id, history.cursor)}>
            {request === d.id ? t("Loading attempts…") : t("Load more attempts")}
          </button>}
        </div>}
      </li>)}</ul>}
    {detail.deliveries?.next_cursor > 0 && <p className="feedback-muted">{t("Showing one page. Use job_deliveries for the full history.")}</p>}
    {error && <p role="alert" className="feedback-problem">{formatError(error)}</p>}
  </FeedbackDisclosure>;
}

function recoveryAction({ recovery, goal, latest_problem: problem }) {
  if (recovery?.plan?.action) return recovery.plan.action;
  if (goal?.continuation?.action) return goal.continuation.action;
  if (goal?.status === "attention") return "host_control";
  if (goal?.host_pause_required) return "native_pause";
  if (!goal?.status && problem?.failure_kind === "rebind_required") return "recover_binding";
  return null;
}

export function NotificationStatus({ detail, token }) {
  const { t } = useLocale();
  const n = detail?.notifications;
  if (!n) return null;
  const { goal, recovery } = n;
  const plan = recovery?.plan;
  const action = recoveryAction(n);
  const hasNextStep = action && (action !== "inspect_results" || goal?.status);
  const attention = attentionActions.has(action) || goal?.status === "attention";
  const deliveryAttention = n.status === "dead_letter" || n.latest_problem?.failure_kind === "rebind_required";
  const counts = Object.entries(n.counts || {}).filter(([, count]) => count > 0);
  const hasHistory = counts.length > 0 || n.latest_problem?.delivery_id || detail.deliveries?.deliveries?.length > 0;
  return <section className="feedback-card" aria-label={t("Notifications and recovery")}>
    <FeedbackHeading icon="bell" title={t("Notifications and recovery")} status={t(labels[n.status]) || n.status || t(labels.none)}
      tone={deliveryAttention ? "warning" : n.status === "accepted_by_host" ? "success" : undefined} />
    {(hasNextStep || n.status === "accepted_by_host") && <div className="feedback-body">
      {hasNextStep && <div className={`feedback-next${attention ? " warning" : ""}`}>
        <Icon name={attention ? "bell" : "arrow"} size={17} />
        <div><span>{t("Next step")}</span><strong>{t(nextSteps[action]) || t("Check the handoff in the originating chat")}</strong></div>
      </div>}
      {n.status === "accepted_by_host" && <p className="feedback-muted feedback-agent">{t("Agent continuation is still unverified")}</p>}
    </div>}
    {(goal?.status || attentionActions.has(action) || hasHistory) && <div className="feedback-disclosures">
      {goal?.status && <GoalDiagnostics goal={goal} />}
      <RecoveryDetails recovery={recovery} plan={plan} action={action} />
      {hasHistory && <DeliveryHistory key={token} detail={detail} token={token} problem={n.latest_problem} counts={counts} status={n.status} />}
    </div>}
  </section>;
}
