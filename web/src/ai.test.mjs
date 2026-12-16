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
