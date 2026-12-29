import assert from "node:assert/strict";
import test from "node:test";
import {
  buildPolicyPayload,
  describePolicyTriggers,
  emptyPolicyForm,
  filterProposals,
  formatBytesCompact,
  formatDurationCompact,
  formatModelLabel,
  groupProposalsByRoot,
  policyToForm,
  proposalCountLabel,
  proposalStatusLabel,
  selectableForDispatch,
  summarizeDigestMetrics,
} from "./insights.js";
import { translator } from "./i18n.js";

test("proposal filters and root grouping isolate skills and project docs cleanly", () => {
  const rows = [
    {
      id: "p1",
      status: "pending",
      target_kind: "skill",
      target_root: "/home/u/.agents/skills",
      target_paths: ["adaptive-planning/SKILL.md"],
      category: "planning",
      title: "Compact TODO items",
      summary: "Archive checked items",
      proposed_change: "Keep TODO short",
    },
    {
      id: "p2",
      status: "applied_in_worktree",
      target_kind: "project_doc",
      target_root: "/data/proj",
      target_paths: ["AGENTS.md"],
      category: "convention",
      title: "Stage git commits",
      summary: "Commit per stage",
      proposed_change: "Add staged git rule",
    },
    {
      id: "p3",
      status: "approved",
      target_kind: "skill",
      target_root: "/home/u/.agents/skills",
      target_paths: ["algorithm-ml-rl-guardrails/SKILL.md"],
      category: "guardrail",
      title: "Check post-filter quotas",
      summary: "Verify admitted subsets",
      proposed_change: "Verify subset quotas",
    },
  ];

  const skillsOnly = filterProposals(rows, { targetKind: "skill" });
  assert.equal(skillsOnly.length, 2);
  assert.equal(selectableForDispatch(rows[0]), true);
  assert.equal(selectableForDispatch(rows[1]), false);
  assert.equal(selectableForDispatch(rows[2]), true);

  const grouped = groupProposalsByRoot(skillsOnly);
  assert.equal(grouped.length, 1);
  assert.equal(grouped[0].target_root, "/home/u/.agents/skills");
  assert.deepEqual(grouped[0].paths, [
    "adaptive-planning/SKILL.md",
    "algorithm-ml-rl-guardrails/SKILL.md",
  ]);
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

test("trigger and digest formatters render concise localized summaries", () => {
  const en = translator("en");
  const zh = translator("zh-CN");

  assert.equal(formatDurationCompact(1800, en), "30 min");
  assert.equal(formatDurationCompact(43200, en), "12 h");
  assert.equal(formatDurationCompact(3600, zh), "1 小时");
  assert.equal(formatBytesCompact(32768), "32 KiB");
  assert.equal(proposalCountLabel(1, en), "1 suggestion");
  assert.equal(proposalCountLabel(3, en), "3 suggestions");
  assert.equal(proposalCountLabel(1, zh), "1 条建议");

  const items = describePolicyTriggers(
    {
      schedule_interval_min: 1440,
      repeated_failure_threshold: 3,
      todo_max_bytes: 32768,
      steering_patterns: ["AGENTS.md", "SKILL.md", "写入", "记住", "guardrail"],
    },
    en,
  );
  assert.deepEqual(
    items.map((x) => `${x.label}: ${x.value}`),
    [
      "Schedule: Every 24 h",
      "Repeated failures: ≥ 3",
      "TODO.md: ≥ 32 KiB",
      "Keywords: AGENTS.md, SKILL.md, 写入, 记住 +1",
    ],
  );

  const pills = summarizeDigestMetrics(
    {
      new_turns: 3,
      new_items: 900,
      compactions: 3,
      repeated_failures_max: 11,
      sleep_poll_events: 25,
    },
    en,
  );
  assert.equal(pills.length, 5);
  assert.equal(pills[3].tone, "danger");
  assert.equal(pills[4].tone, "warn");

  assert.equal(formatModelLabel("agy", "gemini-4-neon-high", null, en), "agy · gemini-4-neon-high");
  assert.equal(formatModelLabel("agy", "", null, en), "agy · default model");
  assert.equal(formatModelLabel("agy", "", null, zh), "agy · 默认模型");
  assert.equal(
    filterProposals(
      [{ title: "T", summary: "S", target_root: "/r", target_paths: [], category: "guardrail", proposed_change: "C", distill_tool: "agy", distill_model: "gemini-4-neon-high" }],
      { query: "gemini-4-neon" },
    ).length,
    1,
  );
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
