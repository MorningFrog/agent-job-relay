import React, { useEffect, useRef, useState } from "react";
import { api } from "../transport.js";
import { date } from "../view.js";
import { FeedbackDisclosure, FeedbackHeading } from "./FeedbackLayout.jsx";
import { Icon } from "./Icons.jsx";

const labels = {
  none: "暂无通知", pending: "等待投递", leased: "正在投递",
  retry_wait: "等待重试", dead_letter: "通知需要处理", accepted_by_host: "宿主已接收",
  notification_recorded: "已写入收件箱", inbox_only: "仅收件箱", cancelled: "通知已关闭",
};
const goalStates = {
  prepared: "待提交", sealed: "待暂停", pausing: "正在交接", waiting: "等待任务结果",
  resuming: "正在恢复", resumed: "已恢复", attention: "需处理", cancelled: "已关闭", suppressed: "已停止",
};
const nextSteps = {
  submit: "从原聊天继续提交",
  reconnect_request: "从原聊天继续已有请求",
  native_pause: "等待原聊天完成暂停交接",
  confirm_pause: "原目标已暂停，核对已有暂停回执",
  wait: "等待后台任务结果",
  report_then_pause: "原聊天汇报中途结果后需再次暂停",
  await_notification: "目标已恢复，等待最终通知确认",
  inspect_results: "查看任务结果",
  host_control: "请回到原聊天检查目标状态并处理恢复",
  recover_binding: "从原聊天预览通知绑定恢复",
  inspect_expired: "查看已过期通知的尝试历史",
  inspect_failure: "检查投递失败原因",
  wait_delivery: "等待自动投递",
  inspect_inbox: "查看原会话收件箱",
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
  const { diagnostics, feedback } = goal;
  return <FeedbackDisclosure title="Goal 控制与通知关联">
    <dl className="feedback-facts">
      <div><dt>状态</dt><dd>{goalStates[goal.status] || goal.status}</dd></div>
      {goal.revision != null && <div><dt>版本</dt><dd>{goal.revision}</dd></div>}
      {diagnostics?.feedback_cycles_remaining != null &&
        <div><dt>剩余反馈次数</dt><dd>{diagnostics.feedback_cycles_remaining}</dd></div>}
    </dl>
    {goal.detail && <p>{goal.detail}</p>}
    {diagnostics && <>
      <p>{diagnostics.phase === "feedback" ? "本次中途反馈" : "最终结果通知"}
        {feedback?.context?.coalesced_count > 0 && ` · 合并 ${feedback.context.coalesced_count} 条较早反馈`}</p>
      {diagnostics.delivery?.delivery_id && <p>
        {labels[diagnostics.delivery.status] || diagnostics.delivery.status} · {diagnostics.delivery.attempts} 次尝试
      </p>}
      {diagnostics.delivery?.error && <p>{diagnostics.delivery.error}</p>}
      {diagnostics.last_attempt?.error && diagnostics.last_attempt.error !== diagnostics.delivery?.error &&
        <p>最近尝试：{diagnostics.last_attempt.error}</p>}
      {diagnostics.delivery?.delivery_id && <p className="mono">
        通知 {diagnostics.delivery.delivery_id} · 任务 {diagnostics.delivery.job_id} · 运行 {diagnostics.delivery.run_id}
      </p>}
      {diagnostics.last_control && <p>最近控制记录：{date(diagnostics.last_control.at)} · {diagnostics.last_control.detail}</p>}
    </>}
    {goal.goal_wait_id && <p className="mono">等待组 {goal.goal_wait_id} · 请求 {goal.request_id || "—"}</p>}
  </FeedbackDisclosure>;
}

function RecoveryDetails({ recovery, plan, action }) {
  if (action === "recover_binding") return <FeedbackDisclosure title="恢复通知绑定">
    <p>在发起任务的原聊天预览恢复，核对投递记录与有效期后再应用。已接收或已过期的通知不会自动补投。</p>
    {recovery?.commands_available === false && <p>原运行时路径已不可用。请从原聊天使用当前已验证的启动入口，并沿用此任务的数据目录。</p>}
    {recovery?.desktop_preview?.program ? <>
      <p>ChatGPT Desktop · 在原聊天的终端预览</p>
      <pre className="log">{recoveryCommand(recovery.desktop_preview, recovery.shell)}</pre>
      <p>核对后在同一终端应用</p>
      <pre className="log">{recoveryCommand(recovery.desktop_apply, recovery.shell)}</pre>
    </> : <p>ChatGPT Desktop 使用记录的启动器和数据目录执行 <code>connect --recover</code>，核对后执行 <code>connect --recover --apply</code>。</p>}
    <p>OpenCode 使用 <code>relay_recover</code> 预览并明确应用。</p>
  </FeedbackDisclosure>;
  if (!attentionActions.has(action)) return null;
  return <FeedbackDisclosure title="处理说明">
    {plan?.expected_revision != null && <p>适用 Goal 版本 {plan.expected_revision}</p>}
    {["native_pause", "confirm_pause", "report_then_pause", "host_control"].includes(action) &&
      <p>请在原聊天核对原生暂停或恢复的结果。控制结果不确定时请先通过宿主核实。</p>}
    {action === "inspect_expired" && <p>过期通知不会自动补投。显式重试会变更有效期。</p>}
    {action === "inspect_failure" && <p>核对失败原因与宿主配置后，再决定是否显式重试。</p>}
    {plan?.reason && <p>{plan.reason}</p>}
  </FeedbackDisclosure>;
}

function DeliveryHistory({ detail, token, problem, counts, status }) {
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
      if (generation.current === current) setError(e.message);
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
  return <FeedbackDisclosure title="投递记录与尝试历史" count={total || undefined}>
    {showBreakdown && <ul className="feedback-delivery-counts">
      {counts.map(([status, count]) => <li key={status}>{labels[status] || status} {count}</li>)}
    </ul>}
    {hasProblem && <div className="feedback-problem">
      <strong>最近未解决的通知</strong>
      {problem.failure_kind === "rebind_required" && <p>需要从原聊天重新绑定。</p>}
      {problem.error && <p>{problem.error}</p>}
      {problem.expires_at != null && <p className="feedback-muted">有效期至 {date(problem.expires_at)}</p>}
      {problem.next_attempt_at != null && <p className="feedback-muted">下次尝试 {date(problem.next_attempt_at)}</p>}
    </div>}
    {rows.length === 0 ? <p className="feedback-muted">暂无投递记录</p> :
      <ul className="feedback-records">{rows.map(d => <li key={d.id}>
        <div className="feedback-row">
          <div><strong>{labels[d.status] || d.status || "未解决"}</strong><code>{d.id}</code></div>
          <button className="button" type="button" aria-expanded={history?.id === d.id}
            aria-label={`查看投递 ${d.id} 的尝试`} disabled={request != null}
            onClick={() => toggleAttempts(d.id)}>
            {request === d.id && history?.id !== d.id ? "读取中…" :
              history?.id === d.id ? "收起尝试" : d.attempts != null ? `查看 ${d.attempts} 次尝试` : "查看尝试"}
          </button>
        </div>
        {history?.id === d.id && <div className="feedback-attempts">
          {history.attempts.length === 0 ? <p className="feedback-muted">暂无尝试</p> :
            <ul className="feedback-records">{history.attempts.map(a => <li key={a.attempt}>
              <strong>第 {a.attempt} 次 · {labels[a.outcome] || a.outcome || "执行中"}</strong>
              <p className="feedback-muted">{date(a.started)}</p>
              {a.error && <p>{a.error}</p>}
            </li>)}</ul>}
          {history.more && <button className="button" disabled={request != null} onClick={() => attempts(d.id, history.cursor)}>
            {request === d.id ? "读取中…" : "读取后续尝试"}
          </button>}
        </div>}
      </li>)}</ul>}
    {detail.deliveries?.next_cursor > 0 && <p className="feedback-muted">此处显示一页记录。可通过 job_deliveries 查询完整历史。</p>}
    {error && <p role="alert" className="feedback-problem">{error}</p>}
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
  return <section className="feedback-card" aria-label="通知与恢复">
    <FeedbackHeading icon="bell" title="通知与恢复" status={labels[n.status] || n.status || labels.none}
      tone={deliveryAttention ? "warning" : n.status === "accepted_by_host" ? "success" : undefined} />
    {(hasNextStep || n.status === "accepted_by_host") && <div className="feedback-body">
      {hasNextStep && <div className={`feedback-next${attention ? " warning" : ""}`}>
        <Icon name={attention ? "bell" : "arrow"} size={17} />
        <div><span>下一步</span><strong>{nextSteps[action] || "查看原聊天的交接状态"}</strong></div>
      </div>}
      {n.status === "accepted_by_host" && <p className="feedback-muted feedback-agent">Agent 是否继续仍待核实</p>}
    </div>}
    {(goal?.status || attentionActions.has(action) || hasHistory) && <div className="feedback-disclosures">
      {goal?.status && <GoalDiagnostics goal={goal} />}
      <RecoveryDetails recovery={recovery} plan={plan} action={action} />
      {hasHistory && <DeliveryHistory key={token} detail={detail} token={token} problem={n.latest_problem} counts={counts} status={n.status} />}
    </div>}
  </section>;
}
