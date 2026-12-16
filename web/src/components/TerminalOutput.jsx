import React, { useEffect, useRef, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { AiResult } from "./AiResult.jsx";
import { RetainedLogs } from "./RetainedLogs.jsx";
import { Icon } from "./Icons.jsx";
import { age, isWorkflow } from "../view.js";

export function TerminalOutput({ job, observation, streamName, setStreamName, token, active, onOpenAi }) {
  const { t } = useLocale();
  const [follow, setFollow] = useState(true);
  const output = useRef(null);
  const stream = observation?.[streamName];
  const text = stream?.text || (job.status === "queued" ? (job.run?.started_at ? t("Waiting for observation to resume. The remote task may still be running.") : t("The task is queued and the runner has yet to start. Queue time is excluded from the run timeout.")) : isWorkflow(job.command?.kind)
    ? t("This observation has no terminal logs. See workflow and steps in Progress.")
    : active ? t("Waiting for output…") : t("No {streamName} output in this view.", { streamName }));
  useEffect(() => {
    if (follow && output.current) output.current.scrollTop = output.current.scrollHeight;
  }, [text, follow, streamName]);
  return <div className="output-view">
    {job.ai && <AiResult key={job.run_id} job={job} token={token} onOpenAi={onOpenAi} />}
    <div className={`terminal-frame${job.ai?.result && !active ? " ai-complete" : ""}`}>
      <div className="output-toolbar">
        <div className="stream-picker" role="group" aria-label={t("Output stream")}>
          <Icon name="terminal" size={14} />
          {["stdout", "stderr"].map(name => <button type="button" key={name}
            aria-pressed={streamName === name} className={streamName === name ? "selected" : ""}
            onClick={() => setStreamName(name)}>{name}</button>)}
        </div>
        <button type="button" className={`follow-output ${follow ? "following" : ""}`}
          aria-pressed={follow} onClick={() => setFollow(!follow)}>{follow ? t("Following output") : t("Resume following")}</button>
      </div>
      <pre ref={output} className="log terminal-log" tabIndex={0} aria-label={t("{streamName} terminal output", { streamName })}
        onScroll={event => { const el = event.currentTarget;
          if (el.scrollHeight - el.scrollTop - el.clientHeight > 24) setFollow(false);
        }}>{text}</pre>
      <div className="terminal-footer"><span>{t("Bytes: {value}", { value: stream?.total_bytes || 0 })}</span>
        <span>{t("Latest output: {lastOutputAt}", { lastOutputAt: age(stream?.last_output_at, t) })}</span></div>
    </div>
    {stream?.truncated && <p className="output-note">{t("Showing the last 64 KiB. Browse retained ranges for earlier output.")}</p>}
    <RetainedLogs job={job.job_id} stream={streamName} token={token} />
  </div>;
}
