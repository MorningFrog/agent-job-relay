import React from "react";
import { date, ruleSummary } from "../view.js";
import { FeedbackDisclosure, FeedbackHeading } from "./FeedbackLayout.jsx";
import { Icon } from "./Icons.jsx";

const statuses = {
  not_configured: "未配置中途反馈", local_only: "仅本地告警", inbox_only: "反馈写入收件箱",
  configured: "同聊天反馈已配置", unbound: "尚未绑定通知目标", binding_unavailable: "通知绑定需要检查",
  exhausted: "反馈规则已耗尽", goal_completion_only: "Goal 仅合并完成通知",
  goal_feedback: "Goal 中途反馈已配置", goal_feedback_exhausted: "Goal 反馈次数已用完",
  goal_wait_closed: "Goal 自动反馈已关闭", terminal: "任务已结束",
};
const visibility = {
  awaiting_sample: "等待首次采样", unavailable: "采样信息不足", stale: "采样已过期",
  observed: "已捕获输出", quiet: "长时间未捕获输出", external: "使用远端观察证据", terminal: "已保留最终证据",
};
const advisories = {
  quiet_output: "可检查日志去向或输出缓冲。静默不能证明任务卡住。",
  no_mid_run_notification: "此长任务未启用中途通知。若只需完成通知，可保留当前配置。",
};

function idleDuration(seconds) {
  if (seconds < 60) return `${seconds} 秒`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} 分钟`;
  const minutes = Math.floor(seconds / 60) % 60;
  return [`${Math.floor(seconds / 3600)} 小时`, minutes && `${minutes} 分钟`].filter(Boolean).join(" ");
}

function RuleEvidence({ rule }) {
  const application = !rule.enabled ? "已禁用" : {
    applied: "运行器已应用", terminal: "任务已结束",
  }[rule.application] || "等待运行器应用";
  return <li>
    <div className="feedback-row">
      <strong>{ruleSummary({ condition: rule.condition })}</strong>
      <span className="feedback-badge">{application}</span>
    </div>
    <div className="feedback-rule-meta">
      {rule.sample_observed != null && <span>{rule.sample_observed ? "已观察到进度来源" : "尚无该来源数据"}</span>}
      {rule.enabled && rule.application !== "terminal" && rule.can_trigger_again === false && <span>已停止触发</span>}
      {rule.pending_stage != null && <span>待报阶段：{rule.pending_stage}</span>}
    </div>
  </li>;
}

export function FeedbackStatus({ feedback, active, external, configure }) {
  if (!feedback) return null;
  const rules = feedback.rules || [];
  const targets = feedback.targets || [];
  const output = feedback.visibility;
  const quiet = output?.status === "quiet";
  const advisoriesToShow = (output?.advisories || []).filter(item => item.code !== "quiet_output" || !quiet);
  const pausedStages = feedback.activity?.pending_stages;
  const hasActivity = Boolean(output || pausedStages || advisoriesToShow.length);
  const hasRules = feedback.configured_rules > 0 || feedback.notifying_rules > 0;
  return <section className="feedback-card" aria-label="中途反馈状态">
    <FeedbackHeading icon="pulse" title="中途反馈" status={statuses[feedback.status] || "状态待核实"}
      tone={["unbound", "binding_unavailable"].includes(feedback.status) ? "warning" : undefined} />
    {(hasRules || hasActivity || active) && <div className="feedback-body">
      {hasRules && <dl className="feedback-facts">
        <div><dt>启用规则</dt><dd>{feedback.configured_rules ?? 0} 条</dd></div>
        <div><dt>通知规则</dt><dd>{feedback.notifying_rules ?? 0} 条</dd></div>
      </dl>}
      {hasActivity && <div className="feedback-signals">
        {output && <div className={`feedback-signal${quiet || output.status === "stale" ? " warning" : ""}`}>
          <Icon name={quiet ? "clock" : "terminal"} size={15} />
          <div>
            <strong>{quiet && output.output_idle_seconds != null
              ? `已 ${idleDuration(output.output_idle_seconds)}未捕获输出`
              : visibility[output.status] || "输出状态待核实"}</strong>
            {quiet && <p>{advisories.quiet_output}</p>}
          </div>
        </div>}
        {pausedStages > 0 && <div className="feedback-signal"><Icon name="clock" size={15} />
          <strong>{pausedStages} 条阶段反馈等待冷却结束后合并发送</strong>
        </div>}
        {advisoriesToShow.map(item => <p key={item.code} className="feedback-muted">{advisories[item.code] || item.message}</p>)}
      </div>}
      {active && <div className="feedback-actions">
        {!external && <button className="button" onClick={() => configure("stage")}><Icon name="plus" size={14} />配置阶段反馈</button>}
        {external === "remote" && <button className="button" onClick={() => configure("remote")}><Icon name="plus" size={14} />配置远端告警反馈</button>}
        <button className="button" onClick={() => configure("elapsed")}><Icon name="clock" size={14} />配置时长检查点</button>
        <button className="button feedback-manage" onClick={() => configure("manage")}>管理规则<Icon name="arrow" size={13} /></button>
      </div>}
    </div>}
    {(rules.length > 0 || targets.length > 0 || feedback.reason || output?.sampled_at != null) &&
      <div className="feedback-disclosures">
        {rules.length > 0 && <FeedbackDisclosure title="规则应用与数据来源" count={rules.length}>
          <ul className="feedback-records">{rules.map(rule => <RuleEvidence key={rule.rule_id} rule={rule} />)}</ul>
        </FeedbackDisclosure>}
        {(targets.length > 0 || feedback.reason || output?.sampled_at != null) && <FeedbackDisclosure title="通知目标与反馈诊断">
          {targets.length > 0 && <ul className="feedback-records">{targets.map(target => <li key={target.target_id}>
            <p>{target.status === "configured" ? target.can_resume ? "已登记同聊天续接能力" : "仅收件箱" :
              target.status === "lease_expired" ? "租期已到，投递时需验证续租" : "绑定已失效"}</p>
          </li>)}</ul>}
          {output?.sampled_at != null && <p>采样时间 {date(output.sampled_at)}
            {output.output_idle_seconds != null && ` · 采样时已 ${idleDuration(output.output_idle_seconds)}未捕获输出`}</p>}
          {feedback.reason && <p>{feedback.reason}</p>}
        </FeedbackDisclosure>}
      </div>}
  </section>;
}
