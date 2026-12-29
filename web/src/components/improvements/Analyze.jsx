import React, { useId, useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { digestStatusLabel, sessionFolderLabels } from "../../insights.js";
import { api } from "../../transport.js";
import { Icon } from "../Icons.jsx";
import { Back, Empty, Fact, Loading, Pager, Problem, QueryState, Search, Time, send, useAction, useDebounced, useDesk, usePage, visibleText } from "./Shared.jsx";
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

function SessionList({ view, update, select, action }) {
  const { t } = useLocale();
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
  const projects = sessionFolderLabels(rows.map(row => row.cwd));
  const connected = workspace.codex_connected;
  const setSearch = value => update({ search: value, offset: 0 });
  return <section className="rv-session-list rv-stack">
    <div className="rv-between">
      <h2 tabIndex={-1}>{t("Choose a Codex session")}</h2>
      <button className="rv-link rv-session-refresh" onClick={refresh} disabled={reload.busy}
        aria-label={reload.busy ? t("Refreshing…") : t("Refresh sessions")} title={t("Refresh sessions")}>
        <Icon name="refresh" size={20} />
        <span>{reload.busy ? t("Refreshing…") : t("Refresh sessions")}</span>
      </button>
    </div>
    <p className="rv-mobile-intro">{t("Turn corrections from a chat into suggestions for your docs or skills.")}</p>
    <Search value={search} onChange={setSearch} label={t("Title or project")} />
    {!connected && <div className="rv-note warn">
      <strong>{t("Codex is not connected")}</strong>
      <p>{t("Install or sign in to Codex on this device, then refresh sessions.")}</p>
      <button type="button" className="rv-link" onClick={() => openPage("sessions")}>{t("Check Codex connection")}</button>
    </div>}
    <Problem error={reload.error} action retry={refresh} />
    {feedback && <span role="status" className="rv-muted">{t("Session refresh requested. New sessions may take a moment to appear.")}</span>}
    <QueryState query={page}>{t("Looking for local Codex sessions…")}</QueryState>
    {query !== search ? <Loading>{t("Searching…")}</Loading> : rows.length > 0
      ? <div className="rv-sessions">
        {rows.map((row, i) => <button key={row.thread_id} type="button" className="rv-session"
          aria-pressed={session?.thread_id === row.thread_id} disabled={action.busy} title={[row.name, visibleText(row.cwd)].filter(Boolean).join(" · ")} onClick={() => select(row)}>
          <span className="rv-session-title">{row.name?.trim() || t("Untitled session")}</span>
          <span className="rv-session-project"><Icon name="folder" size={16} />
            <bdi>{visibleText(projects[i]) || t("No project folder reported")}</bdi>
          </span>
          <Time value={row.updated_at} compact />
          {session?.thread_id === row.thread_id && <Icon name="check" size={19} />}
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

function SessionExample() {
  const { t } = useLocale();
  return <div className="rv-start">
    <svg className="rv-example" aria-hidden="true" viewBox="0 0 220 144" fill="none" strokeLinecap="round" strokeLinejoin="round">
      <ellipse cx="110" cy="73" rx="101" ry="69" fill="#f1efff" />
      <g transform="rotate(8 140 70)" stroke="#8273d9" strokeWidth="2.4">
        <path d="M110 19h42l22 22v72a9 9 0 0 1-9 9h-55a9 9 0 0 1-9-9V28a9 9 0 0 1 9-9Z" fill="white" />
        <path d="M152 19v16q0 6 6 6h16Z" fill="#d7d1fc" />
        <path d="M117 56h39m-39 13h39m-39 13h24m-24 13h14" stroke="#c1bbf0" strokeWidth="4" />
      </g>
      <g transform="rotate(-6 70 80)">
        <path d="M41 54h54a13 13 0 0 1 13 13v29a13 13 0 0 1-13 13H61l-19 13v-13a13 13 0 0 1-14-13V67a13 13 0 0 1 13-13Z" fill="#6956d2" />
        <path d="M45 75h45M45 88h28" stroke="white" strokeWidth="4" />
      </g>
      <circle cx="164" cy="110" r="20" fill="#198163" stroke="#fafaff" strokeWidth="4"/>
      <path d="m156 110 5 5 10-11" stroke="white" strokeWidth="3.5"/>
      <path d="M53 24v12m-6-6h12m131 31v8m-4-4h8" stroke="#9586e4" strokeWidth="3"/>
    </svg>
    <h2>{t("Turn repeated reminders into project guidance")}</h2>
    <p>{t("For example, AI can suggest adding the right test command to AGENTS.md.")}</p>
    <p className="rv-safety"><Icon name="shield" size={19} />{t("You decide whether to edit files.")}</p>
  </div>;
}

function SessionActions({ view, change, action, selectRef, update }) {
  const { t } = useLocale();
  const { token, workspace, show, openPage } = useDesk();
  const { session } = view;
  const [scanningAI, setScanningAI] = useState(false);
  const introId = useId();
  if (!session) return <SessionExample />;
  function scan(withAI) {
    if (!session?.thread_id || action.busy || !workspace.codex_connected) return;
    setScanningAI(withAI);
    update({ noActivity: false, historyOffset: 0, allHistory: false, analysisStatus: "" });
    action.run(async () => {
      const data = await send(token, { op: "scan", thread_id: session.thread_id });
      const id = data.digests[0]?.digest_id || data.previous_digest_id;
      if (!id) return null;
      const previous = data.outcome === "no_new_activity";
      if (!withAI) return { id, previous, summaryFirst: true };
      const page = await send(token, { op: "browse", page: { section: "analyses", id }, limit: 1 });
      return { id, previous, row: page.items[0] };
    }, result => {
      if (!result) { update({ noActivity: true }); return; }
      if (result.row && !result.row.automatic_pending && result.row.status !== "distilling") show(AnalysisReview, result);
      else show(SummaryDialog, result);
    });
  }
  const local = t("Create local summary");
  const ai = t("Generate suggestions with AI…");
  // Keep keyboard focus on the invoking button during the local scan. A native
  // disabled attribute would move focus to the document before the dialog opens.
  const scanControl = { disabled: !workspace.codex_connected, "aria-disabled": action.busy || !workspace.codex_connected };
  return <section className="rv-session-actions rv-stack" ref={selectRef} aria-label={t("Selected session")} tabIndex={-1}>
    <div className="rv-between">
      <h2>{t("Selected session")}</h2>
      <Back onClick={change}>{t("Change session")}</Back>
    </div>
    <SessionIdentity row={session} compact />
    <div className="rv-action-options">
      <button type="button" className="rv-action-option local" {...scanControl} onClick={() => scan(false)}
        aria-label={local} aria-describedby={introId + "-local"}>
        <Icon name="shield" size={25} />
        <span><strong>{local}</strong>
          <span id={introId + "-local"}>{t("See recent activity without using AI quota.")}</span>
        </span>
        <Icon name="arrow" size={20} />
      </button>
      <button type="button" className="rv-action-option ai" {...scanControl} onClick={() => scan(true)}
        aria-label={ai} aria-describedby={introId + "-ai"}>
        <Icon name="spark" size={25} />
        <span><strong>{ai}</strong>
          <span id={introId + "-ai"}>{t("Check what to send before using any quota.")}</span>
        </span>
        <Icon name="arrow" size={20} />
      </button>
    </div>
    <p className="rv-safety"><Icon name="check" size={19} />{t("Neither option edits project files.")}</p>
    {!workspace.codex_connected && <button className="rv-link" onClick={() => openPage("sessions")}>{t("Connect Codex to read this session")}</button>}
    {action.busy && <Loading>{scanningAI ? t("Preparing the summary locally…") : t("Reading the selected session…")}</Loading>}
    <Problem error={action.error} action>
      <button className="button" onClick={() => openPage("sessions")}>{t("Check Codex connection")}</button>
      <button className="button" onClick={change}>{t("Change session")}</button>
    </Problem>
    {view.noActivity && <div role="status" className="rv-note">
      <p>{t("No readable activity yet. Send a message in Codex or choose another session.")}</p>
      {scanningAI && <strong>{t("Nothing was sent to AI.")}</strong>}
    </div>}
    <details className="rv-summary-help"><summary>{t("What does a local summary include?")}</summary>
      <dl className="rv-facts">
        <Fact label={t("Time range")}>{t("New activity since your last manual summary, up to 8 recent turns.")}</Fact>
        <Fact label={t("Session data")}>{t("Message excerpts, commands, tools used, file activity and document counts.")}</Fact>
        <Fact label={t("Related tasks")}>{t("Recent Relay tasks in the session folder and its subfolders.")}</Fact>
        <Fact label={t("Project folder")}>{t("Recognized projects appear in Manage folders.")}</Fact>
      </dl>
    </details>
  </section>;
}

function History({ view, update }) {
  const { t } = useLocale();
  const { refresh } = useDesk();
  const { session, historyOffset = 0, allHistory, historyOnly, analysisStatus = "" } = view;
  const page = usePage("analyses", { thread_id: allHistory ? undefined : session?.thread_id, status: analysisStatus || undefined }, historyOffset, 5);
  if (!page.error && !page.data?.total && !page.loading && !historyOnly && !analysisStatus && !allHistory) {
    if (!session) return null;
    return <button className="rv-link" onClick={() => update({ allHistory: true, historyOffset: 0 })}>{t("Show all analyses")}</button>;
  }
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
    </div> : <p className="rv-muted">{t("No analyses yet. Results from enabled rules and manual summaries will appear here.")}</p>)}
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
