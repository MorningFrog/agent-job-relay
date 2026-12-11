import assert from "node:assert/strict";
import test from "node:test";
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
