import React from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { quotaQueryNames, windowLabel } from "../view.js";

export function QuotaPanel({ quota, openQuota }) {
  const { t, date } = useLocale();
  const windows = quota?.snapshot?.windows || [];
  const status = quota?.query_status || "pending";
  return (
    <section className="panel sessions-quota" aria-label={t("Account quota")}>
      <div className="section-heading">
        <h2>{t("Account quota")}</h2>
        <span className={`badge quota-status ${status}`}>
          <i />
          {t(quotaQueryNames[status]) || status}
        </span>
        <button className="button" onClick={openQuota}>{t("Quota")}</button>
      </div>
      {!quota && (
        <p className="muted small sessions-quota-empty">{t("No quota snapshot yet. Quota is queried when the runtime connects.")}</p>
      )}
      {quota && (
        <div className="quota-body">
          <p className="muted small">{t("Account {account} · Queried at {time}", { account: quota.account_id?.slice(0, 8) || t("Unknown"), time: date(quota.fetched_at) })}
            {quota.ordinary_usage_allowed === false && t(" · Normal usage is restricted")}
          </p>
          {quota.detail && <p className="notice" role="alert">{quota.detail}</p>}
          {!windows.length && <p className="muted small">{t("This response contains no quota windows.")}</p>}
          <details><summary>{t("Usage details")}</summary>
          <ul className="quota-windows">
            {windows.map((w, i) => (
              <li key={`${w.limit_id}-${w.label}-${i}`} className={w.exhausted ? "exhausted" : ""}>
                <div className="quota-window-head">
                  <strong>{windowLabel(w, t)}</strong>
                  <span>{w.used_percent == null ? t("Unknown") : w.used_percent + "%"}{w.exhausted ? t(" · Exhausted") : ""}</span>
                </div>
                <div className="quota-bar" aria-hidden="true">
                  <span style={{ width: `${Math.min(100, Math.max(0, w.used_percent))}%` }} />
                </div>
                <small className="muted">{t("Resets at {resetsAt}", { resetsAt: date(w.resets_at) })}</small>
              </li>
            ))}
          </ul></details>
          {quota.earliest_reset_at && (
            <p className="muted small">{t("Estimated quota reset: {earliestResetAt}. Sending can begin after the current account's quota is verified.", { earliestResetAt: date(quota.earliest_reset_at) })}</p>
          )}
        </div>
      )}
    </section>
  );
}
