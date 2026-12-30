import assert from "node:assert/strict";
import test from "node:test";
import { fileURLToPath } from "node:url";
import React from "react";
import { renderToStaticMarkup as renderMarkup } from "react-dom/server";
import { createServer } from "vite";
import { translator } from "./i18n.js";
import { activeStatuses, age, allStatuses, allTypes, command, elapsed, groupTasks, selectedRuns, taskOrder, toggleRuns, queueHint, taskFilters, taskTitle, taskType } from "./view.js";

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
const { TaskDetail } = await server.ssrLoadModule(
  "/src/components/TaskDetail.jsx",
);
const { RuntimeStatus } = await server.ssrLoadModule(
  "/src/components/RuntimeStatus.jsx",
);
const { StorageNotice } = await server.ssrLoadModule("/src/components/RuntimeStatus.jsx");
const { FeedbackStatus } = await server.ssrLoadModule("/src/components/FeedbackStatus.jsx");
const { recoveryCommand } = await server.ssrLoadModule("/src/components/NotificationStatus.jsx");
const { RuleForm } = await server.ssrLoadModule("/src/components/RuleForm.jsx");
const { TaskProgress } = await server.ssrLoadModule("/src/components/TaskProgress.jsx");
const { PageHeader } = await server.ssrLoadModule("/src/components/PageHeader.jsx");
const { TaskGroups, StopReview } = await server.ssrLoadModule("/src/components/TaskGroups.jsx");

test("Deprecated observations use a localized title and retain pipeline details and status", () => {
  const summary = { command_kind: "retired_observation", command_preview: "old observer preview" };
  assert.equal(taskTitle(summary, chinese), "其他（已弃用）");
  assert.equal(taskTitle({ ...summary, title: "Build 42" }, chinese), "Build 42");
  const job = { job_id: "observer", status: "orphaned", created_at: Date.now(),
    command: { kind: "retired_observation", pipeline: { repository: "owner/repo", pipeline_number: 42 } } };
  const detail = { job, observation: { external: { evidence_stale: true, connection: "disconnected" } } };
  const html = renderToStaticMarkup(React.createElement(TaskDetail, { selected: job.job_id, detail, tab: "progress" }));
  assert.match(html, /其他（已弃用） · owner\/repo · 42/);
  assert.match(html, /工作流观察/);
  assert.match(html, /历史观察/);
  assert.doesNotMatch(html, /停止观察|停止任务/);
});

const header = (props = {}) => renderToStaticMarkup(React.createElement(PageHeader, {
  page: "tasks", connection: "connected", ...props,
}));

test("overview counts current execution and queued work independently of historical records", () => {
  const overview = { active_jobs: [
    { job_id: "starting", status: "launching" },
    { job_id: "executing", status: "running" },
    { job_id: "waiting", status: "queued" },
  ], jobs: [{ job_id: "old", status: "failed" }] };
  const html = header({ overview });
  assert.match(html, /<dt>运行中<\/dt><dd>2<\/dd>/);
  assert.match(html, /<dt>等待启动<\/dt><dd>1<\/dd>/);
  const history = ["failed", "timeout", "orphaned", "completed"].map((status) => ({ status }));
  assert.equal(header({ overview: { ...overview, jobs: [...overview.jobs, ...history] } }), html);
  assert.doesNotMatch(html, /需要检查|最近已完成|通知待处理/);
  const alerts = header({ page: "alerts", overview });
  assert.match(alerts, /<h1>告警与事件<\/h1>/);
  assert.match(alerts, /<dt>运行中<\/dt><dd>2<\/dd>/);
});

test("overview distinguishes unsampled counts from an empty active snapshot", () => {
  assert.match(header({ overview: null, connection: "connecting" }), /<dt>运行中<\/dt><dd>—<\/dd>/);
  assert.match(header({ overview: null }), /<dt>等待启动<\/dt><dd>—<\/dd>/);
  const empty = header({ overview: { active_jobs: [] } });
  assert.match(empty, /<dt>运行中<\/dt><dd>0<\/dd>/);
  assert.match(empty, /<dt>等待启动<\/dt><dd>0<\/dd>/);
});

test("overview retains last-sampled counts while displaying connection loss or reconnection", () => {
  const overview = { active_jobs: [{ status: "running" }] };
  for (const [connection, label] of [["disconnected", "连接已中断"], ["connecting", "正在连接…"], ["connected", "实时更新"]]) {
    const html = header({ overview, connection });
    assert.match(html, /<dt>运行中<\/dt><dd>1<\/dd>/);
    assert.ok(html.includes(label));
  }
  const runtime = header({ page: "runtime", overview });
  assert.match(runtime, /<h1>运行时状态<\/h1>/);
  assert.doesNotMatch(runtime, /当前任务状态/);
});

test("remote feedback subscriptions expose alert-only controls and escape original remote evidence", () => {
  const form = renderToStaticMarkup(React.createElement(RuleForm, { externalKind: "remote", preset: "remote" }));
  assert.ok(form.includes('value="remote_alert"'));
  assert.ok(form.includes("远端规则 ID"));
  assert.ok(!form.includes("停止任务并记录告警"));
  const card = renderToStaticMarkup(React.createElement(FeedbackStatus, { active: true, external: "remote", feedback: { status: "configured", rules: [] } }));
  assert.ok(card.includes("配置远端告警反馈"));
  const progress = renderToStaticMarkup(React.createElement(TaskProgress, { detail: {
    job: { command: { kind: "remote" } }, observation: { remote_feedback: { alerts: 1, coalesced: 2, suppressed: 0,
      milestones: [{ rule_id: "rule", at: 1000, evidence: { remote: { event_id: "original-event" }, source_evidence: { stage: "<script>checkpoint</script>" } } }] } },
  } }));
  assert.ok(progress.includes("original-event") && progress.includes("&lt;script&gt;checkpoint"));
  assert.ok(!progress.includes("<script>"));
});
test("storage warnings retain sample time, admission scope and escaped maintenance errors", () => {
  const html=renderToStaticMarkup(React.createElement(StorageNotice,{capacity:{disk_pressure:{status:"critical",available_bytes:1,sampled_at:1000,warn_below_bytes:1024,stop_new_jobs_below_bytes:64},backup_health:"overdue",last_error:"<script>backup</script>"}}));
  for(const text of ["新任务准入受限","已有任务","备份已超过配置间隔",new Date(1000).toLocaleString("zh-CN"),"&lt;script&gt;backup&lt;/script&gt;"])assert.ok(html.includes(text));
  assert.ok(!html.includes("<script>"));
});

test("feedback card distinguishes configuration, applied revisions, sources and notification limits", () => {
  const html = renderToStaticMarkup(React.createElement(FeedbackStatus, { active: true, feedback: {
    status: "inbox_only", configured_rules: 1, notifying_rules: 1,
    rules: [{ rule_id: "rule", enabled: true, application: "pending", sample_observed: false, can_trigger_again: true,
      pending_stage: "<script>checkpoint</script>",
      condition: { kind: "progress", source: "<script>source</script>", trigger: { kind: "stage" }, cooldown_seconds: 60 } }],
    targets: [{ target_id: "target", status: "configured", can_resume: false }],
    visibility: { status: "quiet", advisories: [{ code: "quiet_output" }] },
    activity: { pending_stages: 1 },
  } }));
  for (const text of ["等待运行器应用", "尚无该来源数据", "仅收件箱", "静默不能证明任务卡住", "配置阶段反馈", "配置时长检查点"]) assert.ok(html.includes(text));
  assert.ok(!html.includes("<script>"));
  assert.ok(html.includes("&lt;script&gt;source"));
  assert.ok(html.includes("1 条阶段反馈等待冷却结束") && html.includes("待报阶段：&lt;script&gt;checkpoint"));
});

test("recovery command preserves argv quoting for the original profile", () => {
  const command = { program: "/tools/relay", args: ["--state-dir", "/state/user's $(data)", "connect", "--recover"] };
  assert.ok(recoveryCommand(command, "posix").includes("'/state/user'\\''s $(data)'"));
  assert.ok(recoveryCommand(command, "powershell").startsWith("& '/tools/relay'"));
  assert.ok(recoveryCommand(command, "powershell").includes("'/state/user''s $(data)'"));
});

test("task durations roll over at whole units and keep the two largest nonzero parts", () => {
  for (const [seconds, expected] of [
    [59.999, "59 s"], [60, "1 m"], [3599, "59 m 59 s"], [3600, "1 h"],
    [3605, "1 h 5 s"], [4500, "1 h 15 m"], [86399, "23 h 59 m"],
    [86400, "24 h"], [90900, "25 h 15 m"],
  ]) {
    const run = { started_at: 1000, ended_at: 1000 + seconds * 1000 };
    assert.equal(elapsed({ run }), expected);
  }
});

test("latest output and quiet feedback show localized time since output", (context) => {
  const now = 10_000_000;
  context.mock.method(Date, "now", () => now);
  assert.equal(age(null), "No output yet");
  assert.equal(age(now + 1000), "0 s ago");
  const detail = {
    job: { job_id: "a", status: "running", created_at: now - 3_601_000 },
    observation: { stdout: { last_output_at: now - 2_678_999 } },
  };
  const output = React.createElement(TaskDetail, { selected: "a", detail, tab: "output", streamName: "stdout" });
  assert.match(renderToStaticMarkup(output, "en"), /Latest output: 44 m 38 s ago/);
  assert.match(renderToStaticMarkup(output), /最近输出 44 分钟 38 秒前/);
  assert.equal(age(now - 4_500_000), "1 h 15 m ago");
  assert.equal(age(now - 4_500_000, chinese), "1 小时 15 分钟前");
  const feedback = { visibility: { status: "quiet", output_idle_seconds: 2678 } };
  assert.match(renderToStaticMarkup(React.createElement(FeedbackStatus, { feedback }), "en"), /No output captured for 44 m 38 s/);
});

test("split detail components render output, editable rules and events from the runtime contract", () => {
  const job = {
    job_id: "a",
    status: "running",
    created_at: 1,
    cwd: "fixture",
    command: { kind: "exec", program: "fixture", args: [] },
    run: { started_at: 1 },
  };
  const detail = {
    job,
    rules: [],
    events: [
      {
        event_id: "event",
        kind: "started",
        at: 2,
        payload: { workload_pid: 123 },
      },
    ],
    observation: { stdout: { text: "retained output", total_bytes: 15 } },
  };
  const props = {
    selected: "a",
    detail,
    streamName: "stdout",
    grace: 5,
    busy: false,
    form: null,
  };
  const output = renderToStaticMarkup(
    React.createElement(TaskDetail, { ...props, tab: "output" }),
  );
  assert.match(output, /retained output/);
  assert.match(output, /停止任务/);
  const rules = renderToStaticMarkup(
    React.createElement(TaskDetail, { ...props, tab: "rules", form: {} }),
  );
  assert.match(rules, /class="rule-form"/);
  assert.match(rules, /value="no_output"/);
  const events = renderToStaticMarkup(
    React.createElement(TaskDetail, { ...props, tab: "events" }),
  );
  assert.match(events, /任务已启动/);
  assert.match(events, /workload_pid/);
  assert.equal(
    renderToStaticMarkup(
      React.createElement(TaskDetail, { ...props, selected: null }),
    ),
    "",
  );
});

test("runtime component shows health sampling time separately from newer task samples", () => {
  const healthAt = 1000,
    taskAt = 1000000;
  const html = renderToStaticMarkup(
    React.createElement(RuntimeStatus, {
      connection: "connected",
      overview: {
        sampled_at: taskAt,
        active_jobs: [],
        health: { sampled_at: healthAt, version: "fixture", store: "ok" },
      },
    }),
  );
  assert.ok(html.includes(new Date(healthAt).toLocaleString("zh-CN")));
  assert.ok(!html.includes(new Date(taskAt).toLocaleString("zh-CN")));
});

test("named task details retain the purpose, original ID and complete escaped command", () => {
  const script = "printf '<script>untrusted</script>'; " + "echo detail; ".repeat(100);
  const job = {
    job_id: "original-job-id",
    title: "检查训练进度 <实验 A>",
    status: "completed",
    command: { kind: "shell", script },
    cwd: "project",
    created_at: 1,
  };
  const html = renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: job.job_id, detail: { job }, tab: "output", streamName: "stdout",
  }));
  assert.ok(html.includes("<h2>检查训练进度 &lt;实验 A&gt;</h2>"));
  assert.ok(html.includes("original-job-id"));
  assert.ok(html.includes(script.replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll("'", "&#x27;")));
  assert.ok(!html.includes("<script>"));
  assert.equal(taskTitle(job), job.title);
});

test("remote launch details show the full submitted workload and distinct execution identities", () => {
  for (const workload of [
    { kind: "exec", program: "python", args: ["train.py", "<unsafe>", "尾".repeat(300)] },
    { kind: "shell", interpreter: "pwsh", script: "Write-Output '<unsafe>'; " + "尾".repeat(300) },
  ]) {
    const remote = { target_id: "pinned-target", intent: { kind: "launch", spec: {
      command: workload, cwd: "C:\\remote\\训练", env: { TOKEN: "hidden-environment" },
    } }, transport: { program: "ssh", args: ["hidden-transport"] } };
    const job = { job_id: "local-job", run_id: "local-run", title: "训练模型", status: "running",
      cwd: "/local/observer", command: { kind: "remote", remote }, command_preview: "truncated preview" };
    const html = renderToStaticMarkup(React.createElement(TaskDetail, {
      selected: job.job_id, detail: { job, observation: { external: {
        run: { job_id: "remote-job", run_id: "remote-run", attempt: 1 },
      } } }, tab: "output", streamName: "stdout",
    }));
    for (const expected of ["提交的远端命令", "本地观察目录", "/local/observer", "远端工作目录",
      "C:\\remote\\训练", "pinned-target", "local-job", "local-run", "remote-job", "remote-run", "尾".repeat(300), "&lt;unsafe&gt;"]) {
      assert.ok(html.includes(expected), expected);
    }
    for (const absent of ["<unsafe>", "hidden-environment", "hidden-transport", "truncated preview"]) {
      assert.ok(!html.includes(absent), absent);
    }
    if (workload.kind === "shell") assert.ok(html.includes("远端解释器") && html.includes("pwsh"));
    assert.equal(command(job), workload.kind === "shell" ? workload.script : [workload.program, ...workload.args].join(" "));
    const pending = renderToStaticMarkup(React.createElement(TaskDetail, {
      selected: job.job_id, detail: { job }, tab: "output", streamName: "stdout",
    }));
    assert.ok(pending.includes("尚未确认"));
    assert.ok(!pending.includes("未提供远端命令"));
  }
});

test("remote attach details disclose missing command metadata and retain the pinned run before sampling", () => {
  const job = { job_id: "observer", status: "running", cwd: "/local/observer",
    command: { kind: "remote", remote: { target_id: "pinned-target", intent: {
      kind: "attach", run: { job_id: "attached-job", run_id: "attached-run", attempt: 1 }, allow_stop: false,
    } } } };
  const html = renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: job.job_id, detail: { job }, tab: "output", streamName: "stdout",
  }));
  for (const expected of ["未提供远端命令（附加观察）", "未提供（附加观察）", "attached-job", "attached-run", "pinned-target", "停止观察"]) {
    assert.ok(html.includes(expected), expected);
  }
  assert.ok(!html.includes("提交的远端命令"));
});

test("unnamed legacy jobs have bounded project hints without inline script bodies", () => {
  for (const preview of [
    "/usr/bin/python3 -c " + "large_payload".repeat(50),
    "python3 - <<'PY'\nprint('large payload')\nPY",
  ]) {
    assert.equal(taskTitle({ command_preview: preview, cwd: "/work/project" }, chinese), "python3 脚本 · project");
  }
  const exec = { command: { kind: "exec", program: "C:\\tools\\cargo.exe", args: ["test", "--all-targets"] }, cwd: "C:\\work\\项目\\" };
  assert.equal(taskTitle(exec), "cargo.exe test --all-targets · 项目");
  assert.equal(taskTitle({ command_preview: "set -eu\necho payload", cwd: "/work/project" }, chinese), "Shell 脚本 · project");
  const long = taskTitle({ command_preview: "测".repeat(1000), cwd: "/" + "项".repeat(100) });
  assert.ok(Array.from(long).length <= 75);
  assert.ok(long.includes("…"));
  assert.equal(taskTitle({}, chinese), "后台任务");
});

test("notification recovery prioritizes the original Goal and defers binding commands to binding recovery", () => {
  const notifications = {
    status: "dead_letter", counts: { dead_letter: 1 },
    latest_problem: { delivery_id: "delivery", failure_kind: "rebind_required", error: "<script>host changed</script>" },
  };
  const render = notifications => renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: "job", tab: "feedback", detail: {
      job: { job_id: "job", status: "completed" }, notifications,
      deliveries: { deliveries: [{ id: "delivery", status: "dead_letter", attempts: 2 }] },
    },
  }));
  const goal = render({ ...notifications, goal: { status: "attention", revision: 4, detail: "native pause needed" },
    recovery: { plan: { action: "host_control", expected_revision: 4 } } });
  assert.ok(goal.includes("通知需要处理"));
  assert.ok(goal.includes("请回到原聊天检查目标状态并处理恢复"));
  assert.ok(goal.includes("native pause needed"));
  assert.ok(!goal.includes("connect --recover"));
  assert.ok(goal.indexOf("下一步") < goal.indexOf("native pause needed"));
  assert.ok(goal.includes("&lt;script&gt;host changed&lt;/script&gt;"));
  assert.ok(!goal.includes("<script>"));

  const binding = render({ ...notifications, recovery: { plan: { action: "recover_binding" },
    desktop_preview: { program: "ajr", args: ["--state-dir", "original profile", "connect", "--recover"] },
    desktop_apply: { program: "ajr", args: ["--state-dir", "original profile", "connect", "--recover", "--apply"] },
  } });
  assert.ok(binding.includes("恢复通知绑定"));
  assert.ok(binding.includes("original profile") && binding.includes("--apply"));
});

test("a notification found in chat is distinct from an inbox or a host acknowledgement", () => {
  const view = React.createElement(TaskDetail, {
    selected: "job", tab: "feedback", detail: {
      job: { job_id: "job", status: "completed" },
      notifications: { status: "delivery_observed", counts: { delivery_observed: 1 },
        recovery: { plan: { action: "inspect_results" } } },
    },
  });
  const html = renderToStaticMarkup(view, "en");
  assert.match(html, /Found in the original chat/);
  assert.match(html, /Agent continuation is still unverified/);
  assert.doesNotMatch(html, /Inbox only|Accepted by host/);
  assert.match(renderToStaticMarkup(view), /已在原聊天中找到通知/);
});

test("a waiting Goal shows one next step and keeps host acceptance distinct from Agent execution", () => {
  const html = renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: "job", tab: "feedback", detail: {
      job: { job_id: "job", status: "running" },
      notifications: {
        status: "accepted_by_host", counts: { accepted_by_host: 1 },
        goal: { status: "waiting", revision: 6, continuation: { action: "wait" },
          detail: "goal temporarily restored; feedback and native re-pause pending" },
        recovery: { plan: { action: "wait", expected_revision: 6 } },
      },
      feedback: { status: "goal_feedback", configured_rules: 1, notifying_rules: 1 },
    },
  }));
  const firstDisclosure = html.indexOf("<details");
  assert.ok(firstDisclosure > 0);
  const overview = html.slice(0, firstDisclosure);
  assert.equal(overview.match(/等待后台任务结果/g)?.length, 1);
  assert.ok(overview.includes("宿主已接收"));
  assert.ok(overview.includes("Agent 是否继续仍待核实"));
  assert.ok(!overview.includes("goal temporarily restored"));
  assert.doesNotMatch(overview, /feedback-next warning/);
});

test("goal continuation diagnostics distinguish re-pause, notification and host recovery", () => {
  for (const [action, expected] of [
    ["report_then_pause", "原聊天汇报中途结果后需再次暂停"],
    ["confirm_pause", "原目标已暂停，核对已有暂停回执"],
    ["await_notification", "目标已恢复，等待最终通知确认"],
    ["host_control", "请回到原聊天检查目标状态并处理恢复"],
  ]) {
    const html = renderToStaticMarkup(React.createElement(TaskDetail, {
      selected: "job", tab: "feedback", streamName: "stdout", detail: {
        job: { job_id: "job", status: "running" },
        notifications: { status: "pending", counts: {}, goal: {
          status: "resumed", revision: 7, continuation: { action },
        } },
      },
    }));
    assert.ok(html.includes(expected));
    assert.ok(!html.includes("宿主已接收"));
  }
});

test("goal diagnostics correlate the feedback delivery and escape recorded failures", () => {
  const html = renderToStaticMarkup(React.createElement(TaskDetail, { selected: "job", tab: "feedback", detail: {
    job: { job_id: "job", status: "running" }, notifications: { status: "retry_wait", goal: {
      goal_wait_id: "original-wait", request_id: "original-request", status: "resumed", revision: 7,
      diagnostics: { phase: "feedback", feedback_cycles_remaining: 31,
        delivery: { delivery_id: "original-delivery", job_id: "original-job", run_id: "original-run", status: "retry_wait", attempts: 2, error: "<script>delivery failed</script>" },
        last_attempt: { error: "<script>attempt failed</script>" },
        last_control: { at: 1000, detail: "<script>control failed</script>" },
      },
    } },
  } }));
  for (const text of ["本次中途反馈", "剩余反馈次数</dt><dd>31", "original-wait", "original-request", "original-delivery", "original-job", "original-run", "&lt;script&gt;control failed", "&lt;script&gt;delivery failed", "&lt;script&gt;attempt failed"]) assert.ok(html.includes(text), text);
  assert.ok(!html.includes("<script>"));
});

test("summary and detail use the same type and never guess a server from command text", () => {
  for (const [kind, background_server, label, translation] of [
    ["exec", false, "Local task", "本地任务"],
    ["shell", true, "Background server", "后台服务器"],
    ["remote", false, "Remote task", "远程任务"],
    ["github_actions", false, "GitHub Actions", "GitHub Actions"],
    ["agent", false, "AI delegation", "AI 任务委托"],
    ["retired_observation", false, "Other (deprecated)", "其他（已弃用）"],
  ]) {
    const summary = { command_kind: kind, background_server, command_preview: "python -m http.server" };
    const detail = { command: { kind }, background_server };
    assert.equal(taskType(summary), label);
    assert.equal(taskType(detail), label);
    assert.equal(taskType(summary, chinese), translation);
  }
});

test("task details show the original chat and offer filtering only for bound jobs", () => {
  const render = fields => renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: "job", tab: "output", streamName: "stdout",
    detail: { job: { job_id: "job", status: "completed", ...fields } },
  }));
  const bound = render({ session: "original-key", origin: {
    agent_kind: "codex_desktop", host_id: "desktop-host", session_id: "chat<1>",
  } });
  for (const label of ["ChatGPT Desktop", "chat&lt;1&gt;", "original-key", "desktop-host", "查看此会话的任务"])
    assert.ok(bound.includes(label), label);
  const unbound = render({ session: null });
  assert.ok(unbound.includes("未绑定会话"));
  assert.ok(!unbound.includes("查看此会话的任务"));
});

test("task detail opens on output with concise attention and deferred execution metadata", () => {
  const detail = {
    job: {job_id:"original-job", run_id:"original-run", title:"运行训练", status:"running", created_at:1,
      command:{kind:"shell",script:"large command ".repeat(1000)}, cwd:"/project", run:{started_at:1}},
    observation:{stdout:{text:"live terminal output",total_bytes:20},progress:{sources:{training:{source:"training",stage:"training",step:2,total:10}}}},
    notifications:{status:"dead_letter",counts:{dead_letter:1},latest_problem:{delivery_id:"original-delivery",error:"failure diagnostics"}},
    feedback:{status:"configured",configured_rules:1,notifying_rules:1},
  };
  const props={selected:"original-job",detail,tab:"output",streamName:"stdout",grace:5};
  const output=renderToStaticMarkup(React.createElement(TaskDetail,props));
  assert.ok(output.includes("live terminal output"));
  assert.ok(output.includes("通知需要处理"));
  assert.ok(!output.includes("failure diagnostics"));
  assert.ok(!output.includes('aria-label="中途反馈状态"'));
  assert.ok(output.indexOf("live terminal output") < output.indexOf("large command"));
  assert.match(output,/<details class="execution-info">/);
  assert.match(output,/role="tab" id="task-tab-output" aria-selected="true"/);
  const pending = renderToStaticMarkup(React.createElement(TaskDetail,{...props,detail:{...detail,notifications:{goal:{host_pause_required:true}}}}));
  assert.match(pending,/detail-feedback-link needs-attention/);
  assert.ok(pending.includes("Goal 等待交接"));
  const progress=renderToStaticMarkup(React.createElement(TaskDetail,{...props,tab:"progress"}));
  assert.ok(progress.includes("training 进度"));assert.ok(progress.includes("进度与里程碑"));
  const feedback=renderToStaticMarkup(React.createElement(TaskDetail,{...props,tab:"feedback"}));
  assert.ok(feedback.includes("failure diagnostics"));assert.ok(feedback.includes('aria-label="中途反馈状态"'));
});

test("queued tasks show their position and deadline separately from execution", () => {
  const job = {job_id:"queued-job",status:"queued",created_at:Date.now(),
    queue:{position:3,expires_at:Date.now()+60000},command:{kind:"exec",program:"build"},run:{started_at:null}};
  const html=renderToStaticMarkup(React.createElement(TaskDetail,{selected:job.job_id,detail:{job},tab:"output",streamName:"stdout",grace:5}));
  assert.ok(html.includes("排队第 3 位"));
  assert.ok(html.includes("截止"));
  assert.ok(html.includes("尚未启动运行器"));
  assert.ok(html.includes("排队时间不计入运行超时"));
  const status=renderToStaticMarkup(React.createElement(RuntimeStatus,{connection:"connected",overview:{active_jobs:[job,{status:"running"},{status:"launching"}],health:{bounded_queue:{execution_limit:8}}}}));
  assert.match(status,/运行中任务<\/dt><dd>2 \/ 8<\/dd>/);
  assert.match(status,/等待启动的任务<\/dt><dd>1<\/dd>/);
});

test("the Web header and task detail render in either language with original task data", () => {
  const job = { job_id: "queued-task", title: "工作任务", status: "queued", created_at: 1000,
    queue: { position: 3, expires_at: 3000 }, command: { kind: "shell", script: "echo 原文" } };
  const view = React.createElement(React.Fragment, null,
    React.createElement(PageHeader, { page: "alerts", connection: "connected" }),
    React.createElement(TaskDetail, { selected: job.job_id, detail: { job }, tab: "output" }),
  );
  const english = renderToStaticMarkup(view, "en");
  const chinese = renderToStaticMarkup(view, "zh-CN");
  assert.match(english, /<h1>Alerts and events<\/h1>/);
  assert.match(english, /aria-label="Language"><option value="en" lang="en" selected=""/);
  assert.match(english, /Queue position 3 · Deadline/);
  assert.match(chinese, /<h1>告警与事件<\/h1>/);
  assert.match(chinese, /aria-label="界面语言".*value="zh-CN" lang="zh-CN" selected=""/);
  assert.match(chinese, /排队第 3 位 · 截止/);
  for (const html of [english, chinese]) {
    assert.match(html, /<h2>工作任务<\/h2>/);
    assert.match(html, /<pre class="execution-command">echo 原文<\/pre>/);
  }
});

test("AI handoff preserves selected and reported model evidence and escapes untrusted output", async () => {
  const { AiResult } = await server.ssrLoadModule("/src/components/AiResult.jsx");
  const html = renderToStaticMarkup(React.createElement(AiResult, {job: {
    command: { task: { target: { model: "requested" } } },
    ai: {target: { binary: {tool: "agy"}, model: "native-id" },
      result: { summary: "<script>fake</script>", reported_model: "receipt-id", cost_usd: 0 }},
  }}));
  assert.match(html, /native-id/);
  assert.match(html, /receipt-id/);
  assert.match(html, /&lt;script&gt;/);
  assert.match(html, /<dd>0<\/dd>/);
});

test("AI audit distinguishes missing evidence, clean workspaces and partial path lists", async () => {
  const { AiResult } = await server.ssrLoadModule("/src/components/AiResult.jsx");
  const render = result => renderToStaticMarkup(React.createElement(AiResult, { job: {
    command: { task: { previous_job: "job-1" } },
    ai: { target: { binary: { tool: "agy" }, model: "tiny" }, result },
  }}), "en");
  const missing = render({ audit_error: "cannot inspect repository" });
  assert.match(missing, /cannot inspect repository/);
  assert.doesNotMatch(missing, /No file changes/);
  assert.match(render({ changed_count: 0, changed_files: [] }), /No file changes/);
  const partial = render({ changed_count: 4, changed_files: ["README.md"], configured_model: "tiny" });
  assert.match(partial, /README.md/);
  assert.match(partial, /3 more files/);
  assert.match(partial, /job-1/);
});

test("delegation evidence stays in Output and long answers remain available on demand", () => {
  const summary = "first\nsecond\nthird\nfourth\nfinal line";
  const job = {job_id:"turn",status:"completed",created_at:1000,run:{ended_at:1500},
    command:{kind:"agent",task:{target:{model:"tiny"}}},
    ai:{target:{binary:{tool:"custom"},model:"tiny",mode:"read-only"},
      result:{reported_model:"tiny",summary,base_commit:"same-revision",head:"same-revision"}}};
  const render = tab => renderToStaticMarkup(React.createElement(TaskDetail, {
    selected:job.job_id,detail:{job},tab,streamName:"stdout",onOpenAi:() => {},
  }), "en");
  const output = render("output");
  assert.match(output, /fourth…/);
  assert.match(output, /final line/);
  assert.match(output, /Open AI task delegation/);
  assert.equal(output.split("same-revision").length - 1, 1);
  assert.doesNotMatch(render("events"), /final line|same-revision|Open AI task delegation/);
});

test("a failed AI audit keeps handoff text escaped and distinguishes a preview from the final answer", async () => {
  const { AiResult } = await server.ssrLoadModule("/src/components/AiResult.jsx");
  const job = { job_id: "id", status: "failed", command:{ task:{
    prompt:"<img src=x>", context:"context here", files:["strings.xml"], write_paths:["docs/file.md"],
  } }, ai:{ target:{ binary:{tool:"agy"}, model:"gemini", mode:"isolated", permission:"turbo" },
    result:{ audit_error:"changes outside authorized file list", summary:"draft", summary_truncated:true } } };
  const html = renderToStaticMarkup(React.createElement(AiResult,{job}), "en");
  assert.match(html, /&lt;img src=x&gt;/);
  for (const text of ["context here", "strings.xml", "docs/file.md", "Turbo", "Task input", "Final answer", "available for review"]) {
    assert.ok(html.includes(text), text);
  }
  assert.equal(html.split("draft").length-1, 1);
  job.ai.result = undefined;
  job.status = "running";
  const live = renderToStaticMarkup(React.createElement(AiResult,{job}), "en");
  assert.match(live,/Task input/);
  assert.doesNotMatch(live,/Final answer/);
});

test("AI shortcuts show only delegated jobs from overview or detail without exposing task prompts", async () => {
  const { AiPage } = await server.ssrLoadModule("/src/components/AiPage.jsx");
  const { emptyAiDraft } = await server.ssrLoadModule("/src/ai.js");
  const html = renderToStaticMarkup(React.createElement(AiPage, { draft: emptyAiDraft(), jobs: [
    { job_id: "1", command_kind: "agent", status: "completed", title: "First review" },
    { job_id: "2", command: { kind: "agent", task: { prompt: "private" } }, status: "failed", title: "Second review" },
    { job_id: "3", command_kind: "shell", title: "Unrelated shell" },
  ] }));
  assert.match(html, /First review/);
  assert.match(html, /Second review/);
  assert.doesNotMatch(html, /private|Unrelated shell/);
});

test("task groups separate host identities and count only displayed outcomes", () => {
  const origin = { agent_kind: "codex_desktop", host_id: "desktop", session_id: "chat" };
  const rows = [
    { session: "a", origin, status: "running" },
    { session: "b", origin, status: "timeout" },
    { session: "c", origin: { ...origin, host_id: "laptop" }, status: "failed" },
    { session: "d", origin: { ...origin, agent_kind: "codex_cli" }, status: "queued" },
    { session: null, status: "completed" },
  ];
  const groups = groupTasks(rows);
  assert.equal(groups.length, 4);
  assert.deepEqual(groups[0].jobs, rows.slice(0, 2));
  assert.equal(groups[0].active, 1);
  assert.equal(groups[0].issues, 1);
});

const taskList = (jobs, props = {}, locale = "en") => renderToStaticMarkup(
  React.createElement(TaskGroups, { jobs, grouped: true, ...props },
    job => React.createElement("span", null, job.job_id)), locale);

test("chat groups fold all inactive outcomes without hiding pending stops or review counts", () => {
  const jobs = ["queued", "launching", "running", "completed", "failed", "timeout", "cancelled", "orphaned"]
    .map(status => ({ job_id: `job-${status}`, status, cancel_requested: status === "running" }));
  const html = taskList(jobs);
  for (const job of jobs.slice(0, 3)) assert.ok(html.includes(job.job_id));
  for (const job of jobs.slice(3)) assert.ok(!html.includes(job.job_id));
  assert.match(html, /8 total · 3 active/);
  assert.match(html, /Needs review \(3\)/);
  assert.match(html, /aria-expanded="false"[^>]*>.*Show inactive \(5\)/);
  assert.doesNotMatch(taskList(jobs.slice(0, 3)), /Show inactive/);
  const flat = taskList(jobs, { grouped: false });
  for (const job of jobs) assert.ok(flat.includes(job.job_id));
});

test("history-only groups remain accessible and reveal a selected job or explicit outcome filter", () => {
  const jobs = ["first", "second"].map(session => ({ session, job_id: session + "-job", status: "failed" }));
  const grouped = taskList(jobs, {}, "zh-CN");
  assert.equal(grouped.match(/展开已结束任务（1）/g).length, 2);
  assert.doesNotMatch(grouped, /first-job|second-job/);
  const linked = taskList(jobs, { selected: "second-job" });
  assert.match(linked, /second-job/);
  assert.doesNotMatch(linked, /first-job/);
  const filtered = taskList(jobs, taskFilters(allTypes, ["failed", "timeout"]));
  assert.match(filtered, /first-job.*second-job/);
  assert.equal(filtered.match(/aria-expanded="true"/g).length, 2);
});

test("multi-select filters keep the default overview, empty selection and active search distinct", () => {
  const all = taskFilters(allTypes, allStatuses);
  assert.equal(all.filtered, false);
  assert.equal(all.revealInactive, false);
  assert.deepEqual(all.query, {});
  for (const filters of [taskFilters([], allStatuses), taskFilters(allTypes, [])]) {
    assert.equal(filters.filtered, true);
    assert.equal(filters.empty, true);
    assert.equal(filters.activeOnly, false);
  }
  assert.deepEqual(activeStatuses, ["queued", "launching", "running"]);
  const active = taskFilters(allTypes, ["running", "queued"]);
  assert.equal(active.activeOnly, true);
  assert.deepEqual(active.query, { statuses: ["running", "queued"] });
  const mixed = taskFilters(["local", "remote"], ["running", "failed"]);
  assert.equal(mixed.activeOnly, false);
  assert.equal(mixed.revealInactive, true);
  assert.deepEqual(mixed.query, { task_types: ["local", "remote"], statuses: ["running", "failed"] });
});

test("a selection cannot expand to new, replaced, ended or already stopping runs", () => {
  const original = { job_id: "j", run_id: "old", status: "running" };
  const selection = new Map([["j", "old"]]);
  assert.deepEqual(selectedRuns([original, { ...original, job_id: "new" }], selection), [original]);
  for (const change of [{ run_id: "new" }, { status: "completed" }, { cancel_requested: true }]) {
    assert.deepEqual(selectedRuns([{ ...original, ...change }], selection), []);
  }
});

test("running tasks precede FIFO waiters, with an explanation for blocked remote jobs", () => {
  const jobs = ["completed", "queued", "running", "queued", "launching"].map((status, sequence) => ({status, sequence}));
  assert.deepEqual(jobs.sort(taskOrder).map(j => j.sequence), [4, 2, 1, 3, 0]);
  const job = { status: "queued", scheduling: { scope: "remote:01234567-89ab", reason: "remote_full", position: 2 } };
  assert.match(queueHint(job, chinese), /01234567 · 排队第 2 位 · 远程并行总名额已满/);
  assert.equal(queueHint({status: "running", reconnecting: true}, chinese), "正在重连…");
});

test("selecting too many active runs refuses the whole change without losing a reviewed selection", () => {
  const runs = Array.from({ length: 176 }, (_, n) => ({ job_id: String(n), run_id: "run" + n }));
  assert.equal(toggleRuns([], runs), null);
  const hundred = runs.slice(0, 100);
  assert.equal(toggleRuns([], hundred).size, 100);
  assert.equal(toggleRuns(hundred, [runs[100]]), null);
  assert.equal(toggleRuns(hundred, hundred).size, 0);
});

test("mixed edits label the location of each suggestion and render untrusted text literally", async () => {
  const { EditLocations } = await server.ssrLoadModule("/src/components/improvements/EditReview.jsx");
  const group = (root, git, status) => ({
    target_root: root, is_git_repo: git, proposal_ids: [root],
    suggestions: [{ id: root, status, title: root, paths: ["AGENTS.md"], change: "<script>bad()</script>" }],
  });
  const groups = [group("project", true, "approved"), group("shared", false, "pending")];
  const render = mode => renderToStaticMarkup(React.createElement(EditLocations, { groups, mode }), "en");
  const mixed = render("isolated");
  const [first, second] = mixed.split("</article>");
  assert.match(first, /Independent Git copy/);
  assert.match(first, /Already accepted/);
  assert.doesNotMatch(first, /Accept on confirmation/);
  assert.match(second, /Edits original files/);
  assert.match(second, /Accept on confirmation/);
  assert.match(second, /cannot undo/);
  assert.doesNotMatch(mixed, /<script>/);
  assert.equal(render("workspace-edit").match(/Edits original files/g).length, 2);
  const direct = renderToStaticMarkup(React.createElement(EditLocations, { groups, mode: "workspace-edit" }));
  assert.equal(direct.split(chinese("Edits original files")).length - 1, 2);
  assert.ok(!direct.includes(chinese("Independent Git copy")));
  const retry = renderToStaticMarkup(React.createElement(EditLocations, {
    groups: [group("retry", true, "apply_failed")], mode: "isolated",
  }));
  assert.match(retry, /重试修改/);
  assert.doesNotMatch(retry, /确认后采纳/);
});

test("merge preview counts patch content separately from file headers and displays dangerous characters", async () => {
  const { FileDiff } = await server.ssrLoadModule("/src/components/improvements/FileDiff.jsx");
  const file = { path: "测试.md", diff: "diff --git a/one b/one\n--- a/one\n+++ b/one\n@@ -1 +1 @@\n---cut\n+++<img>\u202e\n" };
  const html = renderToStaticMarkup(React.createElement(FileDiff, { file }));
  assert.match(html, /测试.md 的改动/);
  assert.match(html, /\+1<\/strong>/);
  assert.match(html, /−1<\/strong>/);
  assert.match(html, /--cut/);
  assert.match(html, /\+\+&lt;img&gt;\\u202e/);
  assert.doesNotMatch(html, /<img>|\u202e/);
  const addition = renderToStaticMarkup(React.createElement(FileDiff, { file: {
    path: "references/test\u202emd", new_file: true, diff: "new file mode 100755\n@@ -0,0 +1,2 @@\n+first\n+second\n",
  } }), "en");
  assert.match(addition, /New file.*\+2/);
  assert.match(addition, /executable/i);
  assert.doesNotMatch(addition, /@@ -0|\u202e/);
  assert.match(addition, /first.*second/s);
});

test("saved automation shows the real AI scope and distinguishes legacy defaults from an explicit selection", async () => {
  const { RuleSummary } = await server.ssrLoadModule("/src/components/improvements/RulePreview.jsx");
  const targets = [{ id: "one", root_path: "shared-a", enabled: true }, { id: "two", root_path: "shared-b", enabled: true }];
  const base = { scope_mode: "global", triggers: { min_steering_matches: 2, steering_patterns: ["remember"] },
    action_mode: "auto_distill", distill_target: { target: { tool: "codex", model: "test-model" } },
    min_quota_pct: 20, max_runs_per_day: 6, cooldown_sec: 3600, target_ids: [] };
  const render = patch => renderToStaticMarkup(React.createElement(RuleSummary, { rule: { ...base, ...patch }, targets }));
  assert.match(render({}), /所有已启用的共享文档/);
  const optedIn = render({ include_project: false, target_ids: ["two"] });
  assert.match(optedIn, /shared-b/);
  assert.match(optedIn, /2 条用户消息/);
  assert.match(optedIn, /20%/);
  assert.doesNotMatch(optedIn, /shared-a|所有已启用的共享文档/);
  const local = render({ action_mode: "digest_only" });
  assert.doesNotMatch(local, /test-model|20%/);
  assert.match(local, /不消耗额度/);
});

test("a saved effort the tool no longer supports has an explicit way back to its default", async () => {
  const { Desk } = await server.ssrLoadModule("/src/components/improvements/Shared.jsx");
  const { ModelPicker } = await server.ssrLoadModule("/src/components/improvements/Model.jsx");
  const tool = { instance: "on-device", tool: "codex" };
  const selected = { id: "local-model", efforts: [] };
  const model = { tool, selected, model: selected.id, installations: [tool], models: [selected], effortOk: false, effort: "unsupported" };
  const html = renderToStaticMarkup(React.createElement(Desk.Provider, { value: {} }, React.createElement(ModelPicker, { model })), "en");
  const effort = html.match(/Reasoning effort<select[^>]*>(.*?)<\/select>/)?.[1];
  assert.ok(effort?.includes("unsupported"));
  assert.match(effort, /<option[^>]*selected=""[^>]*>[^<]*unsupported/);
  assert.match(effort, /<option value="">Model default<\/option>/);
});

test("rule previews disclose the actual scope, shared cooldown, sensitive inputs and quota limits", async () => {
  const { RuleSummary } = await server.ssrLoadModule("/src/components/improvements/RulePreview.jsx");
  const rule = { scope_mode: "allowlist", scope_paths: ["/project"], action_mode: "digest_only",
    triggers: { schedule_interval_min: 1440, min_new_turns: 1 }, cooldown_sec: 48 * 3600 };
  const render = (patch, lang) => renderToStaticMarkup(React.createElement(RuleSummary, {
    rule: { ...rule, ...patch }, targets: [{ id: "docs", enabled: true, root_path: "/shared" }],
  }), lang);
  const local = render({}, "en");
  assert.match(local, /\/project.*48 h.*No AI or quota used/);
  assert.ok(!local.includes("/shared"));
  const ai = render({ action_mode: "auto_distill", include_project: false, target_ids: ["docs"], max_runs_per_day: 3, min_quota_pct: 30,
    distill_target: { target: { tool: "agy", model: "local-model" } } }, "zh-CN");
  for (const value of ["/project", "48 小时", "local-model", "24 小时", "3", "30%", "/shared", "忽略"]) assert.ok(ai.includes(value));
});

test("an automatic input failure shows the affected path and rules without claiming a submitted task was never sent", async () => {
  const { Desk } = await server.ssrLoadModule("/src/components/improvements/Shared.jsx");
  const { AnalysisCard } = await server.ssrLoadModule("/src/components/improvements/Analysis.jsx");
  const render = distill_job_id => renderToStaticMarkup(React.createElement(Desk.Provider, { value: {} },
    React.createElement(AnalysisCard, { row: {
      status: "distill_failed", rule_name: "Daily", distill_job_id, created_at: 1,
      error: "cannot read file or directory project/AGENTS.md: Permission denied (os error 13)",
    } })), "en").replace(/<details[\s\S]*?<\/details>/g, "");
  const before = render(null);
  assert.match(before, /project\/AGENTS\.md/);
  assert.match(before, /Review rules/);
  assert.match(before, /Nothing was sent/);
  const after = render("submitted");
  assert.match(after, /View AI task/);
  assert.doesNotMatch(after, /Nothing was sent|Refresh preview/);
});

test("analysis recovery distinguishes an interrupted task from a refused result", async () => {
  const { Desk } = await server.ssrLoadModule("/src/components/improvements/Shared.jsx");
  const { AnalysisCard } = await server.ssrLoadModule("/src/components/improvements/Analysis.jsx");
  const render = (job_status, error = "no result") => renderToStaticMarkup(React.createElement(Desk.Provider, { value: {} },
    React.createElement(AnalysisCard, { row: {
      status: "distill_failed", distill_job_id: "job", job_status, created_at: 1, error,
    } })), "en").replace(/<details[\s\S]*?<\/details>/g, "");
  assert.match(render("timeout"), /time limit.*Model options/);
  assert.match(render("cancelled"), /cancelled.*summary/);
  assert.doesNotMatch(render("cancelled"), /role="alert"|AI analysis failed/);
  assert.match(render("orphaned"), /could not confirm/);
  assert.match(render("failed"), /task output/);
  const refused = render("completed", "proposal references unauthorized target_root: /private");
  assert.match(refused, /folder you did not select/);
  assert.doesNotMatch(refused, /private|Nothing was sent/);
  assert.equal(refused.match(/View AI task/g)?.length, 1);
});

test("merge lines retain Markdown content and the correct source or destination line across hunks", async () => {
  const { diffRows } = await server.ssrLoadModule("/src/components/improvements/FileDiff.jsx");
  const patch = [
    "diff --git a/a.md b/a.md", "--- a/a.md", "+++ b/a.md",
    "@@ -5,3 +5,4 @@", " A", "-- old list", "+- new list", "+", "   indented",
    "@@ -42 +43 @@", "-old", "+new", "\\ No newline at end of file", "",
  ].join("\n");
  const { added, removed, rows } = diffRows(patch, translator("en"));
  assert.equal(added, 3);
  assert.equal(removed, 2);
  assert.deepEqual(rows.filter(row => row.line).map(({ line, mark, text }) => [line, mark, text]), [
    [5, "", "A"], [6, "−", "- old list"], [6, "+", "- new list"], [7, "+", ""],
    [8, "", "  indented"], [42, "−", "old"], [43, "+", "new"],
  ]);
  assert.match(rows.at(-1).text, /No newline/);
  const empty = diffRows("new file mode 100644\n", translator("en"));
  assert.match(empty.rows[0].text, /empty file/);
  const large = diffRows("@@ -0,0 +1,8000 @@\n" + "+long\n".repeat(8000), translator("en"));
  assert.equal(large.added, 8000);
  assert.equal(large.rows.map(r => r.text).join("\n").match(/long/g).length, 8000);
});

test("summary previews distinguish files and put command clues before setup details without changing the saved evidence", async () => {
  const { Summary } = await server.ssrLoadModule("/src/components/improvements/Summary.jsx");
  const prefix = '/bin/bash -lc export TMPDIR="$PWD/.tmp"; cargo test';
  const row = { digest: {
    failure_clusters: [{ command_prefix: prefix, count: 3, last_exit_code: 101 },
      { command_prefix: "echo 'export VAR=value; keep this'", count: 1 }],
    top_file_churn: [["/app/src/index.js", 2], ["/app/test/index.js", 1], ["C:\\project\\api\\model.ts", 1]],
  } };
  const html = renderToStaticMarkup(React.createElement(Summary, { row }));
  const labels = Array.from(html.matchAll(/<summary[^>]*>(.*?)<\/summary>/gs), m => m[1].replace(/<[^>]*>/g, ""));
  assert.ok(labels.some(s => s.includes("cargo test") && !s.includes("TMPDIR") && s.includes("3")));
  assert.ok(labels.some(s => s.includes("export VAR=value; keep this")));
  for (const file of ["src/index.js", "test/index.js", "model.ts"]) {
    assert.ok(labels.some(s => s.includes(file) && !s.includes("/app/") && !s.includes("project")));
  }
  assert.ok(html.includes(prefix.replaceAll('"', "&quot;")));
  assert.match(html, /101/);
  for (const [path] of row.digest.top_file_churn) assert.ok(html.includes(path));
});

test("stop controls offer a session notification toggle only when a bound session exists", () => {
  const baseJob = { job_id: "job-1", run_id: "run-1", status: "running", created_at: Date.now(), cwd: "/tmp", command: { kind: "exec", program: "sleep", args: ["10"] } };
  const boundEn = renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: "job-1",
    detail: { job: { ...baseJob, session: "sess-1" } },
    tab: "output",
    grace: 5,
  }), "en");
  assert.match(boundEn, /Notify session/);
  assert.match(boundEn, /type="checkbox"[^>]*checked=""/);

  const boundZh = renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: "job-1",
    detail: { job: { ...baseJob, session: "sess-1" } },
    tab: "output",
    grace: 5,
  }), "zh-CN");
  assert.match(boundZh, /通知会话/);

  const unbound = renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: "job-1",
    detail: { job: baseJob },
    tab: "output",
    grace: 5,
  }), "en");
  assert.doesNotMatch(unbound, /Notify session/);

  const reviewBound = renderToStaticMarkup(React.createElement(StopReview, {
    jobs: [{ ...baseJob, session: "sess-1" }],
    busy: false,
    onCancel: () => {},
    onConfirm: () => {},
  }), "en");
  assert.match(reviewBound, /Notify bound sessions when tasks stop/);

  const reviewUnbound = renderToStaticMarkup(React.createElement(StopReview, {
    jobs: [baseJob],
    busy: false,
    onCancel: () => {},
    onConfirm: () => {},
  }), "en");
  assert.doesNotMatch(reviewUnbound, /Notify bound sessions when tasks stop/);
});

test("workflow DAG tasks display waiting-on-upstream, multi-upstream joins, root cause, and downstream links in both languages", () => {
  const waitingJob = {
    job_id: "job-pull-1234",
    run_id: "run-pull-1234",
    status: "queued",
    created_at: Date.now(),
    cwd: "/workspace",
    command: { kind: "exec", program: "rsync", args: ["-a", "remote:/out", "./out"] },
    scheduling: { scope: "local", position: 0, reason: "waiting_on_upstream" },
    queue: { timeout_seconds: 86400, expires_at: Date.now() + 86400000, position: null },
    run: { started_at: null },
    workflow_id: "wf-12345678",
    deps: {
      workflow_id: "wf-12345678",
      join: "all",
      depth: 1,
      state: "waiting",
      edges: [
        { after_job_id: "job-remote-1234", after_run_id: "run-remote-1234", on: "completed", state: "waiting" },
        { after_job_id: "job-remote-5678", after_run_id: "run-remote-5678", on: "completed", state: "matched" },
      ],
    },
  };
  assert.equal(queueHint(waitingJob), "Waiting for upstream task");
  const waitingHtml = renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: waitingJob.job_id,
    detail: {
      job: waitingJob,
      workflow: { workflow_id: "wf-12345678", title: "Train pipeline", status: "running", counts: { total: 3, completed: 1 } },
      downstream: [],
    },
    tab: "output",
    grace: 5,
    onSelectJob: () => {},
  }), "en");
  assert.match(waitingHtml, /Waiting for upstream task/);
  assert.doesNotMatch(waitingHtml, /Deadline/);
  assert.match(waitingHtml, /Workflow<\/span><span class="breadcrumb-name">Train pipeline<\/span>/);
  assert.match(waitingHtml, /1\/3 completed/);
  assert.doesNotMatch(waitingHtml, /depth 1/);
  assert.doesNotMatch(waitingHtml, /all upstream/);
  assert.match(waitingHtml, /Upstream \(2\)/);
  assert.match(waitingHtml, /Upstream job-remo/);

  const anyJoinHtml = renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: waitingJob.job_id,
    detail: {
      job: {
        ...waitingJob,
        deps: {
          ...waitingJob.deps,
          join: "any",
          edges: [
            { after_job_id: "job-remote-1234", after_run_id: "run-remote-1234", on: "failed", state: "waiting" },
            { after_job_id: "job-remote-5678", after_run_id: "run-remote-5678", on: "terminal", state: "matched", outcome: { status: "completed" } },
          ],
        },
      },
      downstream: [],
    },
    tab: "output",
    grace: 5,
    onSelectJob: () => {},
  }), "en");
  assert.match(anyJoinHtml, /Any upstream \(2\)/);
  assert.match(anyJoinHtml, /on failure/);
  assert.match(anyJoinHtml, /on end/);

  const skippedLeaf = {
    ...waitingJob,
    job_id: "job-eval-9999",
    status: "cancelled",
    scheduling: null,
    deps: {
      join: "all",
      depth: 2,
      state: "skipped",
      edges: [
        { after_job_id: "job-pull-1234", after_run_id: "run-pull-1234", on: "completed", state: "mismatched" },
      ],
      root_cause: {
        job_id: "job-remote-1234",
        run_id: "run-remote-1234",
        status: "failed",
        exit_code: 7,
      },
    },
  };
  const skippedEn = renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: skippedLeaf.job_id,
    detail: {
      job: skippedLeaf,
      downstream: [{ job_id: "job-clean-5678", title: "Cleanup", status: "completed", state: "satisfied", on: "terminal" }],
    },
    tab: "output",
    grace: 5,
    onSelectJob: () => {},
  }), "en");
  assert.doesNotMatch(skippedEn, /depth 2/);
  assert.match(skippedEn, /Skipped by upstream/);
  assert.match(skippedEn, /Root cause: Failed/);
  assert.match(skippedEn, /Exit code 7/);
  assert.match(skippedEn, /Downstream tasks \(1\)/);
  assert.match(skippedEn, /Cleanup/);

  const skippedZh = renderToStaticMarkup(React.createElement(TaskDetail, {
    selected: skippedLeaf.job_id,
    detail: {
      job: skippedLeaf,
      workflow: { workflow_id: "wf-12345678", title: "训练流水线", status: "failed", counts: { total: 3, completed: 1 } },
      downstream: [{ job_id: "job-clean-5678", title: "Cleanup", status: "completed", state: "satisfied", on: "terminal" }],
    },
    tab: "output",
    grace: 5,
    onSelectJob: () => {},
  }), "zh-CN");
  assert.match(skippedZh, /工作流<\/span><span class="breadcrumb-name">训练流水线<\/span>/);
  assert.match(skippedZh, /因上游结果已跳过/);
  assert.match(skippedZh, /根因：失败/);
  assert.match(skippedZh, /下游任务（1）/);
});
