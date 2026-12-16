import { LocalizedError } from "./i18n.js";

export const emptyAiDraft = () => ({
  selected: "",
  models: {},
  filter: "",
  cwd: "",
  effort: null,
  seconds: "1800",
  permission: null,
  isolated: false,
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

export function permissionName(tool, permission, t) {
  if (permission === "full-access") return "Full access";
  if (permission === "turbo") return "Turbo";
  if (permission === "sandbox-edit") return t("Edit and run sandboxed commands");
  if (permission === "edit") return tool === "agy" ? t("Accept edits") : t("Workspace write");
  return t("Read only");
}

export function taskChoices(row, draft) {
  const model = draft.models[row.instance ?? row.tool] ?? row.settings.default_model ?? "";
  const permission = draft.permission ?? row.settings.default_permission;
  const readOnly = permission === "read-only";
  const effort = draft.effort ?? (model === row.settings.default_model ? row.settings.default_effort : null) ?? "";
  const mode = draft.isolated ? (readOnly ? "isolated-read-only" : "isolated") : (readOnly ? "read-only" : "workspace-edit");
  return { model, permission, effort, readOnly, mode, elevated: ["full-access", "turbo"].includes(permission) };
}
