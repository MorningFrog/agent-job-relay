import React, { useCallback, useEffect, useRef, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { postJson } from "../transport.js";
import { Icon } from "./Icons.jsx";
import {
  PROPOSAL_CATEGORIES,
  PROPOSAL_STATUSES,
  PROPOSAL_TARGET_KINDS,
  buildPolicyPayload,
  categoryLabel,
  describePolicyTriggers,
  digestStatusLabel,
  emptyPolicyForm,
  filterProposals,
  formatDurationCompact,
  formatModelLabel,
  groupProposalsByRoot,
  parseLines,
  policyToForm,
  proposalCountLabel,
  proposalStatusLabel,
  scopeModeLabel,
  selectableForDispatch,
  selectedCountLabel,
  severityLabel,
  summarizeDigestMetrics,
  targetKindLabel,
} from "../insights.js";
import "./InsightsPage.css";

const send = (token, body, signal) => postJson("/api/insights", body, token, fetch, signal);
const sendAi = (token, body, signal) => postJson("/api/ai", body, token, fetch, signal);

export function useInsightsCount(token, page) {
  const [count, setCount] = useState(0);
  useEffect(() => {
    if (!token || page === "insights") return;
    const ctrl = new AbortController();
    let timer;
    async function load() {
      try {
        const data = await send(token, { op: "summary" }, ctrl.signal);
        if (!ctrl.signal.aborted) setCount(data.pending_count || 0);
      } catch {
        if (!ctrl.signal.aborted) setCount(0);
      }
      if (!ctrl.signal.aborted) timer = setTimeout(load, 30000);
    }
    load();
    return () => {
      ctrl.abort();
      clearTimeout(timer);
    };
  }, [token, page]);
  return count;
}

function ModelSelect({
  tool,
  value,
  onChange,
  modelState,
  ariaLabel,
  disabled = false,
  className = "",
}) {
  const { t } = useLocale();
  const models = modelState?.models || [];
  const defaultModel = modelState?.defaultModel || "";
  const loading = modelState?.status === "loading";
  const hasCustomValue = Boolean(value) && !models.some((m) => m.id === value);

  return (
    <select
      aria-label={ariaLabel}
      className={`insights-model-select${className ? ` ${className}` : ""}`}
      value={value}
      disabled={disabled}
      onChange={(e) => onChange(e.target.value)}
    >
      <option value="">
        {defaultModel
          ? t("Default ({model})", { model: defaultModel })
          : loading
            ? t("Loading models…")
            : tool
              ? t("Use {tool} default", { tool })
              : t("Optional model")}
      </option>
      {hasCustomValue && <option value={value}>{value}</option>}
      {models.map((m) => (
        <option key={m.id} value={m.id}>
          {m.name && m.name !== m.id ? `${m.name} (${m.id})` : m.id}
        </option>
      ))}
    </select>
  );
}

function ProposalCard({
  proposal,
  selected,
  showRoot,
  onToggle,
  busy,
  onStatus,
  onSaveEdit,
  onMerge,
  openJob,
}) {
  const { t, date } = useLocale();
  const [editing, setEditing] = useState(false);
  const [rejecting, setRejecting] = useState(false);
  const [rejectReason, setRejectReason] = useState("");
  const [suppressDays, setSuppressDays] = useState("");
  const [draft, setDraft] = useState(null);

  function startEdit() {
    setRejecting(false);
    setDraft({
      title: proposal.title,
      summary: proposal.summary,
      proposed_change: proposal.proposed_change,
      reviewer_note: proposal.reviewer_note || "",
      target_kind: proposal.target_kind,
      target_root: proposal.target_root,
      target_paths: (proposal.target_paths || []).join("\n"),
      category: proposal.category,
      severity: proposal.severity,
    });
    setEditing(true);
  }

  async function saveEdit(e) {
    e.preventDefault();
    const ok = await onSaveEdit(proposal.id, {
      title: draft.title,
      summary: draft.summary,
      proposed_change: draft.proposed_change,
      reviewer_note: draft.reviewer_note,
      target_kind: draft.target_kind,
      target_root: draft.target_root,
      target_paths: parseLines(draft.target_paths),
      category: draft.category,
      severity: draft.severity,
    });
    if (ok) setEditing(false);
  }

  const canSelect = selectableForDispatch(proposal);
  const canReject = ["pending", "approved", "snoozed", "apply_failed"].includes(proposal.status);
  const proposalModel = formatModelLabel(
    proposal.distill_tool,
    proposal.distill_model,
    null,
    t,
  );

  return (
    <article className={`insights-card${selected ? " selected" : ""}`}>
      <div className="insights-card-head">
        <div className="insights-card-title">
          {canSelect && (
            <input
              type="checkbox"
              className="insights-checkbox"
              aria-label={t("Select proposal {title}", { title: proposal.title })}
              checked={selected}
              onChange={() => onToggle(proposal.id)}
            />
          )}
          <span>{proposal.title}</span>
        </div>
        <div className="insights-badges">
          <span className={`insights-chip status-${proposal.status}`}>
            <i />
            {proposalStatusLabel(proposal.status, t)}
          </span>
          <span className={`insights-chip sev-${proposal.severity}`}>
            {severityLabel(proposal.severity, t)}
          </span>
          <span className="insights-chip">{categoryLabel(proposal.category, t)}</span>
          <span className="insights-chip">{targetKindLabel(proposal.target_kind, t)}</span>
        </div>
      </div>

      <div className="insights-meta-row">
        <div className="insights-paths">
          {showRoot && <code className="root-chip">{proposal.target_root}</code>}
          {(proposal.target_paths || []).map((rel) => (
            <code key={rel}>{rel}</code>
          ))}
          {proposalModel && (
            <span
              className="insights-chip tone-model"
              title={t("Distilled by {model}", { model: proposalModel })}
            >
              <Icon name="spark" size={11} />
              {proposalModel}
            </span>
          )}
        </div>
        <span>
          {t("Evidence {count}", { count: proposal.evidence_count || 1 })} ·{" "}
          {t("Updated {date}", { date: date(proposal.updated_at) })}
        </span>
      </div>

      <p className="insights-summary">{proposal.summary}</p>

      <div className="insights-change-box">
        <div className="insights-change-label">{t("Proposed change")}</div>
        <p className="insights-change-text">{proposal.proposed_change}</p>
      </div>

      {proposal.reviewer_note && (
        <div className="insights-reviewer-note">
          <strong>{t("Reviewer note")}:</strong> {proposal.reviewer_note}
        </div>
      )}

      {proposal.apply_error && <p className="error">{proposal.apply_error}</p>}

      {proposal.worktree_path && (
        <div className="insights-paths">
          <strong>{t("Worktree")}:</strong>
          <code>{proposal.worktree_path}</code>
          {(proposal.changed_files || []).map((f) => (
            <code key={f}>{f}</code>
          ))}
        </div>
      )}

      {proposal.evidence?.length > 0 && (
        <details className="insights-disclosure">
          <summary>
            {t("Supporting evidence ({count})", { count: proposal.evidence.length })}
          </summary>
          <div className="insights-evidence">
            {proposal.evidence.map((ev, i) => {
              const evModel = formatModelLabel(ev.distill_tool, ev.distill_model, null, t);
              return (
                <div key={`${ev.digest_id}-${i}`} className="insights-evidence-item">
                  <div className="insights-evidence-meta">
                    <code title={ev.thread_id}>{ev.thread_id}</code>
                    {ev.turn_id && <code title={ev.turn_id}>{ev.turn_id}</code>}
                    {evModel && (
                      <span className="insights-chip tone-model">
                        <Icon name="spark" size={10} />
                        {evModel}
                      </span>
                    )}
                    <span>{date(ev.observed_at)}</span>
                  </div>
                  {ev.excerpt && <p className="insights-evidence-quote">{ev.excerpt}</p>}
                </div>
              );
            })}
          </div>
        </details>
      )}

      {editing && draft && (
        <form className="insights-drawer" onSubmit={saveEdit}>
          <div className="insights-drawer-head">
            <div>
              <h3>{t("Edit & re-route")}</h3>
            </div>
            <button
              type="button"
              className="icon-button"
              aria-label={t("Close")}
              onClick={() => setEditing(false)}
            >
              <Icon name="close" size={16} />
            </button>
          </div>
          <div className="insights-form-grid cols-2">
            <label>
              {t("Title")}
              <input
                value={draft.title}
                onChange={(e) => setDraft({ ...draft, title: e.target.value })}
                required
              />
            </label>
            <label>
              {t("Target root path")}
              <input
                value={draft.target_root}
                onChange={(e) => setDraft({ ...draft, target_root: e.target.value })}
                required
              />
            </label>
          </div>
          <div className="insights-form-grid cols-3">
            <label>
              {t("Target kind")}
              <select
                value={draft.target_kind}
                onChange={(e) => setDraft({ ...draft, target_kind: e.target.value })}
              >
                {PROPOSAL_TARGET_KINDS.map((k) => (
                  <option key={k} value={k}>
                    {targetKindLabel(k, t)}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {t("Category")}
              <select
                value={draft.category}
                onChange={(e) => setDraft({ ...draft, category: e.target.value })}
              >
                {PROPOSAL_CATEGORIES.map((c) => (
                  <option key={c} value={c}>
                    {categoryLabel(c, t)}
                  </option>
                ))}
              </select>
            </label>
            <label>
              {t("Reviewer note")}
              <input
                value={draft.reviewer_note}
                onChange={(e) => setDraft({ ...draft, reviewer_note: e.target.value })}
              />
            </label>
          </div>
          <label>
            {t("Target relative files (one per line)")}
            <textarea
              rows={2}
              value={draft.target_paths}
              onChange={(e) => setDraft({ ...draft, target_paths: e.target.value })}
              required
            />
          </label>
          <label>
            {t("Rationale summary")}
            <textarea
              rows={2}
              value={draft.summary}
              onChange={(e) => setDraft({ ...draft, summary: e.target.value })}
              required
            />
          </label>
          <label>
            {t("Proposed change")}
            <textarea
              rows={4}
              value={draft.proposed_change}
              onChange={(e) => setDraft({ ...draft, proposed_change: e.target.value })}
              required
            />
          </label>
          <div className="insights-actions">
            <button type="submit" className="button primary" disabled={busy}>
              {t("Save proposal")}
            </button>
            <button type="button" className="button" onClick={() => setEditing(false)}>
              {t("Cancel")}
            </button>
          </div>
        </form>
      )}

      {rejecting && (
        <div className="insights-drawer">
          <div className="insights-form-grid cols-2">
            <label>
              {t("Rejection reason (optional)")}
              <input
                value={rejectReason}
                onChange={(e) => setRejectReason(e.target.value)}
                placeholder={t("Already covered or project-specific noise")}
              />
            </label>
            <label>
              {t("Suppress duplicates for days (blank = indefinitely)")}
              <input
                type="number"
                min="1"
                value={suppressDays}
                onChange={(e) => setSuppressDays(e.target.value)}
              />
            </label>
          </div>
          <div className="insights-actions">
            <button
              type="button"
              className="button danger"
              disabled={busy}
              onClick={async () => {
                const days = suppressDays.trim() ? Number(suppressDays) : null;
                await onStatus(proposal.id, "rejected", rejectReason || null, days);
                setRejecting(false);
              }}
            >
              {t("Confirm reject")}
            </button>
            <button type="button" className="button" onClick={() => setRejecting(false)}>
              {t("Cancel")}
            </button>
          </div>
        </div>
      )}

      <div className="insights-card-footer">
        <div className="insights-actions">
          {proposal.status === "applied_in_worktree" && (
            <button
              type="button"
              className="button primary"
              disabled={busy}
              onClick={() => onMerge(proposal.id)}
            >
              {t("Merge from worktree")}
            </button>
          )}
          {proposal.status === "pending" && (
            <button
              type="button"
              className="button accent"
              disabled={busy}
              onClick={() => onStatus(proposal.id, "approved")}
            >
              {t("Approve")}
            </button>
          )}
          {canSelect && (
            <button type="button" className="button" disabled={busy} onClick={startEdit}>
              {t("Edit & re-route")}
            </button>
          )}
          {["pending", "approved"].includes(proposal.status) && (
            <button
              type="button"
              className="button"
              disabled={busy}
              onClick={() => onStatus(proposal.id, "snoozed")}
            >
              {t("Snooze")}
            </button>
          )}
          {["rejected", "snoozed", "superseded", "apply_failed"].includes(proposal.status) && (
            <button
              type="button"
              className="button"
              disabled={busy}
              onClick={() => onStatus(proposal.id, "pending")}
            >
              {t("Reopen")}
            </button>
          )}
          {proposal.apply_job_id && openJob && (
            <button
              type="button"
              className="button"
              onClick={() => openJob(proposal.apply_job_id)}
            >
              {t("Open AI job")}
            </button>
          )}
        </div>
        {canReject && (
          <button
            type="button"
            className="button danger"
            disabled={busy}
            onClick={() => {
              setEditing(false);
              setRejecting((v) => !v);
            }}
          >
            {t("Reject")}
          </button>
        )}
      </div>
    </article>
  );
}

export function InsightsPage({ token, openJob }) {
  const { t, date, formatError } = useLocale();
  const [tab, setTab] = useState("proposals");
  const [data, setData] = useState(null);
  const [tools, setTools] = useState([]);
  const [modelsByTool, setModelsByTool] = useState({});
  const fetchedToolsRef = useRef(new Set());
  const policyFormRef = useRef(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");

  // Proposal filters & batch selection
  const [statusFilter, setStatusFilter] = useState("all");
  const [kindFilter, setKindFilter] = useState("all");
  const [catFilter, setCatFilter] = useState("all");
  const [query, setQuery] = useState("");
  const [grouped, setGrouped] = useState(true);
  const [selectedIds, setSelectedIds] = useState([]);

  // Dispatch drawer state
  const [dispatchOpen, setDispatchOpen] = useState(false);
  const [dispatchPreview, setDispatchPreview] = useState([]);
  const [dispatchForm, setDispatchForm] = useState({
    tool: "agy",
    model: "",
    effort: "",
    preference: "",
    mode: "isolated",
    permission: "edit",
    git_commit: false,
    reviewer_note: "",
    user_authorized: false,
  });

  // Policy form state
  const [policyForm, setPolicyForm] = useState(emptyPolicyForm);
  const [policyFormOpen, setPolicyFormOpen] = useState(false);

  // Target form & manual scan state
  const [targetForm, setTargetForm] = useState({
    kind: "skill_root",
    name: "",
    root_path: "",
  });
  const [pickingDirectory, setPickingDirectory] = useState(false);
  const [pickerError, setPickerError] = useState("");
  const [scanDistillTool, setScanDistillTool] = useState("");
  const [scanDistillModel, setScanDistillModel] = useState("");

  async function pickDirectory() {
    setPickingDirectory(true);
    setPickerError("");
    try {
      const { path } = await postJson("/api/insights/pick-directory", {}, token);
      if (path) setTargetForm((form) => ({ ...form, root_path: path }));
    } catch (e) {
      setPickerError(
        e.status === 409
          ? "A folder picker is already open."
          : "Could not open the folder picker. Enter the absolute path manually.",
      );
    } finally {
      setPickingDirectory(false);
    }
  }

  const load = useCallback(async () => {
    if (!token) return;
    try {
      const [ov, aiList] = await Promise.all([
        send(token, { op: "overview" }),
        sendAi(token, { op: "list" }).catch(() => ({ tools: [] })),
      ]);
      setData(ov);
      setTools(aiList.tools || []);
      setError("");
    } catch (e) {
      setError(formatError(e));
    }
  }, [token, formatError]);

  useEffect(() => {
    load();
  }, [load]);

  async function mutate(body, successMessage) {
    setBusy(true);
    setError("");
    try {
      const res = await send(token, body);
      if (successMessage) setNotice(successMessage);
      await load();
      return res;
    } catch (e) {
      setError(formatError(e));
      return null;
    } finally {
      setBusy(false);
    }
  }

  const proposals = data?.proposals || [];
  const policies = data?.policies || [];
  const targets = data?.targets || [];
  const digests = data?.digests || [];
  const dispatches = data?.dispatches || [];

  const targetByRoot = new Map(targets.map((tg) => [tg.root_path, tg]));
  const availableTools = tools.filter((row) => row.status !== "not_installed");
  const toolOptions = availableTools.length
    ? availableTools
    : [{ tool: "agy" }, { tool: "codex" }];
  const defaultToolName = toolOptions[0]?.tool || "agy";

  const ensureModelsForTool = useCallback(
    async (toolName) => {
      if (!token || !toolName || fetchedToolsRef.current.has(toolName)) return;
      const row = tools.find(
        (item) => item.tool === toolName && item.status !== "not_installed",
      );
      if (!row?.instance) return;
      fetchedToolsRef.current.add(toolName);
      setModelsByTool((prev) => ({
        ...prev,
        [toolName]: {
          status: "loading",
          models: prev[toolName]?.models || [],
          defaultModel: row.settings?.default_model || "",
          preferences: row.settings?.preferences || {},
        },
      }));
      try {
        const res = await sendAi(token, {
          op: "models",
          tool: toolName,
          instance: row.instance,
          refresh: false,
        });
        const match =
          res?.tools?.find((item) => item.instance === row.instance) ||
          res?.tools?.find((item) => item.tool === toolName) ||
          res?.tools?.[0];
        setModelsByTool((prev) => ({
          ...prev,
          [toolName]: {
            status: "loaded",
            models: match?.models || [],
            defaultModel:
              match?.settings?.default_model || row.settings?.default_model || "",
            preferences:
              match?.settings?.preferences || row.settings?.preferences || {},
          },
        }));
      } catch {
        setModelsByTool((prev) => ({
          ...prev,
          [toolName]: {
            status: "error",
            models: prev[toolName]?.models || [],
            defaultModel: row.settings?.default_model || "",
            preferences: row.settings?.preferences || {},
          },
        }));
      }
    },
    [token, tools],
  );

  useEffect(() => {
    if (!tools.length) return;
    if (dispatchOpen && dispatchForm.tool) {
      ensureModelsForTool(dispatchForm.tool);
    }
  }, [dispatchOpen, dispatchForm.tool, tools, ensureModelsForTool]);

  useEffect(() => {
    if (!tools.length) return;
    if (policyFormOpen && policyForm.action_mode === "auto_distill") {
      ensureModelsForTool(policyForm.distill_tool || defaultToolName);
    }
  }, [
    policyFormOpen,
    policyForm.action_mode,
    policyForm.distill_tool,
    defaultToolName,
    tools,
    ensureModelsForTool,
  ]);

  useEffect(() => {
    if (!tools.length) return;
    if (tab === "targets") {
      ensureModelsForTool(scanDistillTool || defaultToolName);
    }
  }, [tab, scanDistillTool, defaultToolName, tools, ensureModelsForTool]);

  function openPolicyEditor(nextForm) {
    setPolicyForm(nextForm);
    setPolicyFormOpen(true);
    setTimeout(() => {
      policyFormRef.current?.scrollIntoView?.({
        behavior: "smooth",
        block: "nearest",
      });
    }, 0);
  }

  const filtered = filterProposals(proposals, {
    status: statusFilter,
    targetKind: kindFilter,
    category: catFilter,
    query,
  });
  const groupedProposals = groupProposalsByRoot(filtered);
  const selectableVisible = filtered.filter(selectableForDispatch);
  const allVisibleSelected =
    selectableVisible.length > 0 &&
    selectableVisible.every((p) => selectedIds.includes(p.id));
  const hasActiveFilters =
    statusFilter !== "all" ||
    kindFilter !== "all" ||
    catFilter !== "all" ||
    Boolean(query.trim());

  const selectedRootCount = new Set(
    proposals
      .filter((p) => selectedIds.includes(p.id))
      .map((p) => p.target_root || ""),
  ).size;

  const pendingCount = data?.pending_count ?? 0;
  const readyCount = proposals.filter((p) =>
    ["approved", "applied_in_worktree", "applied", "merged"].includes(p.status),
  ).length;
  const worktreeCount = proposals.filter(
    (p) => p.status === "applied_in_worktree",
  ).length;
  const enabledPolicies = policies.filter((p) => p.enabled).length;

  function clearFilters() {
    setStatusFilter("all");
    setKindFilter("all");
    setCatFilter("all");
    setQuery("");
  }

  function toggleSelect(id) {
    setSelectedIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  }

  function toggleSelectMany(list) {
    const ids = list.filter(selectableForDispatch).map((p) => p.id);
    if (!ids.length) return;
    const allChecked = ids.every((id) => selectedIds.includes(id));
    setSelectedIds((prev) =>
      allChecked
        ? prev.filter((id) => !ids.includes(id))
        : [...new Set([...prev, ...ids])],
    );
  }

  async function openDispatchDrawer() {
    if (!selectedIds.length) return;
    setBusy(true);
    setError("");
    try {
      const prev = await send(token, {
        op: "preview_dispatch",
        proposal_ids: selectedIds,
      });
      setDispatchPreview(prev.groups || []);
      setDispatchOpen(true);
    } catch (e) {
      setError(formatError(e));
    } finally {
      setBusy(false);
    }
  }

  async function submitDispatch(e) {
    e.preventDefault();
    const res = await mutate(
      {
        op: "dispatch",
        request: {
          proposal_ids: selectedIds,
          target: {
            tool: dispatchForm.tool,
            instance: null,
            model: dispatchForm.model.trim(),
            effort: dispatchForm.effort.trim() || null,
          },
          preference: dispatchForm.preference.trim() || null,
          mode: dispatchForm.mode,
          permission: dispatchForm.permission,
          git_commit: dispatchForm.git_commit,
          reviewer_note: dispatchForm.reviewer_note.trim() || null,
          timeout_seconds: 600,
          user_authorized: dispatchForm.user_authorized,
        },
      },
      t("Unified AI delegation dispatched for selected proposals."),
    );
    if (res) {
      setDispatchOpen(false);
      setSelectedIds([]);
      setDispatchForm((f) => ({ ...f, user_authorized: false }));
    }
  }

  function renderProposalCard(p, showRoot) {
    return (
      <ProposalCard
        key={p.id}
        proposal={p}
        selected={selectedIds.includes(p.id)}
        showRoot={showRoot}
        onToggle={toggleSelect}
        busy={busy}
        openJob={openJob}
        onStatus={(id, status, reason = null, suppress_days = null) =>
          mutate({
            op: "set_proposal_status",
            id,
            status,
            reason,
            suppress_days,
          })
        }
        onSaveEdit={(id, edit) =>
          mutate({ op: "edit_proposal", id, edit }, t("Proposal updated."))
        }
        onMerge={(id) =>
          mutate(
            { op: "merge_worktree", id, keep_worktree: false },
            t("Worktree changes merged into target repository."),
          )
        }
      />
    );
  }

  return (
    <div className="insights-page">
      {error && (
        <div className="error" role="alert">
          <span>{error}</span>
          <button
            type="button"
            className="icon-button"
            aria-label={t("Dismiss message")}
            onClick={() => setError("")}
          >
            <Icon name="close" size={16} />
          </button>
        </div>
      )}
      {notice && (
        <div className="insights-notice" role="status">
          <span>{notice}</span>
          <button type="button" className="button" onClick={() => setNotice("")}>
            {t("Dismiss")}
          </button>
        </div>
      )}

      <div className="insights-topbar">
        <div className="insights-tab-group" role="tablist" aria-label={t("Insights sections")}>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "proposals"}
            onClick={() => setTab("proposals")}
          >
            <span>{t("Proposals")}</span>
            <span className={`insights-tab-count${pendingCount > 0 ? " has-pending" : ""}`}>
              {pendingCount}
            </span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "policies"}
            onClick={() => setTab("policies")}
          >
            <span>{t("Trigger policies")}</span>
            <span className="insights-tab-count">{policies.length}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "targets"}
            onClick={() => setTab("targets")}
          >
            <span>{t("Targets & digests")}</span>
            <span className="insights-tab-count">{digests.length}</span>
          </button>
        </div>

        <div className="insights-topbar-meta">
          {(data?.active_distillations ?? 0) > 0 && (
            <span className="insights-chip status-distilling">
              <i />
              {t("Distilling ({count})", { count: data.active_distillations })}
            </span>
          )}
          <span
            className={`badge runtime-connection ${data?.codex_connected ? "connected" : "disconnected"}`}
          >
            <i />
            {data?.codex_connected ? t("Codex connected") : t("Codex disconnected")}
          </span>
          <button type="button" className="button" disabled={busy} onClick={load}>
            <Icon name="pulse" size={14} />
            {t("Refresh status")}
          </button>
        </div>
      </div>

      <div className="insights-kpi-strip">
        <button
          type="button"
          className="insights-kpi-card"
          onClick={() => {
            setTab("proposals");
            setStatusFilter("pending");
          }}
        >
          <span className="insights-kpi-label">{t("Pending review")}</span>
          <span className={`insights-kpi-value${pendingCount > 0 ? " accent" : ""}`}>
            {pendingCount}
          </span>
          <span className="insights-kpi-sub">
            {proposalCountLabel(proposals.length, t)}
          </span>
        </button>

        <button
          type="button"
          className="insights-kpi-card"
          onClick={() => {
            setTab("proposals");
            setStatusFilter(worktreeCount > 0 ? "applied_in_worktree" : "all");
          }}
        >
          <span className="insights-kpi-label">{t("Approved & applied")}</span>
          <span className={`insights-kpi-value${readyCount > 0 ? " good" : ""}`}>
            {readyCount}
          </span>
          <span className="insights-kpi-sub">
            {worktreeCount > 0
              ? t("{count} awaiting worktree merge", { count: worktreeCount })
              : t("{count} unified dispatches", { count: dispatches.length })}
          </span>
        </button>

        <button
          type="button"
          className="insights-kpi-card"
          onClick={() => setTab("policies")}
        >
          <span className="insights-kpi-label">{t("Active policies")}</span>
          <span className="insights-kpi-value">{enabledPolicies}</span>
          <span className="insights-kpi-sub">
            {t("{enabled} of {total} enabled", {
              enabled: enabledPolicies,
              total: policies.length,
            })}
          </span>
        </button>

        <button
          type="button"
          className="insights-kpi-card"
          onClick={() => setTab("targets")}
        >
          <span className="insights-kpi-label">{t("Knowledge targets")}</span>
          <span className="insights-kpi-value">{targets.length}</span>
          <span className="insights-kpi-sub">
            {t("{targets} targets · {digests} digests", {
              targets: targets.length,
              digests: digests.length,
            })}
          </span>
        </button>
      </div>

      {tab === "proposals" && (
        <section className="panel">
          <div className="insights-toolbar">
            <div className="search">
              <Icon name="search" size={14} />
              <input
                type="search"
                aria-label={t("Search proposals…")}
                placeholder={t("Search proposals…")}
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
              {query && (
                <button
                  type="button"
                  className="icon-button search-clear"
                  aria-label={t("Clear search")}
                  onClick={() => setQuery("")}
                >
                  <Icon name="close" size={13} />
                </button>
              )}
            </div>
            <select
              aria-label={t("Filter by proposal status")}
              value={statusFilter}
              onChange={(e) => setStatusFilter(e.target.value)}
            >
              <option value="all">{t("All statuses")}</option>
              {PROPOSAL_STATUSES.map((s) => (
                <option key={s} value={s}>
                  {proposalStatusLabel(s, t)}
                </option>
              ))}
            </select>
            <select
              aria-label={t("Filter by target kind")}
              value={kindFilter}
              onChange={(e) => setKindFilter(e.target.value)}
            >
              <option value="all">{t("All targets")}</option>
              {PROPOSAL_TARGET_KINDS.map((k) => (
                <option key={k} value={k}>
                  {targetKindLabel(k, t)}
                </option>
              ))}
            </select>
            <select
              aria-label={t("Filter by category")}
              value={catFilter}
              onChange={(e) => setCatFilter(e.target.value)}
            >
              <option value="all">{t("All categories")}</option>
              {PROPOSAL_CATEGORIES.map((c) => (
                <option key={c} value={c}>
                  {categoryLabel(c, t)}
                </option>
              ))}
            </select>

            <div className="insights-toolbar-right">
              <label className="insights-check">
                <input
                  type="checkbox"
                  checked={grouped}
                  onChange={(e) => setGrouped(e.target.checked)}
                />
                <span>{t("Group by target root")}</span>
              </label>
              {selectableVisible.length > 0 && (
                <button
                  type="button"
                  className="button"
                  onClick={() => toggleSelectMany(selectableVisible)}
                >
                  {allVisibleSelected ? t("Clear selection") : t("Select all")}
                </button>
              )}
              {hasActiveFilters && (
                <button type="button" className="text-action" onClick={clearFilters}>
                  {t("Clear filters")}
                </button>
              )}
            </div>
          </div>

          {selectedIds.length > 0 && (
            <div className="insights-batch-bar">
              <div className="insights-batch-summary">
                <strong>{selectedCountLabel(selectedIds.length, t)}</strong>
                <span>
                  ·{" "}
                  {selectedRootCount === 1
                    ? t("1 target root")
                    : t("across {count} target roots", { count: selectedRootCount })}
                </span>
              </div>
              <div className="insights-actions">
                <button
                  type="button"
                  className="button primary"
                  disabled={busy}
                  onClick={openDispatchDrawer}
                >
                  {t("Approve & send unified message")}
                </button>
                <button
                  type="button"
                  className="button"
                  onClick={() => {
                    setSelectedIds([]);
                    setDispatchOpen(false);
                  }}
                >
                  {t("Clear selection")}
                </button>
              </div>
            </div>
          )}

          {dispatchOpen && (
            <form className="insights-drawer" onSubmit={submitDispatch}>
              <div className="insights-drawer-head">
                <div>
                  <h3>{t("Unified AI delegation dispatch")}</h3>
                  <p>
                    {t(
                      "Selected proposals are auto-grouped by target root so each repository receives one unified prompt.",
                    )}
                  </p>
                </div>
                <button
                  type="button"
                  className="icon-button"
                  aria-label={t("Close")}
                  onClick={() => setDispatchOpen(false)}
                >
                  <Icon name="close" size={16} />
                </button>
              </div>

              <div className="insights-dispatch-groups">
                {dispatchPreview.map((g) => (
                  <div key={g.target_root} className="insights-dispatch-group">
                    <div className="insights-dispatch-group-head">
                      <span className="insights-group-root">{g.target_root}</span>
                      <div className="insights-badges">
                        <span className="insights-chip">
                          {proposalCountLabel(g.count, t)}
                        </span>
                        <span
                          className={`insights-chip ${g.is_git_repo ? "tone-git" : "tone-nongit"}`}
                        >
                          {g.is_git_repo
                            ? t("Git repo (default isolated worktree)")
                            : t("Non-Git doc root (SHA-256 snapshot verification)")}
                        </span>
                      </div>
                    </div>
                    <div className="insights-paths">
                      {(g.write_paths || []).map((w) => (
                        <code key={w}>{w}</code>
                      ))}
                    </div>
                  </div>
                ))}
              </div>

              <div className="insights-form-grid cols-3">
                <label>
                  {t("AI tool")}
                  <select
                    value={dispatchForm.tool}
                    onChange={(e) =>
                      setDispatchForm({
                        ...dispatchForm,
                        tool: e.target.value,
                        model: "",
                        preference: "",
                      })
                    }
                  >
                    {toolOptions.map((row) => (
                      <option key={row.instance || row.tool} value={row.tool}>
                        {row.tool}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  {t("Model (blank = configured default)")}
                  <ModelSelect
                    tool={dispatchForm.tool}
                    value={dispatchForm.model}
                    onChange={(model) =>
                      setDispatchForm({ ...dispatchForm, model, preference: model ? "" : dispatchForm.preference })
                    }
                    modelState={modelsByTool[dispatchForm.tool]}
                    ariaLabel={t("Model (blank = configured default)")}
                  />
                </label>
                <label>
                  {t("Task preference (optional)")}
                  <input
                    value={dispatchForm.preference}
                    onChange={(e) =>
                      setDispatchForm({
                        ...dispatchForm,
                        preference: e.target.value,
                        model: e.target.value.trim() ? "" : dispatchForm.model,
                      })
                    }
                  />
                </label>
              </div>

              <div className="insights-form-grid cols-2">
                <label>
                  {t("Workspace mode (Git repos)")}
                  <select
                    value={dispatchForm.mode}
                    onChange={(e) =>
                      setDispatchForm({ ...dispatchForm, mode: e.target.value })
                    }
                  >
                    <option value="isolated">
                      {t("Isolated Git worktree (recommended)")}
                    </option>
                    <option value="workspace-edit">{t("Direct workspace edit")}</option>
                  </select>
                </label>
                <label>
                  {t("Command permission")}
                  <select
                    value={dispatchForm.permission}
                    onChange={(e) =>
                      setDispatchForm({ ...dispatchForm, permission: e.target.value })
                    }
                  >
                    <option value="edit">edit</option>
                    <option value="sandbox-edit">sandbox-edit</option>
                    <option value="turbo">turbo</option>
                    <option value="full-access">full-access</option>
                  </select>
                </label>
              </div>

              <label>
                {t("Unified reviewer instructions (optional)")}
                <textarea
                  rows={2}
                  value={dispatchForm.reviewer_note}
                  onChange={(e) =>
                    setDispatchForm({ ...dispatchForm, reviewer_note: e.target.value })
                  }
                />
              </label>

              <div className="insights-auth-box">
                <div className="insights-auth-checks">
                  <label className="insights-check">
                    <input
                      type="checkbox"
                      checked={dispatchForm.git_commit}
                      onChange={(e) =>
                        setDispatchForm({ ...dispatchForm, git_commit: e.target.checked })
                      }
                    />
                    <span>{t("Authorize local Git commit in worktree/repo")}</span>
                  </label>
                  <label className="insights-check">
                    <input
                      type="checkbox"
                      checked={dispatchForm.user_authorized}
                      onChange={(e) =>
                        setDispatchForm({
                          ...dispatchForm,
                          user_authorized: e.target.checked,
                        })
                      }
                    />
                    <span>
                      {t(
                        "I authorize delegating these approved edits with the selected tool and permissions",
                      )}
                    </span>
                  </label>
                </div>
                <div className="insights-actions">
                  <button
                    type="button"
                    className="button"
                    onClick={() => setDispatchOpen(false)}
                  >
                    {t("Cancel")}
                  </button>
                  <button
                    type="submit"
                    className="button primary"
                    disabled={busy || !dispatchForm.user_authorized}
                  >
                    {t("Send unified message")}
                  </button>
                </div>
              </div>
            </form>
          )}

          <div className="insights-list">
            {filtered.length === 0 ? (
              <div className="insights-empty">
                <Icon name="spark" size={28} />
                <h3>{t("No matching proposals")}</h3>
                <p>
                  {t(
                    "No workflow proposals match the current filter. Enable a trigger policy or run a manual scan under Targets & digests.",
                  )}
                </p>
                {hasActiveFilters && (
                  <button type="button" className="button" onClick={clearFilters}>
                    {t("Clear filters")}
                  </button>
                )}
              </div>
            ) : grouped ? (
              groupedProposals.map((group) => {
                const targetMeta = targetByRoot.get(group.target_root);
                const groupSelectable = group.proposals.filter(selectableForDispatch);
                const groupAllChecked =
                  groupSelectable.length > 0 &&
                  groupSelectable.every((p) => selectedIds.includes(p.id));
                return (
                  <div key={group.target_root} className="insights-group">
                    <div className="insights-group-header">
                      <div className="insights-group-title">
                        {groupSelectable.length > 0 && (
                          <input
                            type="checkbox"
                            className="insights-checkbox"
                            aria-label={t("Select all in {root}", {
                              root: group.target_root,
                            })}
                            checked={groupAllChecked}
                            onChange={() => toggleSelectMany(group.proposals)}
                          />
                        )}
                        <span className="insights-group-root">{group.target_root}</span>
                        {targetMeta && (
                          <span
                            className={`insights-chip ${targetMeta.is_git_repo ? "tone-git" : "tone-nongit"}`}
                          >
                            {targetMeta.is_git_repo
                              ? "Git"
                              : t("Non-Git (snapshot hash)")}
                          </span>
                        )}
                      </div>
                      <span className="insights-group-count">
                        {proposalCountLabel(group.proposals.length, t)}
                      </span>
                    </div>
                    {group.proposals.map((p) => renderProposalCard(p, false))}
                  </div>
                );
              })
            ) : (
              filtered.map((p) => renderProposalCard(p, true))
            )}
          </div>

          {dispatches.length > 0 && (
            <div className="insights-dispatches">
              <div className="insights-dispatches-title">
                {t("Recent unified dispatches")} ({dispatches.length})
              </div>
              {dispatches.slice(0, 5).map((d) => (
                <div key={d.id} className="insights-dispatch-row">
                  <div className="insights-paths">
                    <code className="root-chip">{d.target_root}</code>
                    <span className="insights-chip">
                      {proposalCountLabel((d.proposal_ids || []).length, t)}
                    </span>
                    <span className={`insights-chip status-${d.status}`}>{d.status}</span>
                    <span>{date(d.created_at)}</span>
                  </div>
                  {d.job_id && openJob && (
                    <button
                      type="button"
                      className="button"
                      onClick={() => openJob(d.job_id)}
                    >
                      {t("Open AI job")}
                    </button>
                  )}
                </div>
              ))}
            </div>
          )}
        </section>
      )}

      {tab === "policies" && (
        <section className="panel">
          <div className="section-heading">
            <div>
              <h2>
                {t("Trigger policies")}
                <span className="count">{policies.length}</span>
              </h2>
            </div>
            <button
              type="button"
              className="button primary"
              onClick={() => openPolicyEditor(emptyPolicyForm())}
            >
              <Icon name="plus" size={14} />
              {t("New trigger policy")}
            </button>
          </div>

          {(data?.presets || []).length > 0 && (
            <div className="insights-presets-shelf">
              <div className="insights-presets-head">{t("Starter presets")}</div>
              <div className="insights-presets-grid">
                {(data?.presets || []).map((preset) => (
                  <button
                    key={preset.key}
                    type="button"
                    className="insights-preset-btn"
                    disabled={busy}
                    onClick={() =>
                      mutate(
                        { op: "save_policy", policy: preset.policy },
                        t("Preset policy added (disabled by default)."),
                      )
                    }
                  >
                    <div className="insights-preset-top">
                      <span>{t(preset.name)}</span>
                      <span className="insights-preset-add">+ {t("Add preset")}</span>
                    </div>
                    <span className="insights-preset-desc">{t(preset.description)}</span>
                  </button>
                ))}
              </div>
            </div>
          )}

          {policyFormOpen && (
            <form
              ref={policyFormRef}
              className="insights-drawer"
              onSubmit={async (e) => {
                e.preventDefault();
                const res = await mutate(
                  { op: "save_policy", policy: buildPolicyPayload(policyForm) },
                  t("Trigger policy saved."),
                );
                if (res) setPolicyFormOpen(false);
              }}
            >
              <div className="insights-drawer-head">
                <div>
                  <h3>
                    {policyForm.id ? t("Edit trigger policy") : t("Create trigger policy")}
                  </h3>
                </div>
                <button
                  type="button"
                  className="icon-button"
                  aria-label={t("Close")}
                  onClick={() => setPolicyFormOpen(false)}
                >
                  <Icon name="close" size={16} />
                </button>
              </div>

              <div className="insights-form-section">
                <div className="insights-form-section-title">{t("Identity & scope")}</div>
                <div className="insights-form-grid cols-3">
                  <label>
                    {t("Policy name")}
                    <input
                      value={policyForm.name}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, name: e.target.value })
                      }
                      required
                    />
                  </label>
                  <label>
                    {t("Scope")}
                    <select
                      value={policyForm.scope_mode}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, scope_mode: e.target.value })
                      }
                    >
                      <option value="global">{t("All projects")}</option>
                      <option value="allowlist">{t("Only listed workspaces")}</option>
                      <option value="denylist">{t("Exclude listed workspaces")}</option>
                    </select>
                  </label>
                  <label>
                    {t("Action when triggered")}
                    <select
                      value={policyForm.action_mode}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, action_mode: e.target.value })
                      }
                    >
                      <option value="digest_only">{t("Digest only (manual distill)")}</option>
                      <option value="auto_distill">
                        {t("Auto read-only AI distillation")}
                      </option>
                    </select>
                  </label>
                </div>

                {policyForm.action_mode === "auto_distill" ? (
                  <div className="insights-distill-box">
                    <div className="insights-form-grid cols-3">
                      <label>
                        {t("Read-only distiller tool")}
                        <select
                          value={policyForm.distill_tool || defaultToolName}
                          onChange={(e) =>
                            setPolicyForm({
                              ...policyForm,
                              distill_tool: e.target.value,
                              distill_model: "",
                              distill_preference: "",
                            })
                          }
                          required
                        >
                          {toolOptions.map((row) => (
                            <option key={row.instance || row.tool} value={row.tool}>
                              {row.tool}
                            </option>
                          ))}
                        </select>
                      </label>
                      <label>
                        {t("Distillation model")}
                        <ModelSelect
                          tool={policyForm.distill_tool || defaultToolName}
                          value={policyForm.distill_model}
                          onChange={(distill_model) =>
                            setPolicyForm({
                              ...policyForm,
                              distill_model,
                              distill_preference: distill_model
                                ? ""
                                : policyForm.distill_preference,
                            })
                          }
                          modelState={
                            modelsByTool[policyForm.distill_tool || defaultToolName]
                          }
                          ariaLabel={t("Distillation model")}
                        />
                      </label>
                      <label>
                        {t("Task preference (optional)")}
                        <input
                          value={policyForm.distill_preference}
                          onChange={(e) =>
                            setPolicyForm({
                              ...policyForm,
                              distill_preference: e.target.value,
                              distill_model: e.target.value.trim()
                                ? ""
                                : policyForm.distill_model,
                            })
                          }
                        />
                      </label>
                    </div>
                    <label className="insights-check">
                      <input
                        type="checkbox"
                        checked={policyForm.authorize_auto_distill}
                        onChange={(e) =>
                          setPolicyForm({
                            ...policyForm,
                            authorize_auto_distill: e.target.checked,
                          })
                        }
                      />
                      <span>
                        {t(
                          "Authorize automatic read-only distillation runs under this policy (capped at 1 background slot and quota floor)",
                        )}
                      </span>
                    </label>
                  </div>
                ) : (
                  <div className="insights-distill-hint">
                    <span>
                      {t(
                        "Digest only records telemetry snapshots without invoking an AI model.",
                      )}
                    </span>
                    <button
                      type="button"
                      className="button accent"
                      onClick={() =>
                        setPolicyForm({
                          ...policyForm,
                          action_mode: "auto_distill",
                          distill_tool: policyForm.distill_tool || defaultToolName,
                        })
                      }
                    >
                      {t("Configure distillation model")}
                    </button>
                  </div>
                )}

                {policyForm.scope_mode !== "global" && (
                  <label>
                    {t("Workspace scope paths (absolute, one per line)")}
                    <textarea
                      rows={2}
                      value={policyForm.scope_paths}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, scope_paths: e.target.value })
                      }
                    />
                  </label>
                )}
              </div>

              <div className="insights-form-section">
                <div className="insights-form-section-title">
                  {t("Trigger conditions")}
                </div>
                <div className="insights-form-grid">
                  <label>
                    {t("Schedule interval (minutes)")}
                    <input
                      type="number"
                      min="5"
                      value={policyForm.schedule_interval_min}
                      onChange={(e) =>
                        setPolicyForm({
                          ...policyForm,
                          schedule_interval_min: e.target.value,
                        })
                      }
                    />
                  </label>
                  <label>
                    {t("Minimum new turns")}
                    <input
                      type="number"
                      min="1"
                      value={policyForm.min_new_turns}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, min_new_turns: e.target.value })
                      }
                    />
                  </label>
                  <label>
                    {t("Idle seconds before milestone")}
                    <input
                      type="number"
                      min="60"
                      value={policyForm.min_idle_sec}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, min_idle_sec: e.target.value })
                      }
                    />
                  </label>
                  <label>
                    {t("Context compaction threshold")}
                    <input
                      type="number"
                      min="1"
                      value={policyForm.compaction_threshold}
                      onChange={(e) =>
                        setPolicyForm({
                          ...policyForm,
                          compaction_threshold: e.target.value,
                        })
                      }
                    />
                  </label>
                  <label>
                    {t("Repeated command failure threshold")}
                    <input
                      type="number"
                      min="2"
                      value={policyForm.repeated_failure_threshold}
                      onChange={(e) =>
                        setPolicyForm({
                          ...policyForm,
                          repeated_failure_threshold: e.target.value,
                        })
                      }
                    />
                  </label>
                  <label>
                    {t("Sleep / poll threshold")}
                    <input
                      type="number"
                      min="3"
                      value={policyForm.sleep_poll_threshold}
                      onChange={(e) =>
                        setPolicyForm({
                          ...policyForm,
                          sleep_poll_threshold: e.target.value,
                        })
                      }
                    />
                  </label>
                  <label>
                    {t("TODO.md max bytes")}
                    <input
                      type="number"
                      min="4096"
                      value={policyForm.todo_max_bytes}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, todo_max_bytes: e.target.value })
                      }
                    />
                  </label>
                  <label>
                    {t("TODO.md max checked items")}
                    <input
                      type="number"
                      min="10"
                      value={policyForm.todo_max_checked}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, todo_max_checked: e.target.value })
                      }
                    />
                  </label>
                </div>
                <label>
                  {t("User steering keywords (one per line, optional)")}
                  <textarea
                    rows={2}
                    value={policyForm.steering_patterns}
                    onChange={(e) =>
                      setPolicyForm({ ...policyForm, steering_patterns: e.target.value })
                    }
                  />
                </label>
              </div>

              <div className="insights-form-section">
                <div className="insights-form-section-title">
                  {t("Budgets & execution")}
                </div>
                <div className="insights-form-grid cols-3">
                  <label>
                    {t("Cooldown (seconds)")}
                    <input
                      type="number"
                      min="60"
                      value={policyForm.cooldown_sec}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, cooldown_sec: e.target.value })
                      }
                    />
                  </label>
                  <label>
                    {t("Max distillations per 24h")}
                    <input
                      type="number"
                      min="1"
                      value={policyForm.max_runs_per_day}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, max_runs_per_day: e.target.value })
                      }
                    />
                  </label>
                  <label>
                    {t("Minimum remaining quota (%)")}
                    <input
                      type="number"
                      min="0"
                      max="95"
                      value={policyForm.min_quota_pct}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, min_quota_pct: e.target.value })
                      }
                    />
                  </label>
                </div>

                <div className="insights-auth-box">
                  <label className="insights-check">
                    <input
                      type="checkbox"
                      checked={policyForm.enabled}
                      onChange={(e) =>
                        setPolicyForm({ ...policyForm, enabled: e.target.checked })
                      }
                    />
                    <span>{t("Enable policy immediately")}</span>
                  </label>
                  <div className="insights-actions">
                    <button
                      type="button"
                      className="button"
                      onClick={() => setPolicyFormOpen(false)}
                    >
                      {t("Cancel")}
                    </button>
                    <button type="submit" className="button primary" disabled={busy}>
                      {t("Save policy")}
                    </button>
                  </div>
                </div>
              </div>
            </form>
          )}

          <div className="insights-list">
            {policies.length === 0 ? (
              <div className="insights-empty">
                <Icon name="spark" size={28} />
                <h3>{t("Trigger policies")}</h3>
                <p>
                  {t(
                    "No trigger policies configured yet. Add a starter preset above or create a custom policy.",
                  )}
                </p>
              </div>
            ) : (
              policies.map((p) => {
                const triggerItems = describePolicyTriggers(p.triggers, t);
                const policyModel =
                  p.action_mode === "auto_distill" && p.distill_target
                    ? formatModelLabel(
                        p.distill_target.target?.tool,
                        p.distill_target.target?.model,
                        p.distill_target.preference,
                        t,
                      )
                    : "";
                return (
                  <article key={p.id} className="insights-card">
                    <div className="insights-card-head">
                      <div className="insights-card-title">
                        <span>{p.name}</span>
                      </div>
                      <div className="insights-badges">
                        <span
                          className={`insights-chip ${p.enabled ? "status-approved" : ""}`}
                        >
                          <i />
                          {p.enabled ? t("Enabled") : t("Disabled")}
                        </span>
                        <span
                          className={`insights-chip ${p.action_mode === "auto_distill" ? "tone-accent" : ""}`}
                        >
                          {p.action_mode === "auto_distill"
                            ? t("Auto read-only AI distillation")
                            : t("Digest only")}
                        </span>
                        {policyModel && (
                          <span className="insights-chip tone-model">
                            <Icon name="spark" size={11} />
                            {policyModel}
                          </span>
                        )}
                        <span className="insights-chip">
                          {t("Quota floor {pct}%", { pct: p.min_quota_pct })}
                        </span>
                        <span className="insights-chip">
                          {t("Max {count}/day", { count: p.max_runs_per_day })}
                        </span>
                      </div>
                    </div>

                    <div className="insights-meta-row">
                      <span>
                        {t("Scope: {scope}", {
                          scope: scopeModeLabel(p.scope_mode, p.scope_paths, t),
                        })}{" "}
                        ·{" "}
                        {t("Cooldown {duration}", {
                          duration: formatDurationCompact(p.cooldown_sec, t),
                        })}
                      </span>
                      {p.last_triggered_at && (
                        <span>
                          {t("Updated {date}", { date: date(p.last_triggered_at) })}
                        </span>
                      )}
                    </div>

                    <div className="insights-trigger-grid">
                      {triggerItems.length === 0 ? (
                        <span className="muted">{t("No trigger rules configured.")}</span>
                      ) : (
                        triggerItems.map((item) => (
                          <div key={item.key} className="insights-trigger-pill">
                            <span>{item.label}</span>
                            <strong>{item.value}</strong>
                          </div>
                        ))
                      )}
                    </div>

                    <div className="insights-card-footer">
                      <div className="insights-actions">
                        <button
                          type="button"
                          className={`button${p.enabled ? "" : " accent"}`}
                          disabled={busy}
                          onClick={() =>
                            mutate({
                              op: "set_policy_enabled",
                              id: p.id,
                              enabled: !p.enabled,
                            })
                          }
                        >
                          {p.enabled ? t("Disable") : t("Enable")}
                        </button>
                        <button
                          type="button"
                          className="button"
                          onClick={() => openPolicyEditor(policyToForm(p))}
                        >
                          {t("Edit")}
                        </button>
                      </div>
                      <button
                        type="button"
                        className="button danger"
                        disabled={busy}
                        onClick={() =>
                          mutate(
                            { op: "delete_policy", id: p.id },
                            t("Policy deleted."),
                          )
                        }
                      >
                        {t("Delete")}
                      </button>
                    </div>
                  </article>
                );
              })
            )}
          </div>
        </section>
      )}

      {tab === "targets" && (
        <div className="insights-page">
          <section className="panel">
            <div className="section-heading">
              <div>
                <h2>
                  {t("Knowledge targets")}
                  <span className="count">{targets.length}</span>
                </h2>
                <p className="section-subtitle">
                  {t(
                    "Register shared skill roots, non-Git doc folders, and project repositories.",
                  )}
                </p>
              </div>
            </div>

            <form
              className="insights-target-form"
              onSubmit={async (e) => {
                e.preventDefault();
                if (pickingDirectory) return;
                const res = await mutate(
                  {
                    op: "add_target",
                    target: {
                      kind: targetForm.kind,
                      name: targetForm.name.trim() || null,
                      root_path: targetForm.root_path,
                      include_globs: [],
                      enabled: true,
                    },
                  },
                  t("Target registered."),
                );
                if (res) {
                  setTargetForm({ kind: "skill_root", name: "", root_path: "" });
                }
              }}
            >
              <label>
                {t("Target type")}
                <select
                  value={targetForm.kind}
                  onChange={(e) =>
                    setTargetForm({ ...targetForm, kind: e.target.value })
                  }
                >
                  <option value="skill_root">{t("Skill root")}</option>
                  <option value="doc_root">{t("Doc root")}</option>
                  <option value="project">{t("Project")}</option>
                </select>
              </label>
              <div className="insights-target-directory">
                <label>
                  {t("Absolute directory path")}
                  <input
                    value={targetForm.root_path}
                    disabled={pickingDirectory}
                    onChange={(e) => {
                      setPickerError("");
                      setTargetForm({ ...targetForm, root_path: e.target.value });
                    }}
                    placeholder="/path/to/skills"
                    required
                  />
                </label>
                <button
                  type="button"
                  className="button"
                  disabled={busy || pickingDirectory}
                  onClick={pickDirectory}
                >
                  <Icon name="folder" size={15} />
                  {pickingDirectory ? t("Choosing…") : t("Browse…")}
                </button>
              </div>
              <label>
                {t("Display name (optional)")}
                <input
                  value={targetForm.name}
                  onChange={(e) =>
                    setTargetForm({ ...targetForm, name: e.target.value })
                  }
                />
              </label>
              <button type="submit" className="button primary" disabled={busy || pickingDirectory}>
                <Icon name="plus" size={14} />
                {t("Register target")}
              </button>
              {pickerError && <p className="error" role="alert">{t(pickerError)}</p>}
            </form>

            {targets.length === 0 ? (
              <div className="insights-empty">
                <p>{t("No knowledge targets registered yet.")}</p>
              </div>
            ) : (
              <div className="insights-targets-grid">
                {targets.map((tg) => (
                  <div key={tg.id} className="insights-target-card">
                    <div className="insights-target-info">
                      <div className="insights-target-head">
                        <strong>{tg.name}</strong>
                        <span className="insights-chip">
                          {targetKindLabel(tg.kind, t)}
                        </span>
                        <span
                          className={`insights-chip ${tg.is_git_repo ? "tone-git" : "tone-nongit"}`}
                        >
                          {tg.is_git_repo ? "Git" : t("Non-Git (snapshot hash)")}
                        </span>
                        {tg.auto_discovered && (
                          <span className="insights-chip">{t("Auto-discovered")}</span>
                        )}
                      </div>
                      <div className="insights-target-path" title={tg.root_path}>
                        {tg.root_path}
                      </div>
                    </div>
                    <button
                      type="button"
                      className="button danger"
                      disabled={busy}
                      onClick={() => mutate({ op: "remove_target", id: tg.id })}
                    >
                      {t("Remove")}
                    </button>
                  </div>
                ))}
              </div>
            )}
          </section>

          <section className="panel">
            <div className="section-heading">
              <div>
                <h2>
                  {t("Deterministic extraction digests")}
                  <span className="count">{digests.length}</span>
                </h2>
              </div>
              <div className="insights-scan-controls">
                <select
                  aria-label={t("Optional distiller tool (e.g. agy)")}
                  value={scanDistillTool}
                  onChange={(e) => {
                    setScanDistillTool(e.target.value);
                    setScanDistillModel("");
                  }}
                >
                  <option value="">{t("Digest only (no AI)")}</option>
                  {toolOptions.map((row) => (
                    <option key={row.instance || row.tool} value={row.tool}>
                      {row.tool}
                    </option>
                  ))}
                </select>
                <ModelSelect
                  tool={scanDistillTool || defaultToolName}
                  value={scanDistillModel}
                  onChange={setScanDistillModel}
                  modelState={modelsByTool[scanDistillTool || defaultToolName]}
                  ariaLabel={t("Distillation model")}
                />
                <button
                  type="button"
                  className="button primary"
                  disabled={busy}
                  onClick={() =>
                    mutate(
                      {
                        op: "scan",
                        thread_id: null,
                        distill_target: scanDistillTool.trim()
                          ? {
                              target: {
                                tool: scanDistillTool.trim(),
                                instance: null,
                                model: scanDistillModel.trim(),
                                effort: null,
                              },
                              preference: null,
                              timeout_seconds: 300,
                            }
                          : null,
                      },
                      t("Codex workflow scan finished."),
                    )
                  }
                >
                  <Icon name="pulse" size={14} />
                  {t("Scan Codex now")}
                </button>
              </div>
            </div>

            <div className="insights-list">
              {digests.length === 0 ? (
                <div className="insights-empty">
                  <p>{t("No extraction digests recorded yet.")}</p>
                </div>
              ) : (
                digests.map((d) => {
                  const metricPills = summarizeDigestMetrics(d.metrics, t);
                  const digestModel = formatModelLabel(
                    d.distill_tool,
                    d.distill_model,
                    null,
                    t,
                  );
                  return (
                    <article key={d.id} className="insights-card">
                      <div className="insights-card-head">
                        <div className="insights-card-title">
                          <span className="insights-digest-id" title={d.thread_id}>
                            {d.thread_id}
                          </span>
                        </div>
                        <div className="insights-badges">
                          <span className={`insights-chip status-${d.status}`}>
                            <i />
                            {digestStatusLabel(d.status, t)}
                          </span>
                          {digestModel && (
                            <span className="insights-chip tone-model">
                              <Icon name="spark" size={11} />
                              {digestModel}
                            </span>
                          )}
                          {(d.trigger_reasons || []).map((r) => (
                            <span key={r} className="insights-chip">
                              {r}
                            </span>
                          ))}
                        </div>
                      </div>

                      <div className="insights-meta-row">
                        <div className="insights-paths">
                          <code className="root-chip">{d.cwd}</code>
                        </div>
                        <span>{date(d.created_at)}</span>
                      </div>

                      {metricPills.length > 0 && (
                        <div className="insights-digest-metrics">
                          {metricPills.map((mp) => (
                            <span
                              key={mp.key}
                              className={`insights-chip${mp.tone && mp.tone !== "neutral" ? ` tone-${mp.tone}` : ""}`}
                            >
                              {mp.text}
                            </span>
                          ))}
                        </div>
                      )}

                      {d.error && <p className="error">{d.error}</p>}

                      <div className="insights-card-footer">
                        <div className="insights-actions">
                          {d.status !== "distilling" && (
                            <button
                              type="button"
                              className={`button${d.status === "created" ? " accent" : ""}`}
                              disabled={busy}
                              onClick={() =>
                                mutate(
                                  {
                                    op: "distill_digest",
                                    digest_id: d.id,
                                    distill_target: {
                                      target: {
                                        tool: scanDistillTool.trim() || defaultToolName,
                                        instance: null,
                                        model: scanDistillModel.trim(),
                                        effort: null,
                                      },
                                      preference: null,
                                      timeout_seconds: 300,
                                    },
                                    target_ids: [],
                                  },
                                  t("Read-only distillation launched."),
                                )
                              }
                            >
                              {t("Distill now")}
                            </button>
                          )}
                          {d.distill_job_id && openJob && (
                            <button
                              type="button"
                              className="button"
                              onClick={() => openJob(d.distill_job_id)}
                            >
                              {t("Open distillation job")}
                            </button>
                          )}
                        </div>
                      </div>
                    </article>
                  );
                })
              )}
            </div>
          </section>
        </div>
      )}
    </div>
  );
}
