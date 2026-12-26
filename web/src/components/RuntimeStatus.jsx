import React from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { Badge } from "./Icons.jsx";
const space = (bytes, t) => bytes == null ? t("Unverified") : `${(bytes / 1024 / 1024).toFixed(1)} MiB`;
export function StorageNotice({ capacity }) {
  const { t, date } = useLocale();
  if (!capacity) return null;
  const pressure = capacity.disk_pressure;
  return <>
    {pressure && pressure.status !== "ok" && <div className="notice storage-notice" role="status">
      <strong>{pressure.status === "critical" ? t("Low disk space: new task admission restricted") : pressure.status === "warning" ? t("Low disk space") : t("Disk space sample unavailable")}</strong>
      <p>{t("Available {availableBytes} · Warning threshold {warnBelowBytes} · Admission cutoff {stopNewJobsBelowBytes}", { availableBytes: space(pressure.available_bytes, t), warnBelowBytes: space(pressure.warn_below_bytes, t), stopNewJobsBelowBytes: space(pressure.stop_new_jobs_below_bytes, t) })}</p>
      <p className="small">{t("Sampled at {sampledAt}. Disk space is checked again on admission. Existing tasks, stop requests and retries with the original key remain available.", { sampledAt: date(pressure.sampled_at) })}</p>
      {pressure.error && <p className="small">{pressure.error}</p>}
    </div>}
    {capacity.backup_health === "overdue" && <p className="notice">{t("Backup is overdue. Last recorded backup: {lastBackupAt}. Check data maintenance status.", { lastBackupAt: date(capacity.last_backup_at) })}</p>}
    {capacity.last_error && <p className="notice" role="status">{t("Data maintenance needs attention: {lastError}", { lastError: capacity.last_error })}</p>}
    {capacity.warning && <p className="notice">{capacity.warning}</p>}
  </>;
}
export function RuntimeStatus({ connection, overview }) {
  const { t, date } = useLocale();
  const capacity = overview?.health?.capacity, pressure = capacity?.disk_pressure;
  return (
    <section className="panel runtime">
      <div className="section-heading">
        <h2>{t("Local runtime")}</h2>
        <Badge status={connection === "connected" ? "running" : "orphaned"} />
      </div>
      <dl>
        <dt>{t("Version")}</dt>
        <dd>{overview?.health?.version || "—"}</dd>
        <dt>{t("State profile")}</dt>
        <dd className="mono">{overview?.profile || "—"}</dd>
        <dt>{t("Storage health")}</dt>
        <dd>{overview?.health?.store || "—"}</dd>
        <dt>{t("Available disk space")}</dt>
        <dd>{space(pressure?.available_bytes, t)}</dd>
        <dt>{t("Disk space sample")}</dt><dd>{date(pressure?.sampled_at)}</dd>
        <dt>{t("Last recorded backup")}</dt><dd>{date(capacity?.last_backup_at)}</dd>
        <dt>{t("Backup status")}</dt><dd>{{ recorded: t("Backup recorded"), overdue: t("Overdue"), not_recorded: t("No backup recorded") }[capacity?.backup_health] || t("Unverified")}</dd>
        <dt>{t("Tasks deferred from archival")}</dt><dd>{capacity?.last_scan?.deferred ?? "—"}</dd>
        <dt>{t("Tasks running")}</dt>
        <dd>{(overview?.active_jobs || []).filter(job => ["launching", "running"].includes(job.status)).length} / {overview?.health?.bounded_queue?.execution_limit ?? "—"}</dd>
        <dt>{t("Tasks awaiting launch")}</dt>
        <dd>{(overview?.active_jobs || []).filter(job => job.status === "queued").length}</dd>
        <dt>{t("Notifications awaiting retry")}</dt>
        <dd>{overview?.health?.retrying_deliveries || 0}</dd>
        <dt>{t("Notifications with retries stopped")}</dt>
        <dd>{overview?.health?.dead_letters || 0}</dd>
        <dt>{t("Goal waits needing attention")}</dt>
        <dd>{overview?.health?.goal_waits?.attention || 0}</dd>
        <dt>{t("Bindings needing recovery")}</dt>
        <dd>{overview?.health?.rebind_required || 0}</dd>
        <dt>{t("Health sample")}</dt>
        <dd>{date(overview?.health?.sampled_at || overview?.sampled_at)}</dd>
      </dl>
      <p className="muted">{t("Host acceptance and actual Agent continuation are recorded separately. Task output is displayed as data.")}</p>
    </section>
  );
}
