import React, { useEffect, useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { permissionName, toolName } from "../../ai.js";
import { postJson } from "../../transport.js";
import { JumpLink, Loading, Problem, useDesk } from "./Shared.jsx";

// Listing an installation is deferred until the user asks for an AI operation.
// Never silently replace an unavailable saved tool, model or reasoning effort.
export function useModel({ enabled = true, initial = {}, edit = false } = {}) {
  const { token, active } = useDesk();
  const picker = useRef(null);
  const [choice, setChoice] = useState(initial);
  const [catalog, setCatalog] = useState(null);
  const [listed, setListed] = useState(null);
  const [error, setError] = useState(null);
  const [reload, setReload] = useState(0);
  const retry = () => { setCatalog(null); setListed(null); setReload(n => n + 1); };
  const installations = (catalog || []).filter(row => row.instance && !row.settings.disabled);
  const preferred = installations.find(row => row.default && row.settings.default_model)
    || installations.find(row => row.default && row.tool === "codex") || installations.find(row => row.default) || installations[0];
  const tool = choice.instance ? installations.find(row => row.instance === choice.instance)
    : choice.tool ? installations.find(row => row.tool === choice.tool && row.default) : preferred;
  const id = tool?.instance;
  useEffect(() => {
    if (!enabled || !active) return;
    const controller = new AbortController();
    setCatalog(null);
    setListed(null);
    setError(null);
    postJson("/api/ai", { op: "list" }, token, fetch, controller.signal)
      .then(data => { if (!controller.signal.aborted) setCatalog(data.tools); })
      .catch(e => { if (!controller.signal.aborted) setError(e); });
    return () => controller.abort();
  }, [enabled, active, token, reload]);
  useEffect(() => {
    if (!enabled || !active || !tool) return;
    const ctrl = new AbortController();
    setError(null);
    setListed(null);
    postJson("/api/ai", { op: "models", tool: tool.tool, instance: id, refresh: reload > 0 }, token, fetch, ctrl.signal)
      .then(data => {
        if (ctrl.signal.aborted) return;
        const row = data.tools.find(r => r.instance === id);
        if (row?.status !== "listed") throw new Error(row?.error || "Model list unavailable");
        setListed(row);
      }).catch(e => { if (!ctrl.signal.aborted) setError(e); });
    return () => ctrl.abort();
  }, [enabled, active, token, id, tool, reload]);

  const row = listed?.instance === id ? listed : null;
  const models = (row?.models || []).filter(m => !row.settings.allow.length || row.settings.allow.includes(m.id));
  const configured = row?.settings.default_model;
  const model = choice.model ?? configured ?? "";
  const selected = models.find(m => m.id === model);
  const effort = choice.effort ?? (configured === model ? row?.settings.default_effort : null) ?? "";
  const permission = edit ? choice.permission || "edit" : "read-only";
  const elevated = ["turbo", "full-access"].includes(permission);
  const effortOk = !effort || selected?.efforts?.includes(effort);
  const target = { tool: tool?.tool, instance: id, model, effort: effort || null };
  return {
    picker, target, edit, permission, elevated, installations, tool, models, selected, effortOk, effort, model, configured,
    ready: !!(enabled && selected && effortOk && row.permissions.includes(permission) && !error),
    loading: !error && (!catalog || (tool && !row)), error, retry,
    choose: (key, value) => {
      if (key === "instance") {
        setError(null);
        setListed(null);
        setChoice({ instance: value });
      } else setChoice(prev => ({ ...prev, instance: id, ...key === "model" && { effort: null }, [key]: value }));
    },
  };
}

export function ModelRecovery({ model }) {
  const { t } = useLocale();
  if (model.loading) return <span>{t("Looking for available models…")}</span>;
  return <JumpLink target={model.picker}>
    {model.error || !model.models.length ? t("Check AI settings") : t("Choose an available tool and model")}
  </JumpLink>;
}

export function ModelPicker({ model: m, onChange, children, invalidOption = false }) {
  const { openPage } = useDesk();
  const { t } = useLocale();
  function choose(key, event) {
    m.choose(key, event.target.value);
    onChange?.();
  }
  const unavailable = !m.loading && !m.error && (!m.tool || !m.models.length || !m.selected && m.model);
  const setup = m.error || unavailable || (m.selected && m.effortOk && !m.ready);
  const tools = <div className="rv-row">
    <button type="button" className="rv-link" onClick={() => { m.retry(); onChange?.(); }} disabled={m.loading}>{t("Reload models")}</button>
    <button type="button" className="rv-link" onClick={() => openPage("ai")}>{t("AI task delegation")}</button>
  </div>;
  return <div className="rv-stack tight rv-model" role="group" aria-label={t("AI tool and model")} ref={m.picker} tabIndex={-1}>
    {m.installations.length > 0 && <div className="rv-fields">
      <label>{t("AI tool")}
        <select value={m.tool?.instance || ""} onChange={e => choose("instance", e)}>
          {!m.tool && <option disabled value="">{t("Choose an available tool")}</option>}
          {m.installations.map(row => <option key={row.instance} value={row.instance}>
            {toolName(row.tool, t)}{m.installations.some(r => r !== row && r.tool === row.tool) && " · " + row.path}
          </option>)}
        </select>
      </label>
      <label>{t("Model")}
        <select value={m.selected ? m.model : ""} disabled={!m.models.length} onChange={e => choose("model", e)}>
          <option value="" disabled>{m.loading ? t("Loading models…") : t("Choose a model")}</option>
          {m.models.map(item => <option key={item.id} value={item.id}>
            {item.name && item.name !== item.id ? item.name + " (" + item.id + ")" : item.id}
            {m.configured === item.id && " · " + t("Default")}
          </option>)}
        </select>
      </label>
    </div>}
    {m.loading && <Loading>{t("Looking for available models…")}</Loading>}
    <Problem error={m.error}
      hint={t("Check the installation, sign-in and allowed models in AI task delegation. Then reload the choices.")} />
    {unavailable && <div role="alert" className="rv-note warn">
      {!m.installations.length
        ? t("No AI tool is ready. Install and sign in to a supported tool, or enable one in AI task delegation.")
        : !m.tool ? t("The saved installation is unavailable. Choose another tool or check its settings.")
        : m.models.length ? t("The saved model is unavailable. Choose another model.")
        : t("No allowed models found. Check sign-in and allowed models in AI task delegation.")}
    </div>}
    {!!m.models.length && !m.model && <p className="rv-muted">{t("Choose a model to continue.")}</p>}
    {m.selected && m.effortOk && !m.ready && <p className="rv-warning">{t("This tool does not support the required permission. Choose another tool.")}</p>}
    {m.selected && !m.effortOk && <p className="rv-warning">{t("Choose a reasoning effort supported by this model.")}</p>}
    {setup && tools}
    {(m.selected || children || !setup) && <details open={invalidOption || (m.selected && !m.effortOk) || undefined}>
      <summary>{t("Model options")}{m.edit && m.tool && " · " + permissionName(m.tool.tool, m.permission, t)}</summary>
      {m.selected && (!!m.selected.efforts?.length || !m.effortOk || m.edit) && <div className="rv-fields">
        {(!!m.selected.efforts?.length || !m.effortOk) && <label>{t("Reasoning effort")}
          <select value={m.effort} onChange={e => choose("effort", e)}>
            {!m.effortOk && <option value={m.effort} disabled>{t("{effort} (unavailable)", { effort: m.effort })}</option>}
            <option value="">{t("Model default")}</option>
            {m.selected.efforts?.map(e => <option key={e}>{e}</option>)}
          </select>
        </label>}
        {m.edit && <label>{t("Command permission")}
          <select value={m.permission} onChange={e => choose("permission", e)}>
            {m.tool.permissions.filter(p => p !== "read-only").map(p => <option key={p} value={p}>{permissionName(m.tool.tool, p, t)}</option>)}
          </select>
        </label>}
      </div>}
      {children}
      {!setup && tools}
    </details>}
  </div>;
}
