import React, { useEffect, useRef, useState } from "react";
import { LocalizedError } from "../i18n.js";
import { useLocale } from "../LocaleProvider.jsx";
import { api, exportLogText } from "../transport.js";
export function RetainedLogs({ job, stream, token }) {
  const { t, formatError } = useLocale();
  const [page, setPage] = useState(null), [error, setError] = useState(""), [busy, setBusy] = useState(false);
  const generation = useRef(0);
  const [text, setText] = useState(""), [matches, setMatches] = useState(null);
  useEffect(() => { generation.current++; setPage(null); setMatches(null); setText(""); setError(""); setBusy(false);
    return () => { generation.current++; };
  }, [job, stream, token]);
  async function read(cursor = 0) {
    const current = ++generation.current;setBusy(true);setError("");
    try { const value=await api({op:"logs",job_id:job,stream,cursor,limit:8192},token);
      if (current===generation.current) setPage(value);
    } catch(e) {if (current===generation.current) setError(e);}
    finally {if (current===generation.current) setBusy(false);}
  }
  async function download() {
    const current=++generation.current;setBusy(true);setError("");
    try {
      const parts=await exportLogText(job,stream,token,{isCurrent:()=>current===generation.current});
      if (current!==generation.current) return;
      const url=URL.createObjectURL(new Blob(parts,{type:"text/plain;charset=utf-8"}));
      const a=document.createElement("a");a.href=url;a.download=`${job}-${stream}.txt`;a.click();
      setTimeout(()=>URL.revokeObjectURL(url),1000);
    } catch(e) {if(current===generation.current)setError(e);}
    finally {if(current===generation.current)setBusy(false);}
  }
  async function find(append = false) {
    const current = ++generation.current; setBusy(true); setError("");
    let cursor = append ? matches.next_cursor : 0, end = append ? matches.end : null;
    const found = [];
    try {
      let value;
      do {
        value = await api({op:"search_logs", job_id:job, stream, text, cursor, end, limit:20-found.length}, token);
        if (current !== generation.current) return;
        if (!value.complete && value.next_cursor <= cursor) throw new LocalizedError("The log search cursor did not advance.");
        found.push(...value.matches); cursor=value.next_cursor; end=value.end;
      } while (!value.complete && found.length < 20);
      setMatches({...value, matches: append ? [...matches.matches, ...found] : found});
    } catch(e) { if(current===generation.current)setError(e); }
    finally { if(current===generation.current)setBusy(false); }
  }
  return <details className="job-summary"><summary>{t("Browse and export retained logs")}</summary>
    <p className="muted small">{t("Read by original byte offset. Native tasks retain the first 16 MiB and up to four recent segments. Output that has yet to fill a segment appears in the live tail above. UTF-8 exports mark missing ranges.")}</p>
    <button className="button" disabled={busy} onClick={()=>read(0)}>{t("Load retained range")}</button>{" "}
    <button className="button" disabled={busy} onClick={download}>{t("Export retained logs")}</button>
    <form className="log-search" onSubmit={e=>{e.preventDefault();void find();}}>
      <label>{t("Find text in logs")}<input aria-label={t("Find text in logs")} required maxLength={1024} value={text} onChange={e=>{generation.current++;setText(e.target.value);setMatches(null);setBusy(false);setError("");}} placeholder={t("Case-sensitive literal text")} /></label>
      <button className="button" disabled={busy || !text}>{t("Search retained logs")}</button>
    </form>
    {matches && <div aria-label={t("Log search results")}>
      <p className="small">{t("Matches: {length} · Scanned through byte {nextCursor} of {end}", { length: matches.matches.length, nextCursor: matches.next_cursor, end: matches.end })}</p>
      {matches.gaps?.length > 0 && <p className="notice small">{t("Unsearchable gaps in retained logs: {value}.", { value: matches.gaps.map(r=>`${r.from}–${r.to}`).join(", ") })}</p>}
      {matches.matches.map(m=><div key={m.offset}><button className="button" disabled={busy} onClick={()=>read(m.context_from)}>{t("Jump to bytes {offset}–{end}", { offset: m.offset, end: m.end })}</button><pre className="log">{m.text}</pre></div>)}
      {!matches.complete && <button className="button" disabled={busy} onClick={()=>find(true)}>{t("Continue searching")}</button>}
    </div>}
    {error && <p role="alert">{formatError(error)}</p>}
    {page && <>
      <p className="small">{t("Retained range:")}{page.retained_ranges?.map((r,i)=><button className="button" disabled={busy} key={i} onClick={()=>read(r.from)}>{r.from}–{r.to}</button>)}</p>
      {page.skipped && <p className="notice">{t("Original bytes {from}–{to} are outside the retained range.", { from: page.skipped.from, to: page.skipped.to })}</p>}
      <p className="small">{t("Current range: {cursor}–{nextCursor}", { cursor: page.cursor, nextCursor: page.next_cursor })}</p><pre className="log">{page.text || t("No output in this range.")}</pre>
      <button className="button" disabled={busy || page.next_cursor>=page.retained_end} onClick={()=>read(page.next_cursor)}>{t("Next segment")}</button>
    </>}
  </details>;
}
