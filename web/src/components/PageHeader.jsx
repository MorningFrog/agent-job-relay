import React from "react";
import { useLocale } from "../LocaleProvider.jsx";

export function PageHeader({ page, overview, connection }) {
  const { t, locale, selectLocale } = useLocale();
  const runtime = page === "runtime";
  const quota = page === "quota";
  const ai = page === "ai";
  const insights = page === "insights";
  const sessions = page === "sessions";
  const active = overview?.active_jobs;
  const running = active?.filter((job) =>
    ["launching", "running"].includes(job.status),
  ).length;
  const queued = active?.filter((job) => job.status === "queued").length;

  return (
    <header className={runtime || sessions || ai || quota || insights ? "page-header" : "page-header overview-header"}>
      <div className={runtime || sessions || ai || quota || insights ? undefined : "overview-heading"}>
        {quota && <div className="eyebrow">{t("Workspace / AI")}</div>}
        {ai && <div className="eyebrow">{t("Workspace / AI")}</div>}
        {insights && <div className="eyebrow">{t("Workspace / AI")}</div>}
        {runtime && <div className="eyebrow">{t("Workspace / Runtime")}</div>}
        {sessions && <div className="eyebrow">{t("Workspace / Codex")}</div>}
        <h1>{quota ? t("Quota") : ai ? t("AI task delegation") : insights ? t("Workflow insights") : runtime ? t("Runtime status") : sessions ? t("Codex sessions") : page === "alerts" ? t("Alerts and events") : t("Task overview")}</h1>
        {quota ? <p>{t("Compare remaining Codex and Antigravity quota and set weekly reset reminders.")}</p> : ai ? <p>{t("Choose a local tool and model, describe the task, then authorize AI to run it in a separate session.")}</p> : insights ? <p>{t("Configure Codex workflow triggers, review distilled documentation and skill proposals, and dispatch unified updates.")}</p> : runtime ? (
          <p>{t("Monitor local runtime health, storage capacity, and delivery queues.")}</p>
        ) : sessions ? (
          <p>{t("Discover local Codex sessions and configure auto-resume after quota exhaustion.")}</p>
        ) : (
          <dl className="task-counts" aria-label={t("Current task status")}>
            <div><dt>{t("Running")}</dt><dd>{running ?? "—"}</dd></div>
            <div><dt>{t("Queued")}</dt><dd>{queued ?? "—"}</dd></div>
          </dl>
        )}
      </div>
      <div className="header-actions">
        <div className="live-label">
          <span className={`connection-dot ${connection}`} />
          {connection === "connected" ? t("Live updates") : connection === "connecting" ? t("Connecting…") : t("Disconnected")}
        </div>
        <select className="language-select" aria-label={t("Language")} value={locale} onChange={(event) => selectLocale(event.target.value)}>
          <option value="en" lang="en">English</option>
          <option value="zh-CN" lang="zh-CN">简体中文</option>
        </select>
      </div>
    </header>
  );
}
