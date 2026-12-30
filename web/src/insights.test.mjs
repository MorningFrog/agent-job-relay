import assert from "node:assert/strict";
import test from "node:test";
import {
  analysisReasons,
  buildPolicyPayload,
  emptyPolicyForm,
  fileListIssue,
  formatBytesCompact,
  formatDurationCompact,
  policyToForm,
  proposalCountLabel,
  proposalStatusLabel,
  selectableForDispatch,
} from "./insights.js";
import { pathLabels } from "./paths.js";
import { prepareRule } from "./components/improvements/ruleForm.js";
import { translator } from "./i18n.js";

test("only pending, accepted, deferred and failed suggestions can enter edit review", () => {
  for (const status of ["pending", "approved", "snoozed", "apply_failed"]) {
    assert.ok(selectableForDispatch({ status }));
  }
  for (const status of ["applied_in_worktree", "dispatched", "applied", "merged", "rejected", "superseded"]) {
    assert.equal(selectableForDispatch({ status }), false);
  }
});

test("policy payload builder round-trips auto-distill settings and enforces explicit authorization", () => {
  const form = {
    ...emptyPolicyForm(),
    name: "Nightly review",
    enabled: true,
    action_mode: "auto_distill",
    distill_tool: "agy",
    distill_model: "gemini-4-neon-high",
    authorize_auto_distill: true,
    repeated_failure_threshold: "4",
    todo_max_checked: "50",
    min_quota_pct: "25",
  };
  const payload = buildPolicyPayload(form);
  assert.equal(payload.action_mode, "auto_distill");
  assert.equal(payload.authorize_auto_distill, true);
  assert.equal(payload.distill_target.target.tool, "agy");
  assert.equal(payload.distill_target.target.model, "gemini-4-neon-high");
  assert.equal(payload.triggers.repeated_failure_threshold, 4);
  assert.equal(payload.triggers.todo_max_checked, 50);
  assert.equal(payload.min_quota_pct, 25);

  const back = policyToForm({ ...payload, id: "pol-1", policy_authorized_at: 1234 });
  assert.equal(back.id, "pol-1");
  assert.equal(back.authorize_auto_distill, true);
  assert.equal(back.repeated_failure_threshold, "4");

  assert.equal(proposalStatusLabel("applied_in_worktree", translator("zh-CN")), "待合并");
});

test("durations, sizes and counts are localized in the confirmation screens", () => {
  const en = translator("en");
  const zh = translator("zh-CN");

  assert.equal(formatDurationCompact(1800, en), "30 min");
  assert.equal(formatDurationCompact(43200, en), "12 h");
  assert.equal(formatDurationCompact(3600, zh), "1 小时");
  assert.equal(formatBytesCompact(32768), "32 KiB");
  assert.equal(proposalCountLabel(1, en), "1 suggestion");
  assert.equal(proposalCountLabel(3, en), "3 suggestions");
  assert.equal(proposalCountLabel(1, zh), "1 条建议");
});

test("automation history explains saved triggers without guessing from the current rule", () => {
  const reasons = ["schedule_interval_min>=1440", "repeated_failures>=3(max=11)", "todo_bytes>=32768(actual=57344)",
    "sleep_poll>=5(seen=25)", "steering_matches=2", "idle_milestone>=1800s", "new_condition>=3"];
  const en = analysisReasons(reasons, translator("en"));
  assert.equal(en.length, 6);
  assert.match(en[0], /24 h/);
  assert.match(en[1], /11/);
  assert.match(en[2], /56 KiB/);
  assert.match(en[3], /25/);
  assert.match(en[4], /2/);
  assert.match(en[5], /30 min/);
  const zh = analysisReasons(reasons, translator("zh-CN"));
  assert.match(zh[0], /24 小时/);
  assert.match(zh[1], /11 次/);
  assert.deepEqual(analysisReasons(["manual_scan"], translator("en")), []);
});

test("editing a saved rule preserves its model installation and counts separate corrections", () => {
  const policy = {
    name: "Remember", scope_mode: "allowlist", scope_paths: ["/repo/one", "/repo/two"],
    action_mode: "auto_distill", target_ids: ["reference"],
    triggers: { steering_patterns: ["do not", "请记住"], min_steering_matches: 2 },
    distill_target: { target: { tool: "codex", instance: "installation", model: "local", effort: "low" }, timeout_seconds: 90 },
    policy_authorized_at: 1, min_quota_pct: 0,
  };
  const roundTrip = buildPolicyPayload(policyToForm(policy));
  assert.deepEqual(roundTrip.triggers, policy.triggers);
  assert.deepEqual(roundTrip.distill_target.target, policy.distill_target.target);
  assert.deepEqual(roundTrip.scope_paths, policy.scope_paths);
  assert.equal(roundTrip.min_quota_pct, 0);
  const local = buildPolicyPayload({ ...policyToForm(policy), action_mode: "digest_only" });
  assert.equal(local.authorize_auto_distill, false);
  assert.equal(local.distill_target, null);
});

test("edit review and change history agree on which groups write originals", async () => {
  const { editImpact } = await import("./insights.js");
  const groups = [{ is_git_repo: true }, { is_git_repo: false }];
  assert.deepEqual(editImpact(groups, "isolated"), { direct: 1, copies: 1 });
  assert.deepEqual(editImpact(groups, "workspace-edit"), { direct: 2, copies: 0 });
  assert.deepEqual(editImpact(groups.slice(0, 1), "isolated"), { direct: 0, copies: 1 });
});

test("session labels stay short and distinguish matching project names on the same page", () => {
  const paths = ["/work/one/api", "/work/two/api", "/work/one/api", "/work/site",
    "C:\\work\\demo", "D:\\work\\demo", "/", "", "/work/app", "/archive/work/app"];
  const names = pathLabels(paths);
  assert.deepEqual(names.slice(0, 4), ["one/api", "two/api", "one/api", "site"]);
  assert.notEqual(names[4], names[5]);
  assert.equal(names[6], "/");
  assert.equal(names[7], "");
  assert.notEqual(names[8], names[9]);
});

test("file adjustments report the line to fix and match the server's UTF-8 path limit", () => {
  const t = translator("en");
  const limit = "案".repeat(169) + "xy.md";
  assert.equal(fileListIssue(["docs/项目 测试.md", limit], t), "");
  assert.match(fileListIssue(["ok.md", limit + "a"], t), /2.*512/);
  for (const file of ["../README.md", "a/.GiT/log", "nested//test", "./test.md", "/docs/file.md", "a\\test.md", "bad\0name"]) {
    assert.match(fileListIssue(["ok.md", file], translator("zh-CN")), /2/);
  }
  for (const paths of [[], Array(9).fill("a")]) assert.ok(fileListIssue(paths, t));
});

test("a draft rule never previews a substituted default for an invalid visible field", () => {
  const draft = { ...emptyPolicyForm(), name: "Check", repeated_failure_threshold: "3", include_project: true };
  const model = { target: { tool: "codex", model: "example" }, ready: true };
  const check = patch => prepareRule({ ...draft, ...patch }, "failures", model, [], translator("en"));
  for (const patch of [{ repeated_failure_threshold: "" }, { cooldown_sec: "0" }, { min_idle_sec: "60.5" },
    { scope_mode: "allowlist", scope_paths: "relative" }, { action_mode: "auto_distill", max_runs_per_day: "101" },
    { action_mode: "auto_distill", min_quota_pct: "" }, { action_mode: "auto_distill", distill_timeout: "29" }]) {
    assert.ok(check(patch).issue, JSON.stringify(patch));
  }
  const local = check({ max_runs_per_day: "101", scope_paths: "unused", min_quota_pct: "40.5" });
  assert.equal(local.issue, null);
  assert.deepEqual(local.policy.scope_paths, []);
  assert.equal(local.policy.max_runs_per_day, 6);
  assert.equal(local.policy.min_quota_pct, 20);
  assert.equal(local.policy.enabled, false);
  assert.equal(local.policy.authorize_auto_distill, false);
  assert.equal(local.policy.distill_target, null);
  const ai = check({ action_mode: "auto_distill", min_quota_pct: "0", scope_mode: "allowlist", scope_paths: "/repo\n/repo" });
  assert.equal(ai.issue, null);
  assert.equal(ai.policy.min_quota_pct, 0);
  assert.deepEqual(ai.policy.scope_paths, ["/repo"]);
  assert.equal(ai.policy.authorize_auto_distill, false);
});
