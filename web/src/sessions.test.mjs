import assert from "node:assert/strict";
import test from "node:test";
import { fileURLToPath } from "node:url";
import React from "react";
import { renderToStaticMarkup as renderMarkup } from "react-dom/server";
import { createServer } from "vite";
import { translator } from "./i18n.js";
import { streamSessions } from "./transport.js";
import { filterSessions, bulkTargets, windowLabel } from "./view.js";

const server = await createServer({
  root: fileURLToPath(new URL("../", import.meta.url)),
  server: { middlewareMode: true, ws: false, watch: null },
  appType: "custom",
});
test.after(() => server.close());
const { LocaleProvider } = await server.ssrLoadModule("/src/LocaleProvider.jsx");
const chinese = translator("zh-CN");
const renderToStaticMarkup = (element, initialLocale = "zh-CN") =>
  renderMarkup(React.createElement(LocaleProvider, { initialLocale }, element));
const { SessionsPage } = await server.ssrLoadModule(
  "/src/components/SessionsPage.jsx",
);
const { QuotaPanel } = await server.ssrLoadModule("/src/components/QuotaPanel.jsx");
const { QuotaCard, QuotaSettings } = await server.ssrLoadModule("/src/components/QuotaPage.jsx");
const { SessionDetail } = await server.ssrLoadModule("/src/components/SessionDetail.jsx");
const { PageHeader } = await server.ssrLoadModule("/src/components/PageHeader.jsx");

const session = (over = {}) => ({
  thread_id: "t1", name: "重构调度器", cwd: "/work/relay", source: "vscode",
  originator: "Codex Desktop", mode: "normal", state: "usage_limited",
  auto_resume: false, policy_source: "inherited", updated_at: 1796111954000,
  created_at: 1795939730000, ...over,
});

test("session filters combine state, mode and workspace without mutating input", () => {
  const sessions = [
    session(),
    session({ thread_id: "t2", state: "completed", mode: "goal", source: "cli", originator: "codex_cli_rs", cwd: "/work/other" }),
    session({ thread_id: "t3", state: "running", cwd: "/Work/Relay2" }),
  ];
  assert.deepEqual(filterSessions(sessions, { state: "usage_limited" }).map((s) => s.thread_id), ["t1"]);
  assert.deepEqual(filterSessions(sessions, { mode: "goal" }).map((s) => s.thread_id), ["t2"]);
  assert.deepEqual(filterSessions(sessions, { workspace: "relay" }).map((s) => s.thread_id), ["t1", "t3"]);
  assert.deepEqual(filterSessions(sessions, { state: "usage_limited", workspace: "other" }), []);
  assert.equal(sessions.length, 3);
});

test("bulk targets only include usage-limited sessions and stay within the API bound", () => {
  const many = Array.from({ length: 70 }, (_, i) => session({ thread_id: `t${i}` }));
  many.push(session({ thread_id: "done", state: "completed" }), session({ thread_id: "paused", state: "manual_paused" }));
  const targets = bulkTargets(many);
  assert.equal(targets.length, 64);
  assert.ok(!targets.includes("done") && !targets.includes("paused"));
  assert.deepEqual(bulkTargets([session({ state: "goal_budget_limited" })]), []);
});

test("quota window labels describe arbitrary scopes and durations instead of fixed 5h/weekly", () => {
  assert.equal(windowLabel({ label: "5h limit", window_duration_mins: 300 }, chinese), "5h limit · 5 小时");
  assert.equal(windowLabel({ label: "Weekly limit", window_duration_mins: 10080 }, chinese), "Weekly limit · 7 天");
  assert.equal(windowLabel({ limit_id: "codex_bengalfox", label: "GPT-5.3-Codex-Spark", window_duration_mins: 45 }, chinese), "codex_bengalfox · GPT-5.3-Codex-Spark · 45 分钟");
  assert.equal(windowLabel({ limit_id: "default", label: "月度", window_duration_mins: null }, chinese), "月度");
});

test("session SSE stream pins the overview or one thread and keeps bearer authentication", async () => {
  const calls = [];
  const request = async (url, options) => {
    calls.push({ url, options });
    return { ok: true, body: { getReader: () => ({ read: async () => ({ done: true }), cancel: async () => {} }) } };
  };
  const signal = new AbortController().signal;
  await assert.rejects(streamSessions(null, "tok", signal, () => {}, request), /Connection closed/);
  await assert.rejects(streamSessions("t/1", "tok", signal, () => {}, request), /Connection closed/);
  assert.equal(calls[0].url, "/api/events?sessions=true");
  assert.equal(calls[1].url, "/api/events?sessions=true&thread_id=t%2F1");
  assert.equal(calls[0].options.headers.Authorization, "Bearer tok");
  const denied = async () => ({ ok: false, status: 401 });
  await assert.rejects(streamSessions(null, "tok", signal, () => {}, denied), (e) => e.name === "AuthError");
});

test("quota panel renders every window type, exhaustion, reset time and query failures", () => {
  const quota = {
    account_id: "acct-123456789", fetched_at: 1796111954000, query_status: "error",
    detail: "failed to fetch codex rate limits", ordinary_usage_allowed: false,
    earliest_reset_at: 1796149252000,
    snapshot: { windows: [
      { limit_id: "default", label: "5h limit", window_duration_mins: 300, used_percent: 12, exhausted: false, resets_at: 1796120000000 },
      { limit_id: "default", label: "Weekly limit", window_duration_mins: 10080, used_percent: 100, exhausted: true, resets_at: 1796149252000 },
      { limit_id: "codex_bengalfox", label: "Spark", window_duration_mins: null, used_percent: 40, exhausted: false, resets_at: null },
    ] },
  };
  const html = renderToStaticMarkup(React.createElement(QuotaPanel, { quota }));
  assert.match(html, /查询失败/);
  assert.match(html, /failed to fetch codex rate limits/);
  assert.match(html, /普通使用权限受限/);
  assert.match(html, /Weekly limit · 7 天/);
  assert.match(html, /100% · 已耗尽/);
  assert.match(html, /codex_bengalfox · Spark/);
  assert.match(html, /预计额度重置/);
  const empty = renderToStaticMarkup(React.createElement(QuotaPanel, { quota: null }));
  assert.match(empty, /尚未获取额度快照/);
  assert.match(empty, /尚未查询/);
});

test("session detail explains state basis, policy origin and offers waiting-cancel only while waiting", () => {
  const base = session({
    mode: "goal", goal_status: "usageLimited", state_basis: "goal usageLimited",
    auto_resume: true, last_turn_id: "turn-9", last_turn_status: "interrupted",
    last_error_kind: "usageLimitExceeded",
    resume: { status: "waiting", interruption_id: "t1:goal:1796111954000", interrupted_at: 1796111954000, earliest_resume_at: 1796149252000, attempts: 0 },
    resume_attempts: [{ at: 1796111954000, action: "enqueue", outcome: "waiting", evidence: "goal usageLimited" }],
  });
  const html = renderToStaticMarkup(React.createElement(SessionDetail, { session: base, busy: false, mutate: () => {}, close: () => {} }));
  assert.match(html, /goal usageLimited/);
  assert.match(html, /usageLimitExceeded/);
  assert.match(html, /继承创建时默认/);
  assert.match(html, /等待额度恢复/);
  assert.match(html, /取消等待恢复/);
  assert.match(html, /enqueue · waiting/);
  assert.match(html, /checked=""/);
  const attention = renderToStaticMarkup(React.createElement(SessionDetail, {
    session: { ...base, resume: { ...base.resume, status: "attention", detail: "verify deadline exceeded" } },
    busy: false, mutate: () => {}, close: () => {},
  }));
  assert.match(attention, /显式重试/);
  assert.match(attention, /需要人工检查/);
  assert.doesNotMatch(attention, /取消等待恢复/);
  const historical = renderToStaticMarkup(React.createElement(SessionDetail, {
    session: session({ policy_source: "historical_default", resume: null }),
    busy: false, mutate: () => {}, close: () => {},
  }));
  assert.match(historical, /历史会话默认关闭/);
  assert.match(historical, /当前没有恢复任务/);
  assert.doesNotMatch(historical, /取消等待恢复|显式重试/);
});

test("sessions page states the new-session-only default and discovers sessions without registration", () => {
  const html = renderToStaticMarkup(React.createElement(SessionsPage, { token: "tok", onConnection: () => {} }));
  assert.match(html, /新会话默认启用自动恢复/);
  assert.match(html, /仅影响之后创建的新会话/);
  assert.match(html, /历史会话默认关闭/);
  assert.match(html, /每账户同时恢复数/);
  assert.match(html, /筛选会话状态/);
  assert.match(html, /筛选会话模式/);
  assert.match(html, /尚未发现 Codex 会话/);
  assert.match(html, /无需手动注册 Thread ID/);
  const header = renderToStaticMarkup(React.createElement(PageHeader, { page: "sessions", connection: "connected" }));
  assert.match(header, /<h1>Codex 会话<\/h1>/);
});

test("quota cards distinguish remaining, unknown and expired readings across locales", () => {
  const source = { status: "stale", scope: "fixture", windows: [
    { group: "Gemini", minutes: 10080, remaining: 42.5, reset: 3660000 },
    { group: "Gemini", minutes: 300, remaining: null, reset: null },
    { group: "Other", label: "custom", remaining: 0, reset: 1000 },
  ] };
  const el = React.createElement(QuotaCard, { provider: "agy", source, now: 60000 });
  const html = renderToStaticMarkup(el);
  assert.match(html, /Gemini · 周额度/);
  assert.match(html, /剩余 42.5%/);
  assert.match(html, /1 小时 0 分钟后重置/);
  assert.match(html, /重置时间未知/);
  assert.match(html, /等待新周期数据/);
  assert.doesNotMatch(html, /null%|NaN/);
  assert.match(renderToStaticMarkup(el, "en"), /Reminders are paused/);
});

test("saved weekly rules preserve independent hours, minutes and remaining percentages", () => {
  const settings = { codex: true, agy: false, desktop: false, monitor_agy: true,
    stages: [{ minutes: 1440, percent: 50 }, { minutes: 75, percent: 18 }] };
  const render = () => renderToStaticMarkup(React.createElement(QuotaSettings, { settings }));
  assert.deepEqual([...render().matchAll(/type="number"[^>]*value="(\d+)"/g)].map(m => +m[1]), [24, 0, 50, 1, 15, 18]);
  settings.stages[1].minutes = 1440;
  assert.match(render(), /请为每条规则设置不同的提醒时间/);
});
