import test from "node:test";
import assert from "node:assert/strict";
import { filterModels, parsePreferences } from "./ai.js";
import { LocalizedError } from "./i18n.js";

test("model search matches Extra High, native IDs and effort without selecting a lower variant", () => {
  const variants = ["High", "XHigh"].map(level => ({
    id: "gemini-4-neon-" + level.toLowerCase(), name: "Gemini 4 Neon (" + level + ")",
    provider: "antigravity", efforts: [level.toLowerCase()],
  }));
  for (const term of ["Gemini 4 Neon Extra High", "gemini-4-neon-xhigh", "xhigh"]) {
    assert.deepEqual(filterModels(variants, term), [variants[1]]);
  }
  assert.deepEqual(filterModels(variants, "Antigravity"), variants);
});

test("preferences cannot silently discard a line or overwrite a task", () => {
  assert.deepEqual(parsePreferences("review = small\n\ndocs=provider/fast"), {review: "small", docs: "provider/fast"});
  for (const text of ["review", "review=", "=fast", "docs=fast=other", "docs=a\ndocs=b"]) {
    assert.throws(() => parsePreferences(text), LocalizedError);
  }
});

test("task defaults are scoped to the tool, model and workspace", async () => {
  const { taskChoices, emptyAiDraft } = await import("./ai.js");
  const row = { instance:"cli-1", settings:{ default_model:"neon", default_effort:"high", default_permission:"turbo" } };
  const draft = emptyAiDraft();
  assert.deepEqual(taskChoices(row, draft), {
    model:"neon", effort:"high", permission:"turbo", readOnly:false, elevated:true, mode:"workspace-edit",
  });
  const review = { ...draft, isolated:true, permission:"read-only", models:{ "cli-1":"other" } };
  assert.deepEqual(taskChoices(row, review), {
    model:"other", effort:"", permission:"read-only", readOnly:true, elevated:false, mode:"isolated-read-only",
  });
  assert.equal(taskChoices(row, { ...draft, effort:"" }).effort, "");
  assert.equal(taskChoices(row, { ...draft, effort:"low" }).effort, "low");
});

test("handoff limits use UTF-8 bytes and exclude hidden edit paths from read-only tasks", async () => {
  const { taskInput, emptyAiDraft } = await import("./ai.js");
  const draft = { ...emptyAiDraft(), prompt: "🧭".repeat(8192), context: "文".repeat(5461) + "a",
    files: Array.from({length: 64}, (_, i) => `docs/${i}.md`).join("\n"), paths: "  README.md \n\n" };
  const review = taskInput(draft, true);
  assert.equal(review.error, undefined);
  assert.equal(review.promptBytes, 32768);
  assert.equal(review.contextBytes, 16384);
  assert.equal(review.input.context, draft.context);
  assert.equal(review.input.files.length, 64);
  assert.deepEqual(review.input.write_paths, []);
  assert.ok(taskInput(draft, false).error instanceof LocalizedError);
  assert.ok(taskInput({ ...draft, prompt: draft.prompt + "a" }, true).error instanceof LocalizedError);
  assert.ok(taskInput({ ...draft, context: draft.context + "a" }, true).error instanceof LocalizedError);
  const edit = taskInput({ ...draft, files: "  src/home.js\n\n" }, false);
  assert.equal(edit.error, undefined);
  assert.deepEqual(edit.input.files, ["src/home.js"]);
  assert.deepEqual(edit.input.write_paths, ["README.md"]);
});
