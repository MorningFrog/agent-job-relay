import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseSync } from "vite";
import zhCN from "./zh-CN.js";
import { displayError, LocalizedError, resolveLocale, translator } from "./i18n.js";

test("the user's saved choice takes precedence over supported browser languages", () => {
  assert.equal(resolveLocale("en", ["zh-Hans", "en-US"]), "en");
  assert.equal(resolveLocale("zh-CN", ["en-GB"]), "zh-CN");
  assert.equal(resolveLocale(null, ["en-GB", "zh-CN"]), "en");
  assert.equal(resolveLocale(null, ["fr-FR", "zh-SG", "en-GB"]), "zh-CN");
  assert.equal(resolveLocale(null, ["zh"]), "zh-CN");
  assert.equal(resolveLocale("obsolete", ["zh-Hant", "zh-TW", "zh-CN"]), "zh-CN");
  assert.equal(resolveLocale(null, ["zh-HK", "de-DE"]), "en");
  assert.equal(resolveLocale(null, []), "en");
});

test("client failures can be relocalized while runtime diagnostics retain their original text", () => {
  const error = new LocalizedError("Request failed ({status})", { status: 503 });
  assert.equal(displayError(error, translator("en")), "Request failed (503)");
  assert.equal(displayError(error, translator("zh-CN")), "请求失败 (503)");
  assert.equal(displayError(new Error("Connecting…"), translator("zh-CN")), "Connecting…");
});

test("translated UI messages have a Chinese entry and preserve named values", () => {
  const placeholders = text => [...text.matchAll(/\{(\w+)\}/g)].map(m => m[1]).sort();
  for (const [key, value] of Object.entries(zhCN)) {
    assert.deepEqual(placeholders(value), placeholders(key), key);
  }

  // Dynamic messages also have rendering tests. Check every literal branch,
  // including labels for options that might never be selected in a UI test.
  const missing = new Set();
  function check(message) {
    if (message?.type === "ConditionalExpression") {
      check(message.consequent);
      check(message.alternate);
    }
    if (message?.type === "Literal" && typeof message.value === "string" && !Object.hasOwn(zhCN, message.value)) {
      missing.add(message.value);
    }
  }
  function visit(node) {
    if (!node || typeof node !== "object") return;
    if (node.type === "CallExpression" && ["t", "notify"].includes(node.callee.name)
      || node.type === "NewExpression" && node.callee.name === "LocalizedError") check(node.arguments[0]);
    for (const child of Object.values(node)) visit(child);
  }
  const root = dirname(fileURLToPath(import.meta.url));
  for (const name of readdirSync(root, { recursive: true })) {
    if (!/\.jsx?$/.test(name) || name === "zh-CN.js") continue;
    const { errors, program } = parseSync(name, readFileSync(join(root, name), "utf8"));
    assert.deepEqual(errors, [], name);
    visit(program);
  }
  assert.deepEqual([...missing], []);
});
