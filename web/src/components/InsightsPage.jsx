import React, { useCallback, useEffect, useRef, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { Icon } from "./Icons.jsx";
import { PageHeader } from "./PageHeader.jsx";
import { Back, Desk, Loading, Problem, send } from "./improvements/Shared.jsx";
import { Analyze } from "./improvements/Analyze.jsx";
import { Suggestions } from "./improvements/Suggestions.jsx";
import { Changes } from "./improvements/Changes.jsx";
import { Automation } from "./improvements/Automation.jsx";
import { Directories } from "./improvements/Directories.jsx";
import "./InsightsPage.css";

const sections = [
  ["analyze", "Analyze a session", Analyze],
  ["suggestions", "Review suggestions", Suggestions],
  ["changes", "Edit history", Changes],
  ["automation", "Automatic analysis", Automation],
];

function useWorkspace(token, active) {
  const [workspace, setWorkspace] = useState(null);
  const [error, setError] = useState(null);
  const [revision, setRevision] = useState(0);
  const [reload, setReload] = useState(0);
  const refresh = useCallback(() => setReload(n => n + 1), []);
  useEffect(() => {
    if (!active) return;
    const ctrl = new AbortController();
    let timer;
    async function read() {
      let delay = 8000;
      try {
        const data = await send(token, { op: "workspace" }, ctrl.signal);
        if (ctrl.signal.aborted) return;
        setWorkspace(data);
        setError(null);
        setRevision(n => n + 1);
        delay = data.active_distillations || data.running_count ? 1700
          : !data.codex_connected ? 5000 : data.policies.some(p => p.enabled) ? 12000 : 30000;
      } catch (e) {
        if (!ctrl.signal.aborted) setError(e);
      }
      if (!ctrl.signal.aborted) timer = setTimeout(read, delay);
    }
    read();
    window.addEventListener("focus", refresh);
    return () => {
      ctrl.abort();
      clearTimeout(timer);
      window.removeEventListener("focus", refresh);
    };
  }, [token, active, reload, refresh]);
  return { workspace, revision, refresh, error };
}

function Tabs({ tab, go }) {
  const { t } = useLocale();
  function move(event, index) {
    const last = sections.length - 1;
    const next = { ArrowRight: index === last ? 0 : index + 1, ArrowLeft: index ? index - 1 : last, Home: 0, End: last }[event.key];
    if (next == null) return;
    event.preventDefault();
    go(sections[next][0]);
    event.currentTarget.parentNode.children[next].focus();
  }
  return <div className="rv-bar">
    <div className="rv-tabs" role="tablist" aria-label={t("Doc and skill improvements")}>
      {sections.map(([id, label], i) =>
        <button key={id} id={"rv-tab-" + id} type="button" role="tab" aria-controls={"rv-" + id}
          aria-selected={tab === id} tabIndex={tab === id ? 0 : -1}
          onClick={() => go(id)} onKeyDown={event => move(event, i)}>{t(label)}</button>)}
    </div>
  </div>;
}

export default function InsightsPage({ token, active, storage, openPage, openJob }) {
  const { t } = useLocale();
  const { workspace, revision, refresh, error } = useWorkspace(token, active);
  const [view, setView] = useState({ tab: "analyze", analyze: {}, suggestions: {}, changes: {}, automation: {} });
  const [trail, setTrail] = useState([]);
  const [dialogs, setDialogs] = useState([]);
  const [notice, setNotice] = useState(null);
  const [selection, setSelection] = useState([]);
  const top = useRef(null);
  const tab = view.tab;
  const update = patch => setView(prev => ({ ...prev, [tab]: { ...prev[tab], ...patch } }));
  const show = (component, props = {}) => setDialogs(stack => [...stack, { component, props }]);
  const close = () => setDialogs(stack => stack.slice(0, -1));
  const dismiss = () => setDialogs([]);
  const notify = (message, values, suggestion) => {
    setNotice({ message, values, suggestion });
    if (suggestion || React.isValidElement(message)) focusTop();
  };
  const focusTop = (choosingSession = false) => requestAnimationFrame(() => {
    const target = (choosingSession && top.current?.querySelector(".rv-session-list h2")) || top.current;
    target?.focus({ preventScroll: true });
    if (target && (target.getBoundingClientRect().top < 0 || target.getBoundingClientRect().bottom > window.innerHeight))
      target.scrollIntoView({ block: "start" });
  });
  function go(next) {
    if (tab === next && !(next === "analyze" && view.analyze.historyOnly)) return;
    setView(prev => ({ ...prev, tab: next, ...(next === "analyze" && prev.analyze.historyOnly && { analyze: {} }) }));
    setNotice(null);
    setTrail([]);
    refresh();
  }
  function jump(next, options = {}) {
    dismiss();
    setNotice(null);
    const choosingSession = next === "analyze" && !options.historyOnly;
    if (!choosingSession || tab !== "analyze" || view.analyze.historyOnly)
      setTrail(prev => [...prev.slice(-7), { view, y: window.scrollY }]);
    setView(prev => ({ ...prev, tab: next, [next]: options }));
    refresh();
    focusTop(choosingSession);
  }
  function back() {
    const last = trail.at(-1);
    setTrail(stack => stack.slice(0, -1));
    setView(last.view);
    setNotice(null);
    requestAnimationFrame(() => {
      top.current?.focus({ preventScroll: true });
      window.scrollTo(0, last.y);
    });
  }
  const context = { token, workspace, revision, refresh, active, show, close, dismiss, notify, jump,
    openPage, openJob, selection, setSelection, session: view.analyze.session };
  if (!active && !workspace) return null;
  return <Desk.Provider value={context}>
    <div className="rv" hidden={!active}>
      <PageHeader page="insights">
        <button type="button" className="button rv-folders" onClick={() => show(Directories)} disabled={!workspace}>
          <Icon name="folder" size={19} />{t("Manage folders")}
        </button>
      </PageHeader>
      {storage}
      <Tabs tab={tab} go={go} />
      <div className="rv-stack" ref={top} tabIndex={-1}>
        {!!trail.length && <Back onClick={back}>{t("Back to “{section}”", { section: t(trail.at(-1).view.tab === "analyze" && trail.at(-1).view.analyze.historyOnly
          ? "Analysis history" : sections.find(([id]) => id === trail.at(-1).view.tab)[1]) })}</Back>}
        {notice && <div role="status" className="rv-note success rv-between">
          {React.isValidElement(notice.message) ? notice.message : <span>{t(notice.message, notice.values || {})}</span>}
          {notice.suggestion && !(view.suggestions.ids?.length === 1 && view.suggestions.ids.includes(notice.suggestion)) &&
            <button type="button" className="rv-link" onClick={() => jump("suggestions", { ids: [notice.suggestion], reviewed: true })}>
              {t("View this suggestion")}
            </button>}
          <button type="button" className="rv-link" aria-label={t("Dismiss message")} onClick={() => setNotice(null)}><Icon name="close" /></button>
        </div>}
        <Problem error={error} retry={refresh} />
        {!workspace && !error && <Loading>{t("Loading sessions and recent activity…")}</Loading>}
        {sections.map(([id, , Section]) =>
          <div key={id} role="tabpanel" aria-labelledby={"rv-tab-" + id} id={"rv-" + id} hidden={tab !== id}>
            {workspace && tab === id && <Section view={view[id]} update={update} />}
          </div>)}
      </div>
      {workspace && dialogs.map(({ component: Panel, props }, i) => <Panel key={i} {...props} />)}
    </div>
  </Desk.Provider>;
}
