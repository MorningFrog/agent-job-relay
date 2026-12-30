import React, {
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { pathLabelMap, visibleText } from "./paths.js";
import { useLocale } from "./LocaleProvider.jsx";
import {
  consumePanelNavigation,
  subscribePanelNavigation,
} from "./navigation.js";
import { api, mutateTask, searchHistory } from "./transport.js";
import { useTaskStream } from "./useTaskStream.js";
import {
  terminal,
  names,
  allStatuses,
  allTypes,
  taskFilters,
  queueHint,
  taskOrder,
  elapsed,
  command,
  taskTitle,
  taskType,
  submittingSession,
  ruleSummary,
} from "./view.js";
import { emptyAiDraft } from "./ai.js";
import { Icon, Badge } from "./components/Icons.jsx";
import { TaskGroups } from "./components/TaskGroups.jsx";
import { BudgetPanel } from "./components/BudgetPanel.jsx";
import { TaskFilters } from "./components/TaskFilters.jsx";
import { TaskDetail } from "./components/TaskDetail.jsx";
import { PageHeader } from "./components/PageHeader.jsx";
import { RuntimeStatus, StorageNotice } from "./components/RuntimeStatus.jsx";
import { QuotaPage, useQuotaCount } from "./components/QuotaPage.jsx";
import { AiPage } from "./components/AiPage.jsx";
import { useInsightsCount } from "./useInsightsCount.js";
import { SessionsPage } from "./components/SessionsPage.jsx";

function ImprovementsUnavailable({ active, storage }) {
  const { t } = useLocale();
  if (!active) return null;
  function reload() {
    window.history.replaceState({ reopenImprovements: true }, "");
    window.location.reload();
  }
  return <><PageHeader page="insights" />{storage}<div className="error review-load-error" role="alert">
    <div>
      <strong>{t("This page could not load")}</strong>
      <p>{t("Check that Relay is running, then reload the panel.")}</p>
      <p>{t("Submitted tasks will continue.")}</p>
    </div>
    <button type="button" className="button" onClick={reload}>{t("Reload panel")}</button>
  </div></>;
}

// An interrupted download or a panel left open across a runtime update
// must not take down the task manager or replay the last action.
const InsightsPage = React.lazy(() => import("./components/InsightsPage.jsx")
  .catch(() => ({ default: ImprovementsUnavailable })));
const initialNavigation = consumePanelNavigation();
// A fresh credential or task navigation takes precedence and clears this flag.
const reopenImprovements = window.history.state?.reopenImprovements === true;
if (reopenImprovements) window.history.replaceState(null, "");
const compactLayout = matchMedia("(max-width: 1250px)");
const subscribeLayout = (listener) => {
  compactLayout.addEventListener("change", listener);
  return () => compactLayout.removeEventListener("change", listener);
};
export default function App() {
  const { t, date, formatError } = useLocale();
  const compact = useSyncExternalStore(
    subscribeLayout,
    () => compactLayout.matches,
  );
  const [navigation, setNavigation] = useState(initialNavigation);
  const { token } = navigation;
  const [navExpanded, setNavExpanded] = useState(false),
    [navHovered, setNavHovered] = useState(false);
  const navOpen = navExpanded || navHovered;
  const [reviewVisited, setReviewVisited] = useState(reopenImprovements);
  const [reviewReturn, setReviewReturn] = useState(false);
  function navigate(next, fromReview = false) {
    if (next !== page) window.scrollTo(0, 0);
    if (next === "insights") setReviewVisited(true);
    setReviewReturn(fromReview);
    setPage(next);
    setNavExpanded(false);
    setNavHovered(false);
    if (next === "alerts") setTab("events");
  }
  const [selected, setSelected] = useState(initialNavigation.jobId),
    [tab, setTab] = useState("output"),
    [streamName, setStreamName] = useState("stdout"),
    [filter, setFilter] = useState(""),
    [grouped, setGrouped] = useState(false),
    [types, setTypes] = useState(allTypes),
    [statuses, setStatuses] = useState(allStatuses),
    [page, setPage] = useState(reopenImprovements ? "insights" : "tasks"),
    [sessionsConnection, setSessionsConnection] = useState("connecting"),
    [error, setError] = useState(""),
    [busy, setBusy] = useState(false),
    [form, setForm] = useState(null),
    [grace, setGrace] = useState(5),
    [older, setOlder] = useState([]),
    [cursor, setCursor] = useState(null),
    [more, setMore] = useState(true);
  const quotaCount = useQuotaCount(token, page);
  const insightsCount = useInsightsCount(token, page);
  const [session, setSession] = useState(null), [sameChat, setSameChat] = useState(true);
  const [project, setProject] = useState(""), [createdAfter, setCreatedAfter] = useState(""),
    [createdBefore, setCreatedBefore] = useState(""), [searchResult, setSearchResult] = useState(null),
    [searchBusy, setSearchBusy] = useState(false), [searchScanned, setSearchScanned] = useState(0),
    [searchError, setSearchError] = useState("");
  const [aiDraft, setAiDraft] = useState(emptyAiDraft);
  const aiKeyRef = useRef(null);
  const prevToken = useRef(token);
  const returnFocusJob = useRef(null);
  const searchGeneration = useRef(0);
  const advancedFilterCount = Number(Boolean(session)) + Number(Boolean(project)) + Number(Boolean(createdAfter)) + Number(Boolean(createdBefore));
  const filters = taskFilters(types, statuses);
  const searching = Boolean(filter || filters.filtered || advancedFilterCount > 0);
  function clearFilters() {
    setFilter("");
    setTypes(allTypes);
    setStatuses(allStatuses);
    setSession(null);
    setSameChat(true);
    setProject("");
    setCreatedAfter("");
    setCreatedBefore("");
  }
  useEffect(() => {
    if (prevToken.current !== token) {
      prevToken.current = token;
      setAiDraft(emptyAiDraft());
      aiKeyRef.current = null;
    }
  }, [token]);
  const {
    overview,
    detail,
    setDetail,
    connection,
    error: connectionError,
    clearError: clearConnectionError,
  } = useTaskStream(selected, token, navigation);
  const { activeOnly: liveSearch, empty: emptyFilter } = filters;
  const activeSnapshot = liveSearch && JSON.stringify(overview?.active_jobs?.map(j =>
    [j.job_id, j.run_id, j.status, j.cancel_requested]));
  const searchQuery = { text: filter, ...filters.query, cwd: project || null,
    ...(session && { session_key: session.session, same_chat: sameChat }),
    created_after: createdAfter ? new Date(createdAfter).getTime() : null,
    created_before: createdBefore ? new Date(createdBefore).getTime() : null };
  const searchKey = JSON.stringify(searchQuery);
  useEffect(() => {
    const generation = ++searchGeneration.current;
    const controller = new AbortController();
    setSearchResult(old => old?.key === searchKey ? old : null); setSearchError(""); setSearchScanned(0); setSearchBusy(searching && !emptyFilter);
    if (!searching || emptyFilter) return;
    const timer = setTimeout(async () => {
      try {
        const result = await searchHistory(JSON.parse(searchKey), null, token, {
          pageSize: liveSearch ? Infinity : 50,
          send: (body, token) => api(body, token, fetch, controller.signal),
          isCurrent: () => generation === searchGeneration.current && !controller.signal.aborted,
          onProgress: setSearchScanned,
        });
        if (generation === searchGeneration.current && !controller.signal.aborted) setSearchResult({ ...result, key: searchKey });
      } catch (error) { if (generation === searchGeneration.current && !controller.signal.aborted) setSearchError(error); }
      finally { if (generation === searchGeneration.current && !controller.signal.aborted) setSearchBusy(false); }
    }, 250);
    return () => { searchGeneration.current++; clearTimeout(timer); controller.abort(); };
  }, [searchKey, searching, emptyFilter, token, navigation, liveSearch, activeSnapshot]);
  useEffect(
    () =>
      subscribePanelNavigation((next) => {
        setNavigation(next);
        setSelected(next.jobId);
        setDetail(null);
        setForm(null);
        setError("");
        clearFilters();
        setPage("tasks");
        setTab("output");
      }),
    [],
  );
  const selection = useRef(selected);
  selection.current = selected;

  const jobs = [
    ...new Map(
      [
        ...(detail?.job?.job_id === selected ? [detail.job] : []),
        ...older,
        ...(overview?.jobs || []),
        ...(overview?.active_jobs || []),
      ].map((j) => [j.job_id, j]),
    ).values(),
  ].sort(taskOrder);
  // Preserve search matches on long commands while reflecting fresh run states.
  const latest = new Map(jobs.map(j => [j.job_id, j]));
  const displayed = searching ? (searchResult?.key === searchKey ? searchResult.jobs : []).map(j => {
    const current = latest.get(j.job_id);
    return current?.run_id === j.run_id && current.updated_at >= j.updated_at ? current : j;
  }).filter(job => statuses.includes(job.status)).sort(taskOrder) : jobs;
  const folders = pathLabelMap(displayed.map(job => job.cwd));
  const registrations = new Map();
  for (const job of [...jobs, ...displayed]) {
    if (job.session) registrations.set(job.session, { session: job.session, origin: job.origin });
  }
  if (session) registrations.set(session.session, session);
  async function mutate(body) {
    setBusy(true);
    setError("");
    try {
      await mutateTask(body, token, {
        isCurrent: (id) => selection.current === id,
        onRules: (value) => {
          setDetail((d) =>
            d?.job?.job_id === body.job_id ? { ...d, rules: value.rules } : d,
          );
          setForm(null);
        },
      });
      return true;
    } catch (e) {
      setError(e);
      return false;
    } finally {
      setBusy(false);
    }
  }
  function choose(id) {
    setSelected(id);
    if (id !== selected) setDetail(null);
    setForm(null);
    setTab(page === "alerts" ? "events" : "output");
  }
  function closeDetail() {
    returnFocusJob.current = selected;
    setSelected(null);
    setDetail(null);
    setForm(null);
  }
  useEffect(() => {
    if (selected) {
      returnFocusJob.current = null;
      if (!compact) return;
      const row = [...document.querySelectorAll(".task-row[data-job-id]")].find(
        (el) => el.dataset.jobId === selected,
      );
      const target = row || document.getElementById("task-detail");
      const behavior = globalThis.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches ? "auto" : "smooth";
      target?.scrollIntoView?.({ block: "nearest", behavior });
    } else if (returnFocusJob.current) {
      const id = returnFocusJob.current;
      returnFocusJob.current = null;
      const row = [...document.querySelectorAll(".task-row[data-job-id]")].find(
        (el) => el.dataset.jobId === id,
      );
      row?.focus?.({ preventScroll: !compact });
      if (compact) row?.scrollIntoView?.({ block: "nearest" });
    }
  }, [selected, compact]);
  async function loadMore() {
    setBusy(true);
    try {
      const before = cursor ?? overview?.next_cursor;
      const result = await api({ op: "inspect", before, limit: 50 }, token);
      setOlder((old) => [...old, ...result.jobs]);
      setCursor(result.next_cursor);
      setMore(result.jobs.length === 50);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  }
  async function loadSearchMore() {
    const generation = searchGeneration.current;
    setSearchBusy(true); setSearchError("");
    try {
      const result = await searchHistory(searchQuery, searchResult.cursor, token, {
        isCurrent: () => generation === searchGeneration.current,
        onProgress: count => setSearchScanned((searchResult.scanned || 0) + count),
      });
      if (generation === searchGeneration.current) setSearchResult(old => ({ ...result, key: searchKey, jobs: [...old.jobs, ...result.jobs], scanned: old.scanned + result.scanned }));
    } catch (error) { if (generation === searchGeneration.current) setSearchError(error); }
    finally { if (generation === searchGeneration.current) setSearchBusy(false); }
  }
  const recentWorkspaces = [...new Set(jobs.map((j) => j.cwd).filter(Boolean))];
  const selectedInList = displayed.some((j) => j.job_id === selected);
  const detailPanel = (
    <TaskDetail
      selected={selected}
      token={token}
      detail={detail}
      knownJobs={jobs}
      busy={busy}
      tab={tab}
      streamName={streamName}
      form={form}
      grace={grace}
      mutate={mutate}
      setForm={setForm}
      setStreamName={setStreamName}
      setTab={setTab}
      setGrace={setGrace}
      closeDetail={closeDetail}
      onOpenAi={() => navigate("ai")}
      onSelectJob={choose}
      onShowChat={(job) => {
        clearFilters();
        setSession({ session: job.session, origin: job.origin });
        closeDetail();
      }}
    />
  );

  const storage = <StorageNotice capacity={overview?.health?.capacity} />;
  const showImprovements = page === "insights" && !!token;
  return (
    <div className="app">
      <aside
        className={`sidebar ${navOpen ? "expanded" : ""}`}
        aria-label={t("Workspace navigation")}
        onPointerEnter={(e) => {
          if (window.matchMedia("(max-width: 660px)").matches) return;
          if (e.pointerType === "mouse") setNavHovered(true);
        }}
        onPointerLeave={() => setNavHovered(false)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            setNavExpanded(false);
            setNavHovered(false);
            e.currentTarget.querySelector(".nav-toggle")?.focus();
          }
        }}
      >
        <a
          className="brand"
          href="/"
          aria-label={t("AgentJobRelay · Task overview")}
          onClick={(e) => {
            e.preventDefault();
            navigate("tasks");
          }}
        >
          <img src="/icon.svg" alt="" />
          <span>AgentJobRelay</span>
        </a>
        <button
          className="icon-button nav-toggle"
          aria-label={navOpen ? t("Collapse navigation") : t("Expand navigation")}
          aria-expanded={navOpen}
          aria-controls="workspace-nav"
          onClick={() => {
            if (navOpen) {
              setNavExpanded(false);
              setNavHovered(false);
            } else setNavExpanded(true);
          }}
        >
          <Icon name={navOpen ? "close" : "menu"} />
        </button>
        <div className="nav-caption">{t("Workspace")}</div>
        <nav id="workspace-nav" aria-label={t("Workspace")}>
          <button
            aria-label={t("Task overview")}
            aria-current={page === "tasks" ? "page" : undefined}
            className={page === "tasks" ? "selected" : ""}
            onClick={() => navigate("tasks")}
          >
            <Icon name="grid" />
            <span className="nav-label">{t("Task overview")}</span>
            <span className="nav-count">
              {overview?.active_jobs?.length || 0}
            </span>
          </button>
          <button
            aria-label={t("Alerts and events")}
            aria-current={page === "alerts" ? "page" : undefined}
            className={page === "alerts" ? "selected" : ""}
            onClick={() => navigate("alerts")}
          >
            <Icon name="bell" />
            <span className="nav-label">{t("Alerts and events")}</span>
          </button>
          <button aria-label={t("Quota")} aria-current={page === "quota" ? "page" : undefined}
            className={page === "quota" ? "selected" : ""} onClick={() => navigate("quota")}>
            <Icon name="clock" /><span className="nav-label">{t("Quota")}</span>
            {page !== "quota" && quotaCount > 0 && <span className="nav-count">{quotaCount}</span>}
          </button>
          <button
            aria-label={t("Codex sessions")}
            aria-current={page === "sessions" ? "page" : undefined}
            className={page === "sessions" ? "selected" : ""}
            onClick={() => navigate("sessions")}
          >
            <Icon name="chat" />
            <span className="nav-label">{t("Codex sessions")}</span>
          </button>
          <button aria-label={t("AI task delegation")} aria-current={page === "ai" ? "page" : undefined}
            className={page === "ai" ? "selected" : ""} onClick={() => navigate("ai")}>
            <Icon name="terminal" /><span className="nav-label">{t("AI task delegation")}</span>
          </button>
          <button aria-label={t("Doc and skill improvements")} aria-current={page === "insights" ? "page" : undefined}
            className={page === "insights" ? "nav-improvements selected" : "nav-improvements"} onClick={() => navigate("insights")}>
            <Icon name="spark" /><span className="nav-label">{t("Doc and skill improvements")}</span>
            {page !== "insights" && insightsCount > 0 && <span className="nav-count">{insightsCount}</span>}
          </button>
          <button
            aria-label={t("Runtime status")}
            aria-current={page === "runtime" ? "page" : undefined}
            className={page === "runtime" ? "selected" : ""}
            onClick={() => navigate("runtime")}
          >
            <Icon name="pulse" />
            <span className="nav-label">{t("Runtime status")}</span>
          </button>
        </nav>
        <footer>
          <span className={`connection-dot ${connection}`} />
          <span className="connection-text">
            {connection === "connected"
              ? t("Connected to local runtime")
              : connection === "connecting"
                ? t("Connecting…")
                : t("Disconnected")}
          </span>
          <small>v{overview?.health?.version || "—"}</small>
        </footer>
      </aside>
      {navExpanded && compact && (
        <button
          className="nav-backdrop"
          aria-label={t("Collapse navigation")}
          tabIndex={-1}
          onClick={() => setNavExpanded(false)}
        />
      )}

      <main onFocus={() => {
        if (compact && navOpen) {
          setNavExpanded(false);
          setNavHovered(false);
        }
      }}>
        {!showImprovements && <PageHeader
          page={page}
          overview={overview}
          connection={page === "sessions" ? sessionsConnection : connection}
        />}
        {!showImprovements && storage}
        {/* The improvements workspace has its own connection and recovery controls. */}
        {!showImprovements && (error || connectionError) && (
          <div className="error" role="alert">
            <span>{formatError(error || connectionError)}</span>
            <button
              className="icon-button"
              aria-label={t("Dismiss message")}
              onClick={() => {
                setError("");
                clearConnectionError();
              }}
            >
              <Icon name="close" />
            </button>
          </div>
        )}
        {!token && (
          <div className="error">{t("Run the ui command in your terminal to open the local panel with access credentials.")}</div>
        )}
        {page === "alerts" && quotaCount > 0 && <div className="quota-line quota-alert">
          {t("{count} weekly quota reminders", { count: quotaCount })}
          <button className="button" onClick={() => navigate("quota")}>{t("Quota")}</button>
        </div>}
        {reviewReturn && page !== "insights" && <button className="button review-return" onClick={() => navigate("insights")}>
          <Icon name="arrow" size={16}/>{t("Back to doc and skill improvements")}
        </button>}
        {token && reviewVisited && <React.Suspense fallback={showImprovements && <>
          <PageHeader page="insights" />{storage}
          <p role="status">{t("Loading…")}</p>
        </>}>
          <InsightsPage key={token} token={token} active={showImprovements} storage={showImprovements && storage}
            openPage={next => navigate(next, true)}
            openJob={id => { navigate("tasks", true); choose(id); clearFilters(); }} />
        </React.Suspense>}
        {page === "quota" ? (
          <QuotaPage key={token} token={token} navigate={navigate} />
        ) : page === "ai" ? (
          <AiPage openQuota={() => navigate("quota")} key={token} token={token} draft={aiDraft} setDraft={setAiDraft} idempotencyKey={aiKeyRef}
            recentWorkspaces={recentWorkspaces} jobs={jobs}
            openJob={id => { navigate("tasks"); choose(id); clearFilters(); }} />
        ) : page === "insights" ? null : page === "sessions" ? (
          <SessionsPage openQuota={() => navigate("quota")} token={token} onConnection={setSessionsConnection} />
        ) : page === "runtime" ? (
          <RuntimeStatus connection={connection} overview={overview} />
        ) : (
          <>
            <div className={`workspace ${selected ? "with-detail" : ""}`}>
              <section className="panel task-panel">
                <div className="section-heading">
                  <h2>{t("Tasks")}<span className="count">{displayed.length}</span>
                  </h2>
                  <span className="muted small">
                    {date(overview?.sampled_at)}
                  </span>
                </div>
                <BudgetPanel key={token} report={overview?.health?.bounded_queue} token={token} disabled={busy || connection !== "connected"} />
                <details className="history-filters"><summary>{t("Session, directory and dates")}{advancedFilterCount > 0 && <span className="count">{advancedFilterCount}</span>}</summary>
                  <div className="toolbar">
                    <label>{t("Submitting session")}
                      <select value={session?.session || ""} onChange={e => setSession(registrations.get(e.target.value) || null)}>
                        <option value="">{t("All sessions")}</option>
                        {[...registrations.values()].map(item => <option key={item.session} value={item.session}>
                          {submittingSession(item, t)} · {item.session.slice(0, 8)}
                        </option>)}
                      </select>
                    </label>
                    <label>{t("Project directory")}<input aria-label={t("Filter by project directory")} value={project} onChange={e => setProject(e.target.value)} placeholder={t("Directory contains…")} /></label>
                    <label>{t("Created after")}<input aria-label={t("Created after")} type="datetime-local" value={createdAfter} onChange={e => setCreatedAfter(e.target.value)} /></label>
                    <label>{t("Created before")}<input aria-label={t("Created before")} type="datetime-local" value={createdBefore} onChange={e => setCreatedBefore(e.target.value)} /></label>
                  </div>
                </details>
                {session && <div className="history-search-status">
                  <span className="session-selection"><bdi>{submittingSession(session, t)}</bdi>
                    <button className="icon-button" aria-label={t("Clear session filter")} onClick={() => setSession(null)}><Icon name="close" size={13} /></button>
                  </span>
                  <label className="session-scope"><input type="checkbox" checked={sameChat} onChange={e => setSameChat(e.target.checked)} />
                    {t("Include other registrations of this chat")}
                  </label>
                </div>}
                <TaskFilters types={types} setTypes={setTypes} statuses={statuses} setStatuses={setStatuses}>
                  <div className="search">
                    <Icon name="search" />
                    <input
                      aria-label={t("Search tasks")}
                      placeholder={compact ? t("Search tasks") : t("Search tasks, commands, directories or session IDs…")}
                      title={t("Search tasks, commands, directories or session IDs…")}
                      value={filter}
                      onChange={(e) => setFilter(e.target.value)}
                    />
                    {filter && (
                      <button
                        type="button"
                        className="icon-button search-clear"
                        aria-label={t("Clear search")}
                        onClick={() => setFilter("")}
                      >
                        <Icon name="close" size={13} />
                      </button>
                    )}
                  </div>
                </TaskFilters>
                {searching && (
                  <div className="history-search-status task-search-results" role="status">
                    <span className="muted small">
                      {emptyFilter ? t("Select at least one task type and one status.") : <>
                        {liveSearch ? t("Active tasks") : searchBusy ? t("Searching full history, including archives…") : t("Full history search, including archives")}
                        {!searchBusy && t(" · Matches: {count}", { count: displayed.length })}
                        {t(" · Records scanned: {count}", { count: searchScanned })}
                      </>}
                    </span>
                    <button type="button" className="text-action" onClick={clearFilters}>{t("Reset filters")}</button>
                  </div>
                )}
                {searchError && <p className="notice" role="alert">{formatError(searchError)}</p>}
                {page === "alerts" && (
                  <div className="recent-alerts">
                    <h3>{t("Recent alerts")}</h3>
                    {!overview?.recent_alerts?.length && (
                      <p className="muted small">{t("No recent alerts in active storage. Open an archived task to see its full event history.")}</p>
                    )}
                    {overview?.recent_alerts?.map((e) => (
                      <button key={e.event_id} className={selected === e.job_id ? "chosen" : undefined} onClick={() => choose(e.job_id)}>
                        <Icon name="bell" size={16} />
                        <span>
                          <strong>
                            {e.payload?.rule
                              ? ruleSummary(e.payload.rule, t)
                              : t("Rule triggered")}
                          </strong>
                          <small>
                            {e.job_id.slice(0, 8)} · {date(e.at)}
                          </small>
                        </span>
                        <Icon name="arrow" size={14} />
                      </button>
                    ))}
                  </div>
                )}
                {compact && selected && !selectedInList && (
                  <div className="compact-orphan-detail">{detailPanel}</div>
                )}
                <TaskGroups key={JSON.stringify([token, page, searchKey, navigation.jobId])}
                  jobs={displayed} token={token} grouped={grouped} setGrouped={setGrouped}
                  selected={selected} closeDetail={closeDetail} revealInactive={filters.revealInactive}
                  disabled={busy || searchBusy || connection !== "connected"}>
                  {(j, checkbox) => (
                    <>
                      <div className="task-item">
                        {checkbox}
                        <button
                          data-job-id={j.job_id}
                          className={`task-row ${selected === j.job_id ? "chosen" : ""}`}
                          aria-expanded={
                            compact ? selected === j.job_id : undefined
                          }
                          aria-controls={
                            selected === j.job_id ? "task-detail" : undefined
                          }
                          aria-label={`${taskTitle(j, t)} · ${taskType(j, t)} · ${t(names[j.status]) || j.status}${j.cwd ? " · " + visibleText(j.cwd) : ""} · ${submittingSession(j, t)}${queueHint(j, t) ? " · " + queueHint(j, t) : ""}`}
                          onClick={() =>
                            compact && selected === j.job_id
                              ? closeDetail()
                              : choose(j.job_id)
                          }
                        >
                          <span className="task-title">
                            <span className="command-icon">
                              <Icon name="terminal" />
                            </span>
                            <span>
                              <strong title={taskTitle(j, t)}>{taskTitle(j, t)}</strong>
                              {j.command_kind === "remote" && <small title={command(j, t)}>{command(j, t)}</small>}
                              {queueHint(j, t) && <small className="queue-reason">{queueHint(j, t)}</small>}
                              <span className="task-meta">
                                {j.cwd && <small title={visibleText(j.cwd)}><bdi>{visibleText(folders.get(j.cwd))}</bdi></small>}
                                <small>{taskType(j, t)}</small>
                                <code title={j.job_id}>{j.job_id.slice(0, 8)}</code>
                              </span>
                              {!grouped && j.session && <small className="task-origin" title={submittingSession(j, t)}><bdi>{submittingSession(j, t)}</bdi></small>}
                            </span>
                          </span>
                          {j.cancel_requested && !terminal.has(j.status) ? <span className="badge">{t("Stop requested")}</span> : <Badge status={j.status} />}
                          <span className="duration">{elapsed(j, t)}</span>
                          <span className="task-chevron">
                            <Icon name="arrow" size={15} />
                          </span>
                        </button>
                      </div>
                      {compact && selected === j.job_id && detailPanel}
                    </>
                  )}
                </TaskGroups>
                {!emptyFilter && !displayed.length && !searchBusy && !searchError && (
                  <div className="empty">
                    <Icon name="terminal" size={32} />
                    <h3>
                      {searching || jobs.length ? t("No matching tasks") : t("Background tasks will appear here")}
                    </h3>
                    <p>
                      {searching || jobs.length
                        ? t("Try another search term or status.")
                        : t("Submit a task through the plugin or terminal to inspect and manage it here.")}
                    </p>
                  </div>
                )}
                {searching && searchResult?.more && <div className="table-footer"><button className="button" disabled={searchBusy} onClick={loadSearchMore}>{t("Continue searching older tasks")}</button></div>}
                {!searching && jobs.length > 0 && more && (
                  <div className="table-footer">
                    <button
                      className="button"
                      disabled={busy || !overview?.next_cursor}
                      onClick={loadMore}
                    >{t("Load older tasks")}</button>
                  </div>
                )}
              </section>
              {!compact && detailPanel}
            </div>
          </>
        )}
        {page !== "insights" && <div className="bottom-note">
          <Icon name="shield" size={14} />
          <span>{t("Local access only · Status and rules are saved · Tasks continue when this panel closes")}</span>
        </div>}
      </main>
    </div>
  );
}
