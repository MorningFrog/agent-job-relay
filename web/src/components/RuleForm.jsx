import React, { useEffect, useRef, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { Icon } from "./Icons.jsx";
export function RuleForm({ existing, preset, close, save, busy, externalKind }) {
  const { t } = useLocale();
  const formRef = useRef(null);
  useEffect(() => {
    const el = formRef.current;
    if (!el) return;
    if (document.activeElement === document.body || el.parentElement?.contains(document.activeElement)) {
      el.querySelector("select")?.focus({ preventScroll: true });
    }
    const behavior = globalThis.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches ? "auto" : "smooth";
    el.scrollIntoView?.({ block: "nearest", behavior });
  }, []);
  const c = existing?.spec.condition || (preset === "remote" ? { kind: "remote_alert", cooldown_seconds: 600 } : preset === "stage" ? { kind: "progress", source: "training", trigger: { kind: "stage" }, cooldown_seconds: 600 } : preset === "elapsed" ? { kind: "elapsed", seconds: 1800 } : null);
  const [kind, setKind] = useState(
      c?.kind || (externalKind ? "elapsed" : "no_output"),
    ),
    [text, setText] = useState(c?.text || ""),
    [seconds, setSeconds] = useState(c?.seconds || 600),
    [which, setWhich] = useState(c?.stream || "both"),
    [action, setAction] = useState(existing?.spec.action || "alert"),
    [notify, setNotify] = useState(existing?.spec.notify_agent ?? Boolean(preset)),
    [grace, setGrace] = useState(existing?.spec.grace_seconds ?? 5),
    [source, setSource] = useState(c?.source || "training"),
    [remoteRule, setRemoteRule] = useState(c?.rule_id || ""),
    [triggerKind, setTriggerKind] = useState(c?.trigger?.kind || "stage"),
    [stage, setStage] = useState(c?.trigger?.stage || ""),
    [every, setEvery] = useState(c?.trigger?.every || 100),
    [metric, setMetric] = useState(c?.trigger?.name || "loss"),
    [comparison, setComparison] = useState(c?.trigger?.comparison || "le"),
    [threshold, setThreshold] = useState(c?.trigger?.value ?? 0.1),
    [cooldown, setCooldown] = useState(c?.cooldown_seconds || 60);
  return (
    <form
      ref={formRef}
      className="rule-form"
      onKeyDown={(e) => {
        if (e.key === "Escape" && !e.nativeEvent.isComposing && !e.defaultPrevented && !busy) {
          e.preventDefault();
          e.stopPropagation();
          close();
        }
      }}
      onSubmit={(e) => {
        e.preventDefault();
        save({
          condition:
            kind === "remote_alert" ? { kind, rule_id: remoteRule || null, cooldown_seconds: Number(cooldown) } : kind === "progress"
              ? {
                  kind,
                  source,
                  trigger:
                    triggerKind === "stage"
                      ? { kind: "stage", stage: stage || null }
                      : triggerKind === "step"
                        ? { kind: "step", every: Number(every) }
                        : {
                            kind: "metric",
                            name: metric,
                            comparison,
                            value: Number(threshold),
                          },
                  cooldown_seconds: Number(cooldown),
                }
              : kind === "contains"
                ? { kind, text, stream: which }
                : { kind, seconds: Number(seconds) },
          action,
          notify_agent: notify,
          grace_seconds: Number(grace),
        });
      }}
    >
      <div className="section-heading">
        <strong>{existing ? t("Edit rule") : t("Add monitoring rule")}</strong>
        <button
          type="button"
          className="icon-button"
          aria-label={t("Close rule form")}
          onClick={close}
        >
          <Icon name="close" />
        </button>
      </div>
      <div className="form-grid">
        <label>
          {t("Trigger condition")}
          <select value={kind} onChange={(e) => { setKind(e.target.value); if (e.target.value === "remote_alert") setAction("alert"); }}>
            {externalKind === "remote" && <option value="remote_alert">{t("Remote runner alert")}</option>}
            {!externalKind && <option value="no_output">{t("No output for a duration")}</option>}
            {(!externalKind || externalKind === "remote") && (
              <option value="contains">{t("Output contains text")}</option>
            )}
            <option value="elapsed">{t("Total runtime exceeds")}</option>
            {!externalKind && <option value="progress">{t("Structured progress")}</option>}
          </select>
        </label>
        {kind === "remote_alert" ? <>
          <label>
            {t("Remote rule ID (leave blank for all)")}
            <input value={remoteRule} onChange={e => setRemoteRule(e.target.value)} maxLength={36} /></label>
          <label>
            {t("Minimum feedback interval (seconds)")}
            <input type="number" required min="1" max="604800" value={cooldown} onChange={e => setCooldown(e.target.value)} /></label>
          <p className="muted">{t("Subscribe to alerts from the pinned remote runner. Configure stage, metric or anomaly rules on the remote runner. The subscription grants alert access only.")}</p>
        </> : kind === "progress" ? (
          <>
            <label>
              {t("Progress source")}
              <input
                required
                maxLength={32}
                pattern="[A-Za-z0-9._-]+"
                value={source}
                onChange={(e) => setSource(e.target.value)}
              />
            </label>
            <label>
              {t("Feedback condition")}
              <select
                value={triggerKind}
                onChange={(e) => setTriggerKind(e.target.value)}
              >
                <option value="stage">{t("Stage change")}</option>
                <option value="step">{t("Step milestone")}</option>
                <option value="metric">{t("Metric threshold")}</option>
              </select>
            </label>
            {triggerKind === "stage" ? (
              <label>
                {t("Specific stage (leave blank for all)")}
                <input
                  maxLength={64}
                  value={stage}
                  onChange={(e) => setStage(e.target.value)}
                />
              </label>
            ) : triggerKind === "step" ? (
              <label>
                {t("Step interval")}
                <input
                  type="number"
                  required
                  min="1"
                  max="9007199254740991"
                  value={every}
                  onChange={(e) => setEvery(e.target.value)}
                />
              </label>
            ) : (
              <>
                <label>
                  {t("Metric name")}
                  <input
                    required
                    maxLength={32}
                    pattern="[A-Za-z0-9._-]+"
                    value={metric}
                    onChange={(e) => setMetric(e.target.value)}
                  />
                </label>
                <label>
                  {t("Comparison")}
                  <select
                    value={comparison}
                    onChange={(e) => setComparison(e.target.value)}
                  >
                    <option value="le">≤</option>
                    <option value="lt">&lt;</option>
                    <option value="ge">≥</option>
                    <option value="gt">&gt;</option>
                  </select>
                </label>
                <label>
                  {t("Threshold")}
                  <input
                    type="number"
                    required
                    step="any"
                    value={threshold}
                    onChange={(e) => setThreshold(e.target.value)}
                  />
                </label>
              </>
            )}
            <label>
              {t("Minimum interval between updates (seconds)")}
              <input
                type="number"
                required
                min="1"
                max="604800"
                value={cooldown}
                onChange={(e) => setCooldown(e.target.value)}
              />
            </label>
          </>
        ) : kind === "contains" ? (
          <>
            <label>
              {t("Matching text")}
              <input
                required
                maxLength={1024}
                value={text}
                onChange={(e) => setText(e.target.value)}
                placeholder={t("e.g. CUDA out of memory")}
              />
            </label>
            <label>
              {t("Output stream")}
              <select value={which} onChange={(e) => setWhich(e.target.value)}>
                <option value="both">{t("stdout and stderr")}</option>
                <option value="stdout">stdout</option>
                <option value="stderr">stderr</option>
              </select>
            </label>
          </>
        ) : (
          <label>
            {t("Duration (seconds)")}
            <input
              type="number"
              required
              min="1"
              max="604800"
              value={seconds}
              onChange={(e) => setSeconds(e.target.value)}
            />
          </label>
        )}
        <label>
          {t("Action when triggered")}
          <select value={action} onChange={(e) => setAction(e.target.value)}>
            <option value="alert">{t("Record a local alert")}</option>
            {kind !== "remote_alert" && <option value="stop">{t("Stop task and record an alert")}</option>}
          </select>
        </label>
        {action === "stop" && (
          <label>
            {t("Stop grace period (seconds)")}
            <input
              type="number"
              required
              min="0"
              max="300"
              value={grace}
              onChange={(e) => setGrace(e.target.value)}
            />
          </label>
        )}
      </div>
      <label className="checkbox">
        <input
          type="checkbox"
          checked={notify}
          onChange={(e) => setNotify(e.target.checked)}
        />
        {t("Also notify the Agent session bound to this task")}
      </label>
      <p className="muted">{t("The runner applies saved rules. Text and time rules trigger once per revision. New progress and remote alerts can trigger again within their interval and budget. Backlogged remote alerts merge and keep the latest evidence.")}</p>
      <p className="muted">{t("Stage feedback needs structured progress from the selected source. Time checkpoints report elapsed time only. To receive just the completion notice, turn off “Also notify” on every rule. Local alerts and stop conditions still apply, even without a session.")}</p>
      <div className="form-actions">
        <button type="button" className="button" onClick={close}>{t("Cancel")}</button>
        <button className="button primary" disabled={busy}>{t("Save rule")}</button>
      </div>
    </form>
  );
}
