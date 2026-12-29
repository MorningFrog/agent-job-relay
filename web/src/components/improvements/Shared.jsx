import React, { createContext, useContext, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { postJson } from "../../transport.js";
import { sessionFolderLabels } from "../../insights.js";
import { Icon } from "../Icons.jsx";

export const Desk = createContext(null);
export const useDesk = () => useContext(Desk);
export const send = (token, body, signal) => postJson("/api/insights", body, token, fetch, signal);

// Apply navigation focus as soon as React has replaced the controls. A delayed
// animation frame can steal focus after the user has already pressed Tab.
export function useFocusAfterRender() {
  const pending = useRef(null);
  useLayoutEffect(() => {
    const focus = pending.current;
    pending.current = null;
    focus?.();
  });
  return focus => { pending.current = focus; };
}

export function focusSection(node) {
  if (!node) return;
  node.focus({ preventScroll: true });
  const { top, bottom } = node.getBoundingClientRect();
  if (top < 0 || bottom > window.innerHeight) node.scrollIntoView({ block: "start" });
}

export function useDebounced(value) {
  const [saved, setSaved] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSaved(value), value ? 200 : 0);
    return () => clearTimeout(timer);
  }, [value]);
  return saved;
}

// Keep a loaded page visible during background refreshes. A query change must
// never leave a previous session's material available for submission.
export function useData(body, { live = true, enabled = true } = {}) {
  const { active, token, revision } = useDesk();
  const [result, setResult] = useState({});
  const [nonce, setNonce] = useState(0);
  const key = JSON.stringify(body);
  const version = live ? revision : 0;
  useEffect(() => {
    if (!active || !enabled || !body) return;
    const ctrl = new AbortController();
    setResult(prev => ({ key, data: key === prev.key && live ? prev.data : null, updating: true }));
    send(token, JSON.parse(key), ctrl.signal).then(data => {
      if (!ctrl.signal.aborted) setResult({ key, data });
    }).catch(error => {
      if (!ctrl.signal.aborted) setResult(prev => ({ key, data: prev.data, error }));
    });
    return () => ctrl.abort();
  }, [key, active, token, enabled, version, live, nonce]);
  const state = key === result.key ? result : {};
  return { ...state, loading: !state.data && !state.error, retry: () => setNonce(n => n + 1) };
}

export function usePage(section, filters, offset, limit = 8) {
  return useData({ op: "browse", page: { section, ...filters }, offset, limit });
}

// Submit only in direct response to an interaction. In particular an unknown
// network outcome never causes an automatic second launch.
export function useAction() {
  const { token, refresh } = useDesk();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(null);
  const locked = useRef(false);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  async function run(body, done) {
    if (locked.current) return;
    locked.current = true;
    setBusy(true);
    setError(null);
    try {
      const result = await (typeof body === "function" ? body() : send(token, body));
      if (mounted.current) done?.(result);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
      locked.current = false;
      refresh();
    }
  }
  return { busy, error, run, clear: () => setError(null) };
}

function reason(error, t, action) {
  const raw = error.message || String(error);
  if (error.status === 401) return t("Access credentials expired. Run ui in your terminal to reopen the panel.");
  if (/folder changed since review/i.test(raw)) return t("The folder settings changed. Check the latest list and try again.");
  if (/rule changed/i.test(raw)) return t("This rule changed. Close this window and check the latest settings.");
  if (/suggestion changed since review/i.test(raw)) return t("This suggestion changed in another review. Your last action was not applied. Check the latest version first.");
  if (/automatic analysis already pending/i.test(raw)) return t("Automatic analysis is pending. Check analysis history before starting a new request.");
  if (/scope_paths must contain absolute paths/i.test(raw)) return t("Choose a project folder or enter a full path.");
  if (/folder already listed/i.test(raw)) return t("This folder is already listed. Cancel and find it in Manage folders.");
  if (/not connected|could not read the selected|session not found|thread not found|app-server/i.test(raw))
    return t("Could not read this session. Check the Codex connection, refresh the session list and try again.");
  if (/active Codex|active session|busy session|in progress in|active job/i.test(raw))
    return t("This project is in use. Wait for active tasks and Codex sessions to finish, then review again.");
  if (/files applied but recording/i.test(raw))
    return t("The original files changed, but the merge could not be recorded. Check the project before any further action.");
  if (/git apply|patch does not apply|existing untracked file/i.test(raw))
    return t("These changes conflict with files in the original project. Compare both folders and resolve the conflict before reviewing again.");
  if (/exceed.*review limit/i.test(raw))
    return t("The changes exceed the 512 KiB preview limit. Reduce the changes in the copy and try again.");
  if (/non-UTF-8|binary or special/i.test(raw))
    return t("Only UTF-8 text can be merged here. Check the file type and encoding in the copy.");
  if (/dirty|must be clean|uncommitted|not clean|working tree has/i.test(raw))
    return t("Commit or stash the unfinished changes in the original project, then check again.");
  if (/beyond|out.of.scope|unauthorized|outside|symbolic link|symlink|traversal|unsafe path|relative path/i.test(raw))
    return t("A file is outside the selected scope or goes through a link. Check the folder and file names before continuing.");
  if (/missing final AI result|CLI returned no final answer|AI delegation failed|Codex reported an error|distillation job ended with status/i.test(raw))
    return t("Check the task output before retrying.");
  if (/no files changed|no changes|no edits/i.test(raw))
    return t("No changes were found. Check the task output and the proposed text before retrying.");
  if (/review again|changed|already|concurrent|stale|no longer|moved|conflict|patch does not apply|cannot transition/i.test(raw))
    return t("The content or task status changed. Check the latest record and review it again.");
  if (/could not apply|merge|worktree|binary|patch|base commit/i.test(raw))
    return t("Check the original project and the independent copy. Resolve conflicts or unsupported files before trying again.");
  if (/quota|daily.*limit|rate limit/i.test(raw))
    return t("Check your remaining quota and the rule limit. You can still read the local summary.");
  if (/model|tool|installation|instance|sign.in|login|provider|credentials|agent CLI/i.test(raw))
    return t("Check the installation, sign-in and allowed models in AI task delegation. Then reload the choices.");
  if (/directory|target root|access|permission|not found|file path|No such file/i.test(raw))
    return t("Check that the folder exists, is enabled and you have permission to use it. You can choose a different folder.");
  if (/backup restored/i.test(raw))
    return t("This task stopped when a backup was restored. Check the current files before starting a new task.");
  if (/json|proposal|parse|output|candidate|suggestion/i.test(raw))
    return t("The result could not be used. Check the task output and selected files before trying another model.");
  if (error.status === 403) return t("Reload the panel to review this action.");
  if (action && !error.status && error instanceof Error)
    return t("The result is unknown. Check the latest records before submitting again to avoid duplicate work.");
  if (action) return t("Could not complete this step. Check the details and your choices, then try again.");
  return t("Could not load this section. Check the local service and try again.");
}

export function Problem({ error, retry, hint, title, heading, action = false, children }) {
  const { t, formatError } = useLocale();
  const box = useRef(null);
  useEffect(() => {
    if (error && action && error instanceof Error) box.current?.scrollIntoView({ block: "nearest" });
  }, [error, action]);
  if (!error) return null;
  const described = title && ![401, 403].includes(error.status);
  const message = !hint || [401, 403].includes(error.status) ? reason(error, t, action) : hint;
  return <div className="rv-note danger" role="alert" ref={box}>
    {described ? <>
      <h3 ref={heading} tabIndex={-1}>{title}</h3>
      <div>{message}</div>
    </> : <strong>{message}</strong>}
    <details><summary>{t("Technical details")}</summary><pre>{formatError(error)}</pre></details>
    {(retry || children) && <div className="rv-row">
      {retry && <button type="button" className="button" onClick={retry}>{t("Try again")}</button>}
      {children}
    </div>}
  </div>;
}

export function JumpLink({ target, children, onReveal }) {
  function reveal() {
    if (!target.current) return;
    onReveal?.();
    target.current.focus({ preventScroll: true });
    target.current.scrollIntoView({ block: "start" });
  }
  return <button type="button" className="rv-link" onClick={reveal}>{children}</button>;
}

export function Loading({ children }) {
  const { t } = useLocale();
  return <p className="rv-loading" role="status"><span aria-hidden="true" />{children || t("Loading…")}</p>;
}

export function Empty({ title, children, icon = "chat" }) {
  return <div className="rv-empty">
    <span className="rv-icon"><Icon name={icon} size={23} /></span>
    <h3>{title}</h3>{children}
  </div>;
}

export function QueryState({ query, children }) {
  if (query.loading) return <Loading>{children}</Loading>;
  return <Problem error={query.error} retry={query.retry} />;
}

export function Pager({ data, onChange }) {
  const { t } = useLocale();
  if (!data || data.total <= data.limit) return null;
  const { offset, total, limit } = data;
  return <div className="rv-pager">
    <button type="button" className="button" disabled={!offset} onClick={() => onChange(offset - limit)}>{t("Previous page")}</button>
    <span>{t("{start}–{end} of {total}", { start: offset + 1, end: Math.min(offset + limit, total), total })}</span>
    <button type="button" className="button" disabled={offset + limit >= total} onClick={() => onChange(offset + limit)}>{t("Next page")}</button>
  </div>;
}

export function Search({ value, onChange, label }) {
  const { t } = useLocale();
  return <div className="rv-search">
    <Icon name="search" size={17} />
    <input type="search" value={value} placeholder={label} aria-label={label} maxLength={120} onChange={e => onChange(e.target.value)} />
    {value && <button type="button" className="rv-link" onClick={() => onChange("")}>{t("Clear")}</button>}
  </div>;
}

// Show directional overrides literally so text and file names read in their
// stored order. Keep genuine right-to-left language text as written.
export function visibleText(value) {
  return value?.replace(/[\u202a-\u202e\u2066-\u2069]/g, ch => "\\u" + ch.codePointAt(0).toString(16));
}

// A Codex title can be the entire initial request. Keep the actions in view
// and offer the full text only when it actually wraps past the line limit.
export function SessionTitle({ as: Heading = "h3", children }) {
  const { t } = useLocale();
  const id = useId();
  const title = useRef(null);
  const [expanded, setExpanded] = useState(false);
  const [clipped, setClipped] = useState(false);
  useLayoutEffect(() => {
    if (expanded) return;
    const node = title.current;
    const measure = () => setClipped(node.scrollHeight > node.clientHeight + 1);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [children, expanded]);
  return <div className="rv-session-heading">
    <Heading id={id} ref={title} className={expanded ? undefined : "rv-clamped"}>{visibleText(children)}</Heading>
    {(clipped || expanded) && <button type="button" className="rv-link" aria-expanded={expanded} aria-controls={id}
      onClick={() => setExpanded(!expanded)}>
      {expanded ? t("Collapse title") : t("Show full title")}
    </button>}
  </div>;
}

export function Time({ value, compact = false }) {
  const { locale, date } = useLocale();
  const instant = new Date(value);
  if (!value || !Number.isFinite(instant.valueOf())) return null;
  const now = new Date();
  const today = instant.toDateString() === now.toDateString();
  const calendar = { month: "short", day: "numeric", year: instant.getFullYear() === now.getFullYear() ? undefined : "numeric" };
  const clock = { hour: "2-digit", minute: "2-digit" };
  const formatted = instant.toLocaleString(locale, compact ? (today ? clock : calendar) : { ...calendar, ...clock });
  return <time className="rv-time" dateTime={instant.toISOString()} title={date(value)} aria-label={date(value)}>{formatted}</time>;
}

export function Path({ path }) {
  return <bdi className="rv-path" dir="ltr">{visibleText(path)}</bdi>;
}

export function FolderPath({ path, name = sessionFolderLabels([path])[0] }) {
  const { t } = useLocale();
  if (!name || name === path) return <Path path={path} />;
  return <details className="rv-location">
    <summary title={visibleText(path)} aria-label={t("Full folder path for {name}", { name: visibleText(name) })}>
      <Icon name="folder" size={16} /> <bdi>{visibleText(name)}</bdi>
    </summary>
    <Path path={path} />
  </details>;
}

export function Fact({ label, children }) {
  return <div><dt>{label}</dt><dd>{children}</dd></div>;
}

export function Paths({ paths }) {
  return <ul className="rv-files">{paths.map(path => <li key={path}><Path path={path} /></li>)}</ul>;
}

export function Badge({ tone = "", children }) {
  return <span className={"rv-badge " + tone}>{children}</span>;
}

export function Back({ children, onClick }) {
  return <button type="button" className="rv-link rv-back" onClick={onClick}>
    <Icon name="arrow" size={16} />{children}
  </button>;
}

// Some browsers leave focus on the last button when Tab reaches the end
// of a modal. Keep both directions predictable, including nested dialogs.
function cycleDialogFocus(event) {
  if (event.key !== "Tab" || event.altKey || event.ctrlKey || event.metaKey || event.defaultPrevented) return;
  const dialog = event.currentTarget;
  const controls = [...dialog.querySelectorAll("button, input, select, textarea, summary, a[href], [tabindex]")]
    .filter(node => node.tabIndex >= 0 && !node.matches(":disabled") && node.getClientRects().length);
  const first = controls[0], last = controls.at(-1);
  if (!first) return;
  const atStart = event.target === first || event.target === dialog || event.target === dialog.querySelector("h2");
  if (event.shiftKey ? atStart : event.target === last) {
    event.preventDefault();
    (event.shiftKey ? last : first).focus();
  }
}

export function Dialog({ title, busy = false, wide = false, compact = false, children, footer, cancelLabel }) {
  const { t, locale, selectLocale } = useLocale();
  const { active, close } = useDesk();
  const ref = useRef(null);
  const titleId = useId();
  useLayoutEffect(() => {
    if (!active) return;
    const node = ref.current;
    const previous = document.activeElement;
    node.showModal();
    node.querySelector("h2")?.focus({ preventScroll: true });
    return () => {
      node.close();
      if (previous?.isConnected) previous.focus({ preventScroll: true });
    };
  }, [active]);
  return <dialog className={"rv-dialog" + (wide ? " wide" : compact ? " compact" : "")} ref={ref} aria-labelledby={titleId}
    onKeyDown={cycleDialogFocus}
    onCancel={e => { e.preventDefault(); if (!busy) close(); }}>
    <div className="rv-dialog-top">
      <h2 id={titleId} tabIndex={-1}>{title}</h2>
      <button type="button" className="rv-link" onClick={() => selectLocale(locale === "en" ? "zh-CN" : "en")}>
        {locale === "en" ? "简体中文" : "English"}
      </button>
      <button type="button" className="button rv-square" aria-label={t("Close")} disabled={busy} onClick={close}><Icon name="close" /></button>
    </div>
    <div className="rv-dialog-body">{children}</div>
    {footer && <div className="rv-dialog-actions">
      <button type="button" className="button" disabled={busy} onClick={close}>{cancelLabel || t("Cancel")}</button>
      {footer}
    </div>}
  </dialog>;
}

export function FolderButton({ onPick }) {
  const { t } = useLocale();
  const { token } = useDesk();
  const [busy, setBusy] = useState(false), [failed, setFailed] = useState(false);
  async function pick() {
    setBusy(true);
    setFailed(false);
    try {
      const data = await postJson("/api/insights/pick-directory", {}, token);
      if (data.path) onPick(data.path);
    } catch { setFailed(true); }
    finally { setBusy(false); }
  }
  return <>
    <button type="button" className="button" disabled={busy} onClick={pick}><Icon name="folder" size={16} />
      {busy ? t("Choose a folder in the system dialog…") : t("Choose folder…")}
    </button>
    {failed && <p role="alert" className="rv-warning">{t("The folder picker is unavailable. Paste the full folder path instead.")}</p>}
  </>;
}
