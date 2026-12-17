import React, { useEffect, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { postJson } from "../transport.js";
import { quotaQueryNames, windowLabel } from "../view.js";
import { Icon } from "./Icons.jsx";
import "./QuotaPage.css";

const send = (token, body, signal) => postJson("/api/quota", body, token, fetch, signal);
const providerName = id => id === "codex" ? "Codex" : "Antigravity";
function alertName({ provider, group }) {
  const name = providerName(provider);
  return !group || [name.toLowerCase(), "default"].includes(group.toLowerCase()) ? name : name + " · " + group;
}
const percent = (n, t) => n == null ? t("Unknown") : t("{value}% left", { value: Math.round(n * 10) / 10 });
function duration(minutes, t) {
  return t("{hours}h {minutes}m", { hours: Math.floor(minutes / 60), minutes: minutes % 60 });
}

export function useQuotaCount(token, page) {
  const [count, setCount] = useState(0);
  useEffect(() => {
    if (!token || page === "quota") return;
    const ctrl = new AbortController();
    let timer;
    async function load() {
      try {
        const data = await send(token, { op: "summary" }, ctrl.signal);
        if (!ctrl.signal.aborted) setCount(data.active.length);
      } catch {
        if (!ctrl.signal.aborted) setCount(0);
      }
      if (!ctrl.signal.aborted) timer = setTimeout(load, 30000);
    }
    load();
    return () => { ctrl.abort(); clearTimeout(timer); };
  }, [token, page]);
  return count;
}

export function QuotaCard({ provider, source, refresh, busy, now }) {
  const { t, date } = useLocale();
  const status = source.status || "pending";
  const caption = { ...quotaQueryNames, stale: "Out of date", refreshing: "Refreshing…" };
  const agy = provider === "agy";
  return <section className="panel quota-card">
    <div className="quota-line"><h2>{providerName(provider)}</h2>
      <button className="button" disabled={busy || status === "refreshing"} onClick={refresh}>{t("Refresh status")}</button>
    </div>
    <div className="quota-meta">
      <span className={`badge quota-status ${status}`}>{t(caption[status])}</span>
      {source.scope && <span>{t(agy ? "Instance {key}" : "Account {key}", { key: source.scope.slice(0, 8) })}</span>}
      {source.observed && <span>{t("Last sync {date}", { date: date(source.observed) })}</span>}
    </div>
    {status === "error" && <p className="quota-warning">{t(agy ? "Check the selected agy installation, sign-in and support for agy usage --json." : "Check Codex sign-in and the app-server connection.")}</p>}
    {status === "pending" && <p>{t(agy ? "Refresh once or enable automatic checks below." : "Waiting for the Codex session monitor.")}</p>}
    {status === "ok" && !source.windows.length && <p>{t("This response contains no quota windows.")}</p>}
    {status !== "ok" && source.windows.length > 0 && <p>{t("Previous reading only. Reminders are paused.")}</p>}
    {source.windows.map((w, i) => {
      const title = w.minutes === 10080 ? t("Weekly") : w.minutes === 300 ? t("Five hours") :
        windowLabel({ label: w.label, window_duration_mins: w.minutes }, t);
      const left = w.reset == null ? null : Math.ceil((w.reset - now) / 60000);
      return <div key={i} className={`quota-window ${status === "ok" && (left == null || left > 0) ? "" : "inactive"}`}>
        <div className="quota-line"><strong>{w.group} · {title}</strong><b>{percent(w.remaining, t)}</b></div>
        {w.remaining != null && <div className="quota-meter" aria-hidden="true"><span style={{ width: w.remaining + "%" }} /></div>}
        <div className="quota-line"><span>{left == null ? t("Reset time unknown") : left <= 0 ? t("Awaiting new cycle") : t("Resets in {time}", { time: duration(left, t) })}</span>
          {w.reset != null && <time>{date(w.reset)}</time>}</div>
      </div>;
    })}
  </section>;
}

export function QuotaSettings({ settings, busy, save }) {
  const { t, locale } = useLocale();
  const [draft, edit] = useState(null);
  const value = draft ?? settings;
  // Keep partially typed fields editable, including a blank or out-of-range minute value.
  const fields = value.stages.map(s => ({
    hours: s.hours ?? Math.floor(s.minutes / 60),
    minutes: s.hours == null ? s.minutes % 60 : s.minutes,
    percent: s.percent,
  }));
  const change = patch => edit({ ...value, ...patch });
  const toggle = (key, label) => <label className="quota-toggle"><input type="checkbox" checked={value[key]}
    onChange={e => change({ [key]: e.target.checked })} />{label}</label>;
  const stages = fields.map(s => ({
    minutes: Number(s.hours) * 60 + Number(s.minutes), percent: Number(s.percent),
  }));
  const duplicate = new Set(stages.map(s => s.minutes)).size !== stages.length;
  function add() {
    const shortest = stages.reduce((a, b) => a.minutes <= b.minutes ? a : b);
    let minutes = Math.max(1, Math.floor(shortest.minutes / 2));
    while (stages.some(s => s.minutes === minutes)) minutes++;
    change({ stages: [...fields, { minutes, percent: Math.max(1, shortest.percent - 20) }] });
  }
  return <form className="panel quota-settings" onSubmit={async e => {
    e.preventDefault();
    if (!duplicate && await save({ ...value, stages, chinese: locale === "zh-CN" })) edit(null);
  }}>
    <fieldset disabled={busy}>
      <h2>{t("Monitoring and reminders")}</h2>
      {toggle("monitor_agy", t("Automatically check Antigravity every 15 minutes, every 5 minutes near reset"))}
      <div className="quota-options">
        <strong>{t("Weekly reminders")}</strong>
        {toggle("codex", "Codex")}{toggle("agy", "Antigravity")}
        {toggle("desktop", t("Desktop notifications"))}
      </div>
      <p>{t("Each rule fires once per cycle. If several match, only the shortest time applies.")}</p>
      {fields.map((s, i) => {
        const update = patch => change({ stages: fields.map((r, j) => i === j ? { ...r, ...patch } : r) });
        const hours = Number(s.hours);
        return <div className="quota-rule" key={i}>
          <span>{t("Reset within")}</span>
          <label><input required type="number" min="0" max="168" value={s.hours}
            onChange={e => update({ hours: e.target.value })} />{t("hours")}</label>
          <label><input required type="number" min={hours ? 0 : 1} max={hours === 168 ? 0 : 59} value={s.minutes}
            onChange={e => update({ minutes: e.target.value })} />{t("minutes")}</label>
          <label>{t("At least")}<input required type="number" min="1" max="100" value={s.percent || ""}
            onChange={e => update({ percent: e.target.value })} />{t("% left")}</label>
          <button type="button" className="button" disabled={stages.length === 1}
            onClick={() => change({ stages: fields.filter((_, j) => i !== j) })}>{t("Remove rule")}</button>
        </div>;
      })}
      {duplicate && <p className="quota-warning" role="alert">{t("Choose a different time for each rule.")}</p>}
      <div className="quota-line">
        <button type="button" className="button" disabled={stages.length >= 32} onClick={add}>{t("Add reminder")}</button>
        <div className="quota-options">
          {draft && <button type="button" className="button" onClick={() => edit(null)}>{t("Cancel")}</button>}
          <button className="button primary" disabled={duplicate || !draft}>{t("Save settings")}</button>
        </div>
      </div>
    </fieldset>
  </form>;
}

export function QuotaPage({ token, navigate }) {
  const { t, date } = useLocale();
  const [data, setData] = useState(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [notice, setNotice] = useState("");
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!token || busy) return;
    let timer;
    const ctrl = new AbortController();
    async function read() {
      let delay = 5000;
      try {
        const result = await send(token, { op: "read" }, ctrl.signal);
        if (ctrl.signal.aborted) return;
        if (result.sources.agy.status === "refreshing") delay = 1000;
        setData(result);
        setNow(Date.now());
        setError(false);
      } catch {
        if (!ctrl.signal.aborted) setError(true);
      }
      if (!ctrl.signal.aborted) timer = setTimeout(read, delay);
    }
    read();
    return () => { ctrl.abort(); clearTimeout(timer); };
  }, [token, busy]);
  async function act(body) {
    setBusy(true);
    setNotice("");
    try {
      setData(await send(token, body));
      setNotice(body.op === "refresh" ? "Refresh requested" : body.op === "save" ? "Settings saved" : "");
      return true;
    } catch {
      setNotice("Quota request failed");
      return false;
    } finally { setBusy(false); }
  }
  const refresh = provider => act({ op: "refresh", provider });
  const desktop = { submitted: "Desktop request submitted", failed: "Desktop notification failed", unconfirmed: "Desktop delivery unknown", off: "Web only" };
  return <div className="quota-page">
    {error && <div className="error" role="alert">{t("Quota unavailable. Retrying…")}</div>}
    {!data && !error && <p>{t("Connecting…")}</p>}
    {data && <>
      <div className="quota-line">
        <div className="quota-options"><button className="button" onClick={() => navigate("ai")}>{t("AI task delegation")}</button>
          <button className="button" onClick={() => navigate("sessions")}>{t("Codex sessions")}</button></div>
        <span role="status">{notice && t(notice)}</span>
        <button className="button" disabled={busy} onClick={() => refresh("all")}>{t("Refresh all")}</button>
      </div>
      {!error && data.active.map(a => <div key={a.id} className="quota-line quota-alert">
        <Icon name="bell" /><strong>{alertName(a)} · {percent(a.remaining, t)} · {t("Resets at {resetsAt}", { resetsAt: date(a.reset) })}</strong>
        <div className="quota-options">
          {a.reset - now > 3600000 && <button className="button" disabled={busy} onClick={() => act({ op: "snooze", id: a.id })}>{t("Remind in 1 hour")}</button>}
          <button className="button" disabled={busy} onClick={() => act({ op: "dismiss", id: a.id })}>{t("Mute this cycle")}</button>
        </div>
      </div>)}
      <div className="quota-cards">
        {["codex", "agy"].map(provider => <QuotaCard key={provider} source={data.sources[provider]} {...{ provider, busy, now }} refresh={() => refresh(provider)} />)}
      </div>
      <QuotaSettings settings={data.settings} busy={busy} save={settings => act({ op: "save", settings })} />
      <section className="panel quota-history">
        <h2>{t("Reminder history")}</h2>
        {!data.history.length && <p>{t("No quota reminders yet.")}</p>}
        {data.history.map((a, i) => <div className="quota-line" key={i}>
          <time>{date(a.at)}</time><strong>{alertName(a)}</strong>
          <span>{percent(a.remaining, t)} · {t("Resets at {resetsAt}", { resetsAt: date(a.reset) })}</span>
          <span>{t("Reset within")} {duration(a.minutes, t)}</span>
          <span>{t(desktop[a.desktop])}</span>
        </div>)}
      </section>
    </>}
  </div>;
}
