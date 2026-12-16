import { LocalizedError } from "./i18n.js";

export const emptyAiDraft = () => ({
  selected: "",
  models: {},
  filter: "",
  cwd: "",
  effort: "",
  seconds: "1800",
  mode: "read-only",
  paths: "",
  prompt: "",
});

export const lines = text => text.split("\n").map(s => s.trim()).filter(Boolean);

// Antigravity displays "(XHigh)" and publishes "-xhigh" for Extra High.
const normalize = text => text.toLowerCase().replace(/extra[\s-]+high/g, "xhigh")
  .replace(/[()\s-]+/g, " ").trim();

export function filterModels(models, query) {
  const term = normalize(query);
  return models.filter(m => normalize([m.provider, m.name, m.id, ...m.efforts].join(" ")).includes(term));
}

export function parsePreferences(text) {
  const pairs = new Map();
  for (const line of lines(text)) {
    const parts = line.split("=").map(s => s.trim());
    const [name, model] = parts;
    if (parts.length !== 2 || !name || !model || pairs.has(name)) {
      throw new LocalizedError("Use one task=model pair per line and specify each task only once.");
    }
    pairs.set(name, model);
  }
  return Object.fromEntries(pairs);
}
