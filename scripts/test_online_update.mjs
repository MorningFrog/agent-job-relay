// Behavioral public-CLI fixtures. No real host configuration or registry writes.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { delimiter, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { compareVersions, inspectMarketplace, resolveTargetVersion, run, updateMarketplace } from "../packages/runtime/update.mjs";

test("maintenance commands distinguish timeout, output limit and nonzero exit", async () => {
  await assert.rejects(run(process.execPath, ["-e", "setInterval(() => {}, 1000)"], { timeoutMs: 100 }), /timed out after 0\.1 seconds/);
  await assert.rejects(run(process.execPath, ["-e", "process.stdout.write(Buffer.alloc(4 * 1024 * 1024 + 1))"]), /exceeded the 4 MiB output limit/);
  await assert.rejects(run(process.execPath, ["-e", "console.error('fetch refused'); process.exitCode = 7"]), /failed \(exit code 7\): fetch refused$/);
});

test("maintenance commands identify a native termination signal", { skip: process.platform === "win32" }, async () => {
  await assert.rejects(run(process.execPath, ["-e", "process.kill(process.pid, 'SIGTERM')"]), /failed \(terminated by SIGTERM\)$/);
});

function marketplaceFixture(t) {
  const temporary = fileURLToPath(new URL("../.tmp/", import.meta.url));
  mkdirSync(temporary, { recursive: true });
  const root = mkdtempSync(join(temporary, "marketplace-update-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const git = (...args) => execFileSync("git", ["-C", root, ...args], { encoding: "utf8" }).trim();
  git("init", "--quiet");
  const descriptor = join(root, "plugins/chatgpt/.codex-plugin/plugin.json");
  mkdirSync(dirname(descriptor), { recursive: true });
  writeFileSync(descriptor, JSON.stringify({ version: "0.1.14" }));
  git("add", ".");
  git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false", "commit", "--quiet", "-m", "test: seed marketplace fixture");
  git("-c", "tag.gpgsign=false", "tag", "v0.1.14");
  const source = "https://github.com/MorningFrog/agent-job-relay.git";
  const record = { source_type: "git", source, ref_name: "v0.1.14", sparse_paths: [], revision: git("rev-parse", "HEAD") };
  const recordPath = join(root, ".codex-marketplace-install.json");
  writeFileSync(recordPath, JSON.stringify(record));
  const run = async (program, args, { raw = false } = {}) => {
    if (args[0] === "plugin") return JSON.stringify({ marketplaces: [{ name: "agent-job-relay", root, marketplaceSource: { sourceType: "git", source } }] });
    const output = execFileSync(program, args, { encoding: "utf8" });
    return raw ? output : output.trim();
  };
  return { root, git, descriptor, record, recordPath, inspect: () => inspectMarketplace("codex", run) };
}

function host(version, enabled = true) {
  const state = { version, enabled, calls: [], failAdd: false, loseAck: false };
  state.run = async (_program, args) => {
    state.calls.push(args);
    if (args[1] === "list") {
      if (args[args.indexOf("--marketplace") + 1] !== "agent-job-relay") throw new Error("unrelated marketplace unavailable");
      return JSON.stringify({ installed: state.version ? [{ pluginId: "agent-job-relay@agent-job-relay", version: state.version, enabled: state.enabled }] : [] });
    }
    if (args[1] === "marketplace") {
      if (args[2] === "add" && state.failAdd) throw new Error("injected fetch failure");
      return "{}";
    }
    if (args[1] === "add") {
      state.version = "0.1.14";
      if (state.loseAck) { state.loseAck = false; throw new Error("lost host acknowledgement"); }
      return JSON.stringify({ pluginId: "agent-job-relay@agent-job-relay", version: state.version });
    }
    throw new Error("unexpected host operation");
  };
  return state;
}

test("first installation and an unchanged retry use exact tag/plugin without repeated installation", async () => {
  const h = host(null), stages = [];
  await updateMarketplace("codex", "0.1.14", null, undefined, stage => stages.push(stage), h.run);
  assert(h.calls.some(args => args.includes("v0.1.14")));
  assert.equal(h.calls.filter(args => args[1] === "add").length, 1);
  await updateMarketplace("codex", "0.1.14", { version: "0.1.14" }, true, () => {}, h.run);
  assert.equal(h.calls.filter(args => args[1] === "add").length, 1);
  assert.equal(stages.at(-1), "plugin_verified");
});

test("partial marketplace replacement finishes forward without repeating removal", async () => {
  const h = host("0.1.13"), stages = [];
  h.failAdd = true;
  await assert.rejects(updateMarketplace("codex", "0.1.14", { version: "0.1.13" }, true, stage => stages.push(stage), h.run), error => {
    assert.match(error.message, /fetch failure/);
    assert(error.message.includes("codex plugin marketplace add https://github.com/MorningFrog/agent-job-relay.git --ref v0.1.14 --json"));
    return true;
  });
  assert(stages.includes("marketplace_removed"));
  h.failAdd = false;
  await updateMarketplace("codex", "0.1.14", null, true, () => {}, h.run);
  assert.equal(h.calls.filter(args => args[2] === "remove").length, 1);
  assert.equal(h.version, "0.1.14");
});

test("lost install acknowledgement is reconciled by public reads without replay", async () => {
  const h = host("0.1.13");
  h.loseAck = true;
  await assert.rejects(updateMarketplace("codex", "0.1.14", { version: "0.1.14" }, true, () => {}, h.run), /lost host acknowledgement/);
  await updateMarketplace("codex", "0.1.14", { version: "0.1.14" }, true, () => {}, h.run);
  assert.equal(h.calls.filter(args => args[1] === "add").length, 1);
});

test("disabled outdated plugins are preserved before any host mutation", async () => {
  const h = host("0.1.13", false);
  await assert.rejects(updateMarketplace("codex", "0.1.14", { version: "0.1.13" }, false, () => {}, h.run), /disabled/);
  assert(h.calls.every(args => args[1] === "list"));
});

test("foreign and modified marketplaces fail before replacement", async () => {
  const market = { name: "agent-job-relay", root: "fixture", marketplaceSource: { sourceType: "local", source: "fixture" } };
  await assert.rejects(inspectMarketplace("codex", async () => JSON.stringify({ marketplaces: [market] })), /local or foreign/);
  market.marketplaceSource = { sourceType: "git", source: "https://github.com/MorningFrog/agent-job-relay.git" };
  await assert.rejects(inspectMarketplace("codex", async (_program, args) => args[0] === "plugin" ? JSON.stringify({ marketplaces: [market] }) : " M plugins/chatgpt/relay"), /local changes/);
});

test("clean development checkouts cannot masquerade as matching published versions", async () => {
  const market = { name: "agent-job-relay", root: "fixture", marketplaceSource: { sourceType: "git", source: "https://github.com/MorningFrog/agent-job-relay.git" } };
  const run = async (_program, args) => {
    if (args[0] === "plugin") return JSON.stringify({ marketplaces: [market] });
    if (args.includes("show")) return JSON.stringify({ version: "0.1.14" });
    return "";
  };
  await assert.rejects(inspectMarketplace("codex", run), /matching release tag/);
});

test("Codex's exact untracked installation record permits a released checkout without altering it", async t => {
  const f = marketplaceFixture(t);
  const original = readFileSync(f.recordPath);
  assert.deepEqual(await f.inspect(), { version: "0.1.14", root: f.root });
  assert.deepEqual(readFileSync(f.recordPath), original);
  assert.equal(f.git("status", "--porcelain=v1"), "?? .codex-marketplace-install.json");
  rmSync(f.recordPath);
  assert.deepEqual(await f.inspect(), { version: "0.1.14", root: f.root });
});

test("a PATH directory named git cannot shadow the actual executable", async t => {
  const f = marketplaceFixture(t);
  const shadow = mkdtempSync(join(dirname(f.root), "path-shadow-"));
  mkdirSync(join(shadow, "git"));
  const original = process.env.PATH;
  t.after(() => {
    if (original === undefined) delete process.env.PATH;
    else process.env.PATH = original;
    rmSync(shadow, { recursive: true, force: true });
  });
  process.env.PATH = shadow + delimiter + original;
  assert.deepEqual(await f.inspect(), { version: "0.1.14", root: f.root });
  assert.deepEqual(JSON.parse(readFileSync(f.recordPath)), f.record);
});

test("host metadata never hides tracked, staged or additional untracked user changes", async t => {
  const f = marketplaceFixture(t);
  for (const name of ["notes.txt", ".codex-marketplace-install.json.extra", "nested/.codex-marketplace-install.json", ...(process.platform === "win32" ? [] : ["notes\n?? .codex-marketplace-install.json"])]) {
    const path = join(f.root, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, "user content");
    await assert.rejects(f.inspect(), error => {
      assert(error.message.includes(JSON.stringify(f.root)));
      assert(error.message.includes(`untracked: ${JSON.stringify(name)}`));
      return true;
    });
    assert.equal(readFileSync(path, "utf8"), "user content");
    rmSync(path);
  }
  const descriptor = readFileSync(f.descriptor);
  writeFileSync(f.descriptor, "user content");
  await assert.rejects(f.inspect(), /modified in working tree: "plugins\/chatgpt\/\.codex-plugin\/plugin.json"/);
  assert.equal(readFileSync(f.descriptor, "utf8"), "user content");
  writeFileSync(f.descriptor, descriptor);
  f.git("add", ".codex-marketplace-install.json");
  await assert.rejects(f.inspect(), /added in index: "\.codex-marketplace-install.json"/);
});

test("dirty-check diagnostics show both rename paths and bound long change inventories", async t => {
  const f = marketplaceFixture(t);
  f.git("mv", "plugins/chatgpt/.codex-plugin/plugin.json", "plugins/chatgpt/.codex-plugin/renamed.json");
  await assert.rejects(f.inspect(), /renamed in index: "plugins\/chatgpt\/\.codex-plugin\/plugin.json" -> "plugins\/chatgpt\/\.codex-plugin\/renamed.json"/);
  for (let i = 0; i < 12; i++) writeFileSync(join(f.root, `user-${i}.txt`), "preserve me");
  await assert.rejects(f.inspect(), error => {
    assert.equal(error.message.split("\n").filter(line => line.startsWith("  - ")).length, 11);
    assert(error.message.includes("3 more changed paths"));
    assert(!error.message.includes('untracked: ".codex-marketplace-install.json"'));
    assert(error.message.includes("--cli-only"));
    return true;
  });
});

test("malformed, foreign, stale and sparse installation records remain protected", async t => {
  const f = marketplaceFixture(t);
  for (const [content, reason] of [["{", "not valid JSON"], ["null", "expected a JSON object"], [JSON.stringify({}), "source_type"], ...[
    [{ source_type: "local" }, "source_type"], [{ source: "https://example.invalid/foreign.git" }, "source"],
    [{ ref_name: "v0.1.13" }, "ref_name"], [{ revision: "0".repeat(40) }, "revision"],
    [{ sparse_paths: ["plugins/chatgpt"] }, "sparse_paths"], [{ sparse_paths: null }, "sparse_paths"],
    [{ user_notes: "preserve custom metadata" }, "unrecognized fields"],
  ].map(([override, reason]) => [JSON.stringify({ ...f.record, ...override }), reason]), [" ".repeat(65537), "65536-byte limit"]]) {
    writeFileSync(f.recordPath, content);
    await assert.rejects(f.inspect(), error => {
      assert(error.message.includes(JSON.stringify(f.recordPath)));
      assert(error.message.includes(reason));
      assert(!error.message.includes("preserve custom metadata"));
      return true;
    });
    assert.equal(readFileSync(f.recordPath, "utf8"), content);
  }
  writeFileSync(f.recordPath, JSON.stringify(f.record));
  f.git("tag", "--delete", "v0.1.14");
  await assert.rejects(f.inspect(), /matching release tag/);
});

test("an installation-record symlink cannot authorize marketplace replacement", { skip: process.platform === "win32" }, async t => {
  const f = marketplaceFixture(t);
  const target = join(f.root, ".git", "fixture-record.json");
  writeFileSync(target, JSON.stringify(f.record));
  rmSync(f.recordPath);
  symlinkSync(target, f.recordPath);
  await assert.rejects(f.inspect(), /installation record.*symbolic links are not accepted/);
  assert.deepEqual(JSON.parse(readFileSync(target, "utf8")), f.record);
});

test("version comparison and pre-release target resolution order rcN numerically before stable", async () => {
  const ordered = ["0.6.0", "0.7.0-rc1", "0.7.0-rc2", "0.7.0-rc10", "0.7.0", "0.7.1-rc1"];
  for (let i = 0; i < ordered.length; i++) {
    assert.equal(compareVersions(ordered[i], ordered[i]), 0);
    for (let j = i + 1; j < ordered.length; j++) {
      assert.equal(compareVersions(ordered[i], ordered[j]), -1);
      assert.equal(compareVersions(ordered[j], ordered[i]), 1);
    }
  }
  for (const invalid of ["0.7.0-rc0", "0.7.0-rc01", "0.7.0-alpha.1", "v0.7.0", "01.0.0"]) {
    assert.throws(() => compareVersions(invalid, "0.7.0"), /x\.y\.z-rcN/);
  }
  const npm = tags => async args => {
    if (args[2] === "dist-tags") {
      if (args[1] === "agent-job-relay-runtime") return tags.latest ? JSON.stringify(tags) : "";
      if (args[1] === "agent-job-relay-runtime@next") return tags.next ? JSON.stringify(tags) : "";
    }
    if (args[1].endsWith("@latest")) return JSON.stringify(tags.latest);
    throw new Error("unexpected npm lookup");
  };
  const calls = [];
  const tracking = tags => async args => { calls.push(args); return npm(tags)(args); };
  assert.equal(await resolveTargetVersion({ pre_release: false }, npm({ latest: "0.6.0", next: "0.7.0-rc2" })), "0.6.0");
  assert.equal(await resolveTargetVersion({ pre_release: true }, tracking({ latest: "0.6.0", next: "0.7.0-rc2" })), "0.7.0-rc2");
  assert.equal(calls.length, 1);
  assert.equal(await resolveTargetVersion({ pre_release: true }, npm({ latest: "0.7.0", next: "0.7.0-rc2" })), "0.7.0");
  assert.equal(await resolveTargetVersion({ pre_release: true }, npm({ latest: "0.6.0" })), "0.6.0");
  calls.length = 0;
  assert.equal(await resolveTargetVersion({ pre_release: true }, tracking({ next: "0.7.0-rc10" })), "0.7.0-rc10");
  assert.deepEqual(calls.map(a => a[1]), ["agent-job-relay-runtime", "agent-job-relay-runtime@next"]);
  assert.equal(await resolveTargetVersion({ to: "0.7.0-rc1" }, npm({})), "0.7.0-rc1");
  await assert.rejects(resolveTargetVersion({ pre_release: true }, async () => ""), /empty response/);
  await assert.rejects(resolveTargetVersion({ pre_release: true }, npm({ latest: "0.6.0", next: "0.7.0-beta.1" })), /Unsupported npm next/);
});

test("marketplace inspection and installation accept canonical -rcN pre-release tags", async t => {
  const f = marketplaceFixture(t);
  writeFileSync(f.descriptor, JSON.stringify({ version: "0.7.0-rc1" }));
  f.git("add", "plugins/chatgpt/.codex-plugin/plugin.json");
  f.git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false", "commit", "--quiet", "-m", "test: rc1");
  f.git("-c", "tag.gpgsign=false", "tag", "v0.7.0-rc1");
  writeFileSync(f.recordPath, JSON.stringify({ ...f.record, ref_name: "v0.7.0-rc1", revision: f.git("rev-parse", "HEAD") }));
  assert.deepEqual(await f.inspect(), { version: "0.7.0-rc1", root: f.root });
});
