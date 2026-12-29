import React, { useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { digestStatusLabel } from "../../insights.js";
import { api } from "../../transport.js";
import { Icon } from "../Icons.jsx";
import { Back, Empty, Loading, Pager, Path, Problem, QueryState, Search, send, useAction, useDebounced, useDesk, usePage } from "./Shared.jsx";
import { AnalysisCard, AnalysisReview, SessionIdentity, SummaryDialog } from "./Analysis.jsx";

function Shortcuts() {
  const { t } = useLocale();
  const { workspace: w, jump } = useDesk();
  if (!w.pending_count && !w.failed_count && !w.ready_count && !w.active_distillations && !w.running_count) return null;
  return <div className="rv-row rv-shortcuts">
    <strong>{t("Activity and next steps")}</strong>
    {w.active_distillations > 0 && <button className="rv-link" onClick={() => jump("analyze", { allHistory: true, historyOnly: true, analysisStatus: "distilling" })}>
      {t("AI analyses in progress ({count})", { count: w.active_distillations })}
    </button>}
    {w.running_count > 0 && <button className="rv-link" onClick={() => jump("changes", { state: "running" })}>
      {t("Edits in progress ({count})", { count: w.running_count })}
    </button>}
    {w.pending_count > 0 && <button className="rv-link" onClick={() => jump("suggestions", { status: "pending" })}>
      {t("Review suggestions ({count})", { count: w.pending_count })}
    </button>}
    {w.failed_count > 0 && <button className="rv-link rv-warning" onClick={() => jump("changes", { state: "failed" })}>
      {t("Failed edits ({count})", { count: w.failed_count })}
    </button>}
    {w.ready_count > 0 && <button className="rv-link" onClick={() => jump("changes", { state: "ready" })}>
      {t("Ready to merge ({count})", { count: w.ready_count })}
    </button>}
  </div>;
}

function projectName(path) {
  const parts = path.split(/[\\/]+/).filter(Boolean);
  return parts.length > 2 ? "…/" + parts.slice(-2).join("/") : path;
}

function SessionList({ view, update, select, action }) {
  const { t, date } = useLocale();
  const { token, workspace, openPage } = useDesk();
  const { search = "", offset = 0, session } = view;
  const query = useDebounced(search);
  const page = usePage("sessions", { query }, offset, 6);
  const [feedback, setFeedback] = useState(false);
  const reload = useAction();
  function refresh() {
    setFeedback(false);
    reload.run(() => api({ op: "codex_session_refresh" }, token), () => setFeedback(true));
  }
  const rows = page.data?.items || [];
  const connected = workspace.codex_connected;
  const setSearch = value => update({ search: value, offset: 0 });
  return <section className="rv-session-list rv-stack">
    <div className="rv-between">
      <h2>{t("Choose a Codex session")}</h2>
      <button className="rv-link" onClick={refresh} disabled={reload.busy}>
        {reload.busy ? t("Refreshing…") : t("Refresh sessions")}
      </button>
    </div>
    <Search value={search} onChange={setSearch} label={t("Title or project")} />
    {!connected && <div className="rv-note warn">
      <strong>{t("Codex is not connected")}</strong>
      <p>{t("Make sure Codex is installed and signed in on this computer. Refresh sessions when ready. Saved summaries are still available.")}</p>
      <button type="button" className="rv-link" onClick={() => openPage("sessions")}>{t("Check Codex connection")}</button>
    </div>}
    <Problem error={reload.error} action retry={refresh} />
    {feedback && <span role="status" className="rv-muted">{t("Session refresh requested. New sessions may take a moment to appear.")}</span>}
    <QueryState query={page}>{t("Looking for local Codex sessions…")}</QueryState>
    {query !== search ? <Loading>{t("Searching…")}</Loading> : rows.length > 0
      ? <div className="rv-sessions">
        {rows.map(row => <button key={row.thread_id} type="button" className="rv-session"
          aria-pressed={session?.thread_id === row.thread_id} disabled={action.busy} title={[row.name, row.cwd].filter(Boolean).join(" · ")} onClick={() => select(row)}>
          <span className="rv-session-title">{row.name?.trim() || t("Untitled session")}</span>
          <span className="rv-time">{date(row.updated_at)}</span>
          <span className="rv-session-project" title={row.cwd}>{row.cwd ? projectName(row.cwd) : t("No project folder reported")}</span>
          <Icon name={session?.thread_id === row.thread_id ? "check" : "arrow"} size={17} />
        </button>)}
      </div>
      : page.data && connected && (query
        ? <Empty title={t("No matching sessions")}>
          <p>{t("Try part of the title or the project folder name.")}</p>
          <button className="button" onClick={() => setSearch("")}>{t("Clear search")}</button>
        </Empty>
        : <Empty title={t("No sessions yet")}>
          <p>{t("Start a local Codex chat, send a message and refresh the list here.")}</p>
          <button className="rv-link" onClick={() => openPage("sessions")}>{t("Check Codex connection")}</button>
        </Empty>)}
    <Pager data={page.data} onChange={offset => update({ offset })} />
  </section>;
}

function SessionActions({ view, change, action, selectRef, update }) {
  const { t } = useLocale();
  const { token, workspace, show, openPage } = useDesk();
  const { session } = view;
  const [scanningAI, setScanningAI] = useState(false);
  function scan(withAI) {
    if (!session?.thread_id || action.busy || !workspace.codex_connected) return;
    setScanningAI(withAI);
    update({ noActivity: false, historyOffset: 0, allHistory: false, analysisStatus: "" });
    action.run(async () => {
      const data = await send(token, { op: "scan", thread_id: session.thread_id });
      const id = data.digests[0]?.digest_id || data.previous_digest_id;
      if (!id) return null;
      const previous = data.outcome === "no_new_activity";
      if (!withAI) return { id, previous };
      const page = await send(token, { op: "browse", page: { section: "analyses", id }, limit: 1 });
      return { id, previous, row: page.items[0] };
    }, result => {
      if (!result) { update({ noActivity: true }); return; }
      if (result.row && result.row.status !== "distilling") show(AnalysisReview, result);
      else show(SummaryDialog, result);
    });
  }
  const local = t("Create local summary");
  const ai = t("Generate suggestions with AI…");
  // Keep keyboard focus on the invoking button during the local scan. A native
  // disabled attribute would move focus to the document before the dialog opens.
  const scanControl = { disabled: !workspace.codex_connected, "aria-disabled": action.busy || !workspace.codex_connected };
  return <section className="rv-session-actions rv-stack" ref={selectRef} tabIndex={-1}>
    {session ? <>
      <div className="rv-between"><h2>{t("Selected session")}</h2>
        <Back onClick={change}>{t("Change session")}</Back>
      </div>
      <SessionIdentity row={session} />
    </> : <div className="rv-start">
      <span className="rv-icon"><Icon name="chat" size={23} /></span>
      <h2>{t("Choose a session to get started")}</h2>
      <p>{t("Try one where you had to explain a project rule twice or correct the same command.")}</p>
    </div>}
    <div className="rv-action-options">
      <div className="rv-action-option">
        <div className="rv-action-symbol"><Icon name="shield" size={21} /></div>
        <div className="rv-stack tight">
          {session ? <button type="button" className="button" {...scanControl} onClick={() => scan(false)}>{local}</button> : <h3>{local}</h3>}
          <p>{t("See recent excerpts, failed commands and project activity since the last manual summary. Stays on this device. No AI or quota used.")}</p>
        </div>
      </div>
      <div className="rv-action-option ai">
        <div className="rv-action-symbol"><Icon name="spark" size={21} /></div>
        <div className="rv-stack tight">
          {session ? <button type="button" className="button primary" {...scanControl} onClick={() => scan(true)}>{ai}</button> : <h3>{ai}</h3>}
          <p>{t("A local summary is prepared for you. Review the material and model before sending. AI may use account quota.")}</p>
        </div>
      </div>
    </div>
    <p className="rv-safety"><Icon name="shield" size={17} />{t("Neither option edits project files. You approve edits separately.")}</p>
    {session && !workspace.codex_connected && <button className="rv-link" onClick={() => openPage("sessions")}>{t("Connect Codex to read this session")}</button>}
    {action.busy && <Loading>{scanningAI ? t("Preparing the summary locally…") : t("Reading the selected session…")}</Loading>}
    <Problem error={action.error} action>
      <button className="button" onClick={() => openPage("sessions")}>{t("Check Codex connection")}</button>
      <button className="button" onClick={change}>{t("Change session")}</button>
    </Problem>
    {view.noActivity && <div role="status" className="rv-note">{t("No readable activity yet. Send a message in Codex or choose another session. No AI request was sent.")}</div>}
    <details><summary>{t("What does a local summary include?")}</summary>
      <p>{t("Up to the latest 8 turns, with selected message excerpts, command and tool activity, file names, document counts and recent Relay task details from the same folder and subfolders. A recognizable project is added to Manage folders automatically.")}</p>
    </details>
  </section>;
}

function History({ view, update }) {
  const { t } = useLocale();
  const { refresh } = useDesk();
  const { session, historyOffset = 0, allHistory, historyOnly, analysisStatus = "" } = view;
  const page = usePage("analyses", { thread_id: allHistory ? undefined : session?.thread_id, status: analysisStatus || undefined }, historyOffset, 5);
  if (!page.error && !page.data?.total && !session && !page.loading && !historyOnly && !analysisStatus) return null;
  return <section className="rv-panel rv-stack">
    <div className="rv-between">
      <h2>{t("Analysis history")}</h2>
      <div className="rv-row">
        {session && <select value={allHistory ? "all" : "one"} aria-label={t("Analysis history")}
          onChange={e => update({ allHistory: e.target.value === "all", historyOffset: 0 })}>
          <option value="one">{t("Selected session")}</option>
          <option value="all">{t("All sessions")}</option>
        </select>}
        {(analysisStatus || page.data?.total > 0) && <select value={analysisStatus} aria-label={t("Analysis status")}
          onChange={e => update({ analysisStatus: e.target.value, historyOffset: 0 })}>
          <option value="">{t("All statuses")}</option>
          {["created", "distilling", "distilled", "distill_failed", "skipped_quota", "skipped_budget"].map(k =>
            <option key={k} value={k}>{digestStatusLabel(k, t)}</option>)}
        </select>}
        <button type="button" className="rv-link" onClick={refresh}>{t("Refresh")}</button>
      </div>
    </div>
    <QueryState query={page} />
    {page.data?.items.map(row => <AnalysisCard key={row.id} row={row} />)}
    {page.data && !page.data.total && (analysisStatus ? <div className="rv-row">
      <span>{t("No analyses match this status.")}</span>
      <button type="button" className="rv-link" onClick={() => update({ analysisStatus: "", historyOffset: 0 })}>
        {t("Show all analyses")}
      </button>
    </div> : <p className="rv-muted">{historyOnly ? t("No analyses yet. Results from enabled rules and manual summaries will appear here.")
      : t("No analyses for this session yet. Create a local summary or review the material for AI above.")}</p>)}
    <Pager data={page.data} onChange={historyOffset => update({ historyOffset })} />
  </section>;
}

export function Analyze({ view, update }) {
  const selectRef = useRef(null);
  const list = useRef(null);
  const action = useAction();
  function select(session) {
    action.clear();
    update({ session, noActivity: false, historyOffset: 0, allHistory: false, analysisStatus: "" });
    requestAnimationFrame(() => {
      const node = selectRef.current;
      node?.focus({ preventScroll: true });
      if (node && (node.getBoundingClientRect().top < 0 || node.getBoundingClientRect().bottom > window.innerHeight))
        node.scrollIntoView({ block: "start" });
    });
  }
  function change() {
    if (action.busy) return;
    action.clear();
    update({ session: null, noActivity: false, historyOffset: 0 });
    requestAnimationFrame(() => list.current?.querySelector("input")?.focus());
  }
  if (view.historyOnly) return <History view={view} update={update} />;
  return <div className="rv-stack">
    <Shortcuts />
    <div ref={list} className={"rv-picker" + (view.session ? " has-session" : "")}>
      <SessionList view={view} update={update} select={select} action={action} />
      <SessionActions view={view} update={update} change={change} action={action} selectRef={selectRef} />
    </div>
    <History view={view} update={update} />
  </div>;
}
