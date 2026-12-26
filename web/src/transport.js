import { LocalizedError } from "./i18n.js";

const MAX_FRAME = 4 * 1024 * 1024;

export async function api(body, token, request = fetch, signal) {
  return postJson("/api/request", body, token, request, signal);
}

export async function postJson(path, body, token, request = fetch, signal) {
  const response = await request(path, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${token}`,
    },
    body: JSON.stringify(body),
    signal,
  });
  const value = await response.json();
  if (!response.ok) {
    const error = value.error ? new Error(value.error) : new LocalizedError("Request failed ({status})", { status: response.status });
    error.status = response.status;
    throw error;
  }
  return value;
}

// A search page can contain no matches while still having unscanned history.
// Continue bounded server pages until a useful result page or the true end.
export async function searchHistory(query, before, token, { send = api, isCurrent = () => true, onProgress = () => {}, pageSize = 50 } = {}) {
  const jobs = [];
  let scanned = 0, cursor = before ?? null, more = true;
  while (more && jobs.length < pageSize) {
    if (!isCurrent()) throw new LocalizedError("Search cancelled.");
    const value = await send({ op: "search", query, before: cursor, limit: Math.min(100, pageSize - jobs.length) }, token);
    if (!isCurrent()) throw new LocalizedError("Search cancelled.");
    more = value.has_more;
    const next = value.next_cursor;
    if (more && (!Number.isSafeInteger(next) || next <= 0 || (cursor != null && next >= cursor))) throw new LocalizedError("The history search cursor did not advance.");
    jobs.push(...value.jobs);
    scanned += value.scanned;
    cursor = next;
    onProgress(scanned);
  }
  return { jobs, cursor, more, scanned };
}

export async function mutateTask(
  body,
  token,
  { send = api, isCurrent = () => true, onRules = () => {} } = {},
) {
  const value = await send(body, token);
  // A response to task A must not replace task B's rules or close B's form.
  if (body.op === "monitor" && isCurrent(body.job_id)) onRules(value);
  return value;
}

async function openEvents(query, token, signal, receive, request) {
  const response = await request(`/api/events${query}`, {
    headers: { Authorization: `Bearer ${token}` },
    signal,
  });
  if (!response.ok) {
    const error = response.status === 401
      ? new LocalizedError("Access credentials expired. Run ui in your terminal to reopen the panel.")
      : new LocalizedError("Connection failed ({status})", { status: response.status });
    if (response.status === 401) error.name = "AuthError";
    throw error;
  }
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  try {
    while (!signal.aborted) {
      const { done, value } = await reader.read();
      if (done) throw new LocalizedError("Connection closed. Reconnecting…");
      buffer += decoder.decode(value, { stream: true });
      let boundary;
      while ((boundary = /\r?\n\r?\n/.exec(buffer))) {
        const frame = buffer.slice(0, boundary.index);
        buffer = buffer.slice(boundary.index + boundary[0].length);
        if (frame.length > MAX_FRAME) throw new LocalizedError("Task update exceeded the size limit.");
        const data = frame
          .split(/\r?\n/)
          .filter((line) => line.startsWith("data:"))
          .map((line) => line.slice(5).replace(/^ /, ""))
          .join("\n");
        if (data && !signal.aborted) receive(JSON.parse(data));
      }
      if (buffer.length > MAX_FRAME) throw new LocalizedError("Task update exceeded the size limit.");
    }
  } finally {
    await reader.cancel().catch(() => {});
  }
}

export async function streamTask(job, token, signal, receive, request = fetch) {
  const query = job ? `?job_id=${encodeURIComponent(job)}` : "";
  return openEvents(query, token, signal, receive, request);
}

export async function streamSessions(thread, token, signal, receive, request = fetch) {
  const query = thread
    ? `?sessions=true&thread_id=${encodeURIComponent(thread)}`
    : "?sessions=true";
  return openEvents(query, token, signal, receive, request);
}

export function observeTask({
  job,
  token,
  onSample,
  onConnection,
  onError,
  document = globalThis.document,
  open = streamTask,
  schedule = setTimeout,
  unschedule = clearTimeout,
}) {
  let controller;
  let timer;
  let disposed = false;
  let retry = 2500;
  async function connect() {
    if (disposed || document?.hidden || !token) return;
    const active = new AbortController();
    controller = active;
    onConnection("connecting");
    const current = () =>
      !disposed && !active.signal.aborted && controller === active;
    try {
      await open(job, token, active.signal, (value) => {
        if (!current()) return;
        if (value.error) {
          onError(value.error);
          return;
        }
        retry = 2500;
        onError("");
        onConnection("connected");
        onSample(value);
      });
    } catch (error) {
      if (!current() || error.name === "AbortError") return;
      onConnection("disconnected");
      onError(error instanceof LocalizedError ? error : error.message);
      if (error.name !== "AuthError") {
        timer = schedule(connect, retry);
        retry = Math.min(30000, retry * 2);
      }
    }
  }
  function visibility() {
    unschedule(timer);
    controller?.abort();
    if (!document.hidden) void connect();
  }
  document?.addEventListener("visibilitychange", visibility);
  void connect();
  return () => {
    disposed = true;
    unschedule(timer);
    controller?.abort();
    document?.removeEventListener("visibilitychange", visibility);
  };
}

// Explicit export reads one bounded snapshot; it never waits for future output.
export async function exportLogText(job, stream, token, { send = api, isCurrent = () => true } = {}) {
  let page = await send({ op: "logs", job_id: job, stream, cursor: 0, limit: 65536 }, token);
  const end = page.retained_end;
  if (!Number.isSafeInteger(end) || end < 0) throw new LocalizedError("This runtime does not support retained log export. Update it and try again.");
  let cursor = 0;
  const parts = [];
  for (let count = 0; count < 512; count++) {
    if (!isCurrent()) throw new LocalizedError("Task changed. Export stopped.");
    const actual = page.cursor, next = page.next_cursor;
    if (!Number.isSafeInteger(actual) || actual < cursor || !Number.isSafeInteger(next)) throw new LocalizedError("Invalid log cursor.");
    if (actual > cursor) parts.push(`\n[AgentJobRelay missing bytes ${cursor}..${Math.min(actual, end)}]\n`);
    if (actual >= end) return parts;
    cursor = actual;
    if (next <= actual) throw new LocalizedError("The log cursor did not advance. Reopen the retained range.");
    if (next <= end) { parts.push(page.text); cursor = next; }
    const from = next > end ? actual : cursor;
    if (cursor >= end) return parts;
    page = await send({ op: "logs", job_id: job, stream, cursor: from, limit: Math.min(65536, end - from) }, token);
  }
  throw new LocalizedError("Export exceeded the read limit.");
}
