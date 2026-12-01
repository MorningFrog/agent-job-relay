import React from "react";
import { date, quotaQueryNames, windowLabel } from "../view.js";

export function QuotaPanel({ quota }) {
  const windows = quota?.snapshot?.windows || [];
  const status = quota?.query_status || "pending";
  return (
    <section className="panel sessions-quota" aria-label="账户额度">
      <div className="section-heading">
        <h2>账户额度</h2>
        <span className={`badge quota-status ${status}`}>
          <i />
          {quotaQueryNames[status] || status}
        </span>
      </div>
      {!quota && (
        <p className="muted small sessions-quota-empty">尚未获取额度快照；运行时连接后自动查询。</p>
      )}
      {quota && (
        <div className="quota-body">
          <p className="muted small">
            账户 {quota.account_id ? quota.account_id.slice(0, 8) : "未知"} · 查询于 {date(quota.fetched_at)}
            {quota.ordinary_usage_allowed === false && " · 普通使用权限受限"}
          </p>
          {quota.detail && <p className="notice" role="alert">{quota.detail}</p>}
          {!windows.length && <p className="muted small">当前响应未包含额度窗口。</p>}
          <ul className="quota-windows">
            {windows.map((w, i) => (
              <li key={`${w.limit_id}-${w.label}-${i}`} className={w.exhausted ? "exhausted" : ""}>
                <div className="quota-window-head">
                  <strong>{windowLabel(w)}</strong>
                  <span>{w.used_percent}%{w.exhausted ? " · 已耗尽" : ""}</span>
                </div>
                <div className="quota-bar" aria-hidden="true">
                  <span style={{ width: `${Math.min(100, Math.max(0, w.used_percent))}%` }} />
                </div>
                <small className="muted">重置时间 {date(w.resets_at)}</small>
              </li>
            ))}
          </ul>
          {quota.earliest_reset_at && (
            <p className="muted small">预计额度重置 {date(quota.earliest_reset_at)}。确认当前账户额度可用后即可发送。</p>
          )}
        </div>
      )}
    </section>
  );
}
