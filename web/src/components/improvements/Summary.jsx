import React from "react";
import { pathLabels } from "../../paths.js";
import { useLocale } from "../../LocaleProvider.jsx";
import { Icon } from "../Icons.jsx";
import { Path, visibleText } from "./Shared.jsx";

// A cluster records a normalized prefix, not a replayable command. Skip only
// common launch syntax in the label. Keep the saved text intact in the details.
function commandLabel(prefix = "") {
  const script = prefix.replace(/^(?:\/(?:usr\/)?bin\/)?(?:ba|z|da)?sh -l?c +(?=.)/, "");
  const rest = script.replace(/^export \w+=(?:"[^"\\]*"|'[^']*'|[\w./$-]+); *(?=.)/, "");
  return (rest === script ? "" : "… ") + rest + (Array.from(prefix).length >= 80 ? "…" : "");
}

function revealDetails({ target, currentTarget }) {
  // Nested toggles also reach the group. Only reveal the newly opened row.
  if (target === currentTarget && target.open) target.scrollIntoView({ block: "nearest" });
}

function Group({ icon, label, count, children }) {
  return <details className="rv-group" onToggle={revealDetails}>
    <summary>
      <Icon name={icon} size={18} />
      <span>{label}</span>
      {count && <span className="rv-group-count">{count}</span>}
      <Icon name="arrow" size={16} />
    </summary>
    <div className="rv-group-content">{children}</div>
  </details>;
}

function Activity({ name, count, children }) {
  return <details className="rv-activity-row" onToggle={revealDetails}>
    <summary>
      <bdi dir="ltr">{visibleText(name)}</bdi>
      <span>× {count}</span>
      <Icon name="arrow" size={15} />
    </summary>
    <div className="rv-activity-detail">{children}</div>
  </details>;
}

function Failures({ rows }) {
  const { t } = useLocale();
  const total = rows.reduce((sum, row) => sum + row.count, 0);
  return <Group icon="terminal" label={t("Commands that failed")}
    count={total === 1 ? t("1 failure") : t("{count} failures", { count: total })}>
    <p className="rv-muted">{t("Grouped by the start of each command. Only the first 80 characters are saved.")}</p>
    {rows.map(({ command_prefix, count, last_exit_code }, i) =>
      <Activity key={i} name={commandLabel(command_prefix) || t("Command unavailable")} count={count}>
        {command_prefix && <code dir="ltr">{visibleText(command_prefix)}</code>}
        {last_exit_code != null && <span>{t("Last exit code {code}", { code: last_exit_code })}</span>}
      </Activity>)}
  </Group>;
}

function Files({ rows }) {
  const { t } = useLocale();
  const labels = pathLabels(rows.map(([path]) => path));
  return <Group icon="folder" label={t("File activity")} count={rows.length === 1 ? t("1 file") : t("{count} files", { count: rows.length })}>
    {rows.map(([path, count], i) => <Activity key={path} name={labels[i]} count={count}>
      <Path path={path} />
    </Activity>)}
  </Group>;
}

export function Summary({ row }) {
  const { t, date } = useLocale();
  const { digest: d = {}, metrics: m = {} } = row;
  const failures = d.failure_clusters || [];
  const user = d.user_messages || [], agent = d.agent_messages || [];
  const files = d.top_file_churn || [];
  const jobs = d.relay_jobs;
  const matches = d.steering_matches || [];
  const messages = count => count === 1 ? t("1 message") : t("{count} messages", { count });
  const excerpts = [
    ...user.map(msg => ({ ...msg, speaker: t("You") })),
    ...agent.map(msg => ({ ...msg, speaker: "Codex" })),
  ].sort((a, b) => a.at_ms - b.at_ms);
  return <div className="rv-summary">
    <p className="rv-muted">{m.since
      ? t("Since {date} · New events {count}", { date: date(m.since), count: m.new_items ?? 0 })
      : t("Recent activity ({count})", { count: m.new_items ?? 0 })}
      {m.new_turns > 0 && " · " + (m.new_turns === 1 ? t("1 new turn") : t("{count} new turns", { count: m.new_turns }))}
    </p>
    {m.truncated && <p className="rv-warning">{t("Some activity falls outside the reading limit. This summary covers only part of the session.")}</p>}
    {!!user.length && <div className="rv-latest">
      <strong>{t("Latest saved request")}</strong>
      <blockquote>{user.at(-1).excerpt}</blockquote>
    </div>}
    {!excerpts.length && <p className="rv-muted">{t("No message text was available. Commands and file activity can still inform suggestions.")}</p>}
    <div className="rv-groups">
      {!!failures.length && <Failures rows={failures} />}
      {!!files.length && <Files rows={files} />}
      {!!excerpts.length && <Group icon="chat" label={t("Session excerpts")} count={messages(excerpts.length)}>
        {excerpts.map((x, i) => <div className="rv-excerpt" key={i}>
          <strong>{x.speaker}</strong> <span className="rv-muted">{x.at_ms ? date(x.at_ms) : ""}</span>
          <blockquote>{x.excerpt}</blockquote>
        </div>)}
      </Group>}
      {!!matches.length && <Group icon="search" label={t("Keyword matches")} count={messages(matches.length)}>
        {matches.map((x, i) => <div key={i}><span>{x.patterns?.join(" · ")}</span><blockquote>{x.excerpt}</blockquote></div>)}
      </Group>}
      {jobs && (jobs.completed > 0 || jobs.failed > 0 || jobs.active > 0) && <Group icon="grid" label={t("Relay tasks in this folder and its subfolders")}>
        <p>{t("{completed} completed · {failed} failed · {active} active", jobs)}</p>
        {jobs.failed_samples?.map((job, i) => <div key={i} className="rv-excerpt"><strong>{job.title}</strong><p>{job.detail}</p></div>)}
      </Group>}
      <Group icon="info" label={t("Full summary data and identifiers")}>
        <pre tabIndex={0}>{JSON.stringify({ thread_id: row.thread_id, cwd: row.cwd, trigger_reasons: row.trigger_reasons, metrics: m, digest: d }, null, 2)}</pre>
      </Group>
    </div>
  </div>;
}
