import React, { useCallback, useEffect, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { postJson } from "../transport.js";
import {
  PROPOSAL_CATEGORIES,
  PROPOSAL_STATUSES,
  PROPOSAL_TARGET_KINDS,
  buildPolicyPayload,
  categoryLabel,
  digestStatusLabel,
  emptyPolicyForm,
  filterProposals,
  groupProposalsByRoot,
  parseLines,
  policyToForm,
  proposalStatusLabel,
  selectableForDispatch,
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

function ProposalCard({
  proposal,
  selected,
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
  return (
    <article className="insights-card">
      <div className="insights-card-head">
        <div className="insights-card-title">
          {canSelect && (
            <input
              type="checkbox"
              aria-label={t("Select proposal {title}", { title: proposal.title })}
              checked={selected}
              onChange={() => onToggle(proposal.id)}
            />
          )}
          <span>{proposal.title}</span>
        </div>
        <div className="insights-badges">
          <span className={`insights-chip status-${proposal.status}`}>
            {proposalStatusLabel(proposal.status, t)}
          </span>
          <span className={`insights-chip sev-${proposal.severity}`}>
            {t(proposal.severity)}
          </span>
          <span className="insights-chip">{categoryLabel(proposal.category, t)}</span>
          <span className="insights-chip">{targetKindLabel(proposal.target_kind, t)}</span>
          <span className="insights-chip">
            {t("Evidence {count}", { count: proposal.evidence_count || 1 })}
          </span>
        </div>
      </div>

      <div className="insights-paths">
        <code>{proposal.target_root}</code>
        {(proposal.target_paths || []).map((rel) => (
          <code key={rel}>{rel}</code>
        ))}
        <span>{t("Updated {date}", { date: date(proposal.updated_at) })}</span>
      </div>

      <p>{proposal.summary}</p>
      <pre className="insights-pre">{proposal.proposed_change}</pre>

      {proposal.reviewer_note && (
        <p>
          <strong>{t("Reviewer note")}:</strong> {proposal.reviewer_note}
        </p>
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
        <details>
          <summary>
            {t("Supporting evidence ({count})", { count: proposal.evidence.length })}
          </summary>
          <div className="insights-evidence">
            {proposal.evidence.map((ev, i) => (
              <div key={`${ev.digest_id}-${i}`} className="insights-evidence-item">
                <div>
                  <code>{ev.thread_id}</code>
                  {ev.turn_id && (
                    <>
                      {" · "}
                      <code>{ev.turn_id}</code>
                    </>
                  )}
                  {" · "}
                  <span>{date(ev.observed_at)}</span>
                </div>
                {ev.excerpt && <div>{ev.excerpt}</div>}
              </div>
            ))}
          </div>
        </details>
      )}

      {editing && draft && (
        <form className="insights-drawer" onSubmit={saveEdit}>
          <div className="insights-form-grid">
            <label>
              {t("Title")}
              <input
                value={draft.title}
                onChange={(e) => setDraft({ ...draft, title: e.target.value })}
                required
              />
            </label>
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
              {t("Target root path")}
              <input
                value={draft.target_root}
                onChange={(e) => setDraft({ ...draft, target_root: e.target.value })}
                required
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
          <label>
            {t("Reviewer note")}
            <input
              value={draft.reviewer_note}
              onChange={(e) => setDraft({ ...draft, reviewer_note: e.target.value })}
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
          <div className="insights-form-grid">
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
              className="button"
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

      <div className="insights-actions">
        {canSelect && (
          <button type="button" className="button" disabled={busy} onClick={startEdit}>
            {t("Edit & re-route")}
          </button>
        )}
        {proposal.status === "pending" && (
          <button
            type="button"
            className="button"
            disabled={busy}
            onClick={() => onStatus(proposal.id, "approved")}
          >
            {t("Approve")}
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
        {["pending", "approved", "snoozed", "apply_failed"].includes(proposal.status) && (
          <button type="button" className="button" disabled={busy} onClick={() => setRejecting(true)}>
            {t("Reject")}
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
      </div>
    </article>
  );
}

export function InsightsPage({ token, openJob }) {
  const { t, date, formatError } = useLocale();
  const [tab, setTab] = useState("proposals");
  const [data, setData] = useState(null);
  const [tools, setTools] = useState([]);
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
  const [scanDistillTool, setScanDistillTool] = useState("");
  const [scanDistillModel, setScanDistillModel] = useState("");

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
  const filtered = filterProposals(proposals, {
    status: statusFilter,
    targetKind: kindFilter,
    category: catFilter,
    query,
  });
  const groupedProposals = groupProposalsByRoot(filtered);

  function toggleSelect(id) {
    setSelectedIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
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

  return (
    <div className="insights-page">
      {error && (
        <div className="error" role="alert">
          <span>{error}</span>
        </div>
      )}
      {notice && (
        <div className="insights-notice">
          <span>{notice}</span>
          <button type="button" className="button" onClick={() => setNotice("")}>
            {t("Dismiss")}
          </button>
        </div>
      )}

      <div className="insights-tabs">
        <div className="insights-tab-group" role="tablist" aria-label={t("Insights sections")}>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "proposals"}
            onClick={() => setTab("proposals")}
          >
            {t("Proposals")} ({data?.pending_count ?? 0})
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "policies"}
            onClick={() => setTab("policies")}
          >
            {t("Trigger policies")} ({data?.policies?.length ?? 0})
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "targets"}
            onClick={() => setTab("targets")}
          >
            {t("Targets & digests")} ({data?.digests?.length ?? 0})
          </button>
        </div>
        <div className="insights-actions">
          <span className="insights-chip">
            {data?.codex_connected ? t("Codex connected") : t("Codex disconnected")}
          </span>
          <button type="button" className="button" disabled={busy} onClick={load}>
            {t("Refresh status")}
          </button>
        </div>
      </div>

      {tab === "proposals" && (
        <section className="panel">
          <div className="insights-toolbar">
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
            <input
              type="search"
              placeholder={t("Search proposals…")}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            <label className="insights-check">
              <input
                type="checkbox"
                checked={grouped}
                onChange={(e) => setGrouped(e.target.checked)}
              />
              {t("Group by target root")}
            </label>
          </div>

          {selectedIds.length > 0 && (
            <div className="insights-batch-bar">
              <span>
                {t("{count} proposals selected", { count: selectedIds.length })}
              </span>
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
              <h3>{t("Unified AI delegation dispatch")}</h3>
              <p>
                {t(
                  "Selected proposals are auto-grouped by target root so each repository receives one unified prompt.",
                )}
              </p>
              <div className="insights-evidence">
                {dispatchPreview.map((g) => (
                  <div key={g.target_root} className="insights-evidence-item">
                    <strong>{g.target_root}</strong> ·{" "}
                    {t("{count} proposals", { count: g.count })} ·{" "}
                    <span>
                      {g.is_git_repo
                        ? t("Git repo (default isolated worktree)")
                        : t("Non-Git doc root (SHA-256 snapshot verification)")}
                    </span>
                    <div className="insights-paths">
                      {(g.write_paths || []).map((w) => (
                        <code key={w}>{w}</code>
                      ))}
                    </div>
                  </div>
                ))}
              </div>
              <div className="insights-form-grid">
                <label>
                  {t("AI tool")}
                  <select
                    value={dispatchForm.tool}
                    onChange={(e) =>
                      setDispatchForm({ ...dispatchForm, tool: e.target.value })
                    }
                  >
                    {(tools.length ? tools : [{ tool: "agy" }, { tool: "codex" }]).map(
                      (row) => (
                        <option key={row.instance || row.tool} value={row.tool}>
                          {row.tool}
                        </option>
                      ),
                    )}
                  </select>
                </label>
                <label>
                  {t("Model (blank = configured default)")}
                  <input
                    value={dispatchForm.model}
                    onChange={(e) =>
                      setDispatchForm({ ...dispatchForm, model: e.target.value })
                    }
                    placeholder="gemini-4-neon-high"
                  />
                </label>
                <label>
                  {t("Task preference (optional)")}
                  <input
                    value={dispatchForm.preference}
                    onChange={(e) =>
                      setDispatchForm({ ...dispatchForm, preference: e.target.value })
                    }
                  />
                </label>
                <label>
                  {t("Workspace mode (Git repos)")}
                  <select
                    value={dispatchForm.mode}
                    onChange={(e) =>
                      setDispatchForm({ ...dispatchForm, mode: e.target.value })
                    }
                  >
                    <option value="isolated">{t("Isolated Git worktree (recommended)")}</option>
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
              <label className="insights-check">
                <input
                  type="checkbox"
                  checked={dispatchForm.git_commit}
                  onChange={(e) =>
                    setDispatchForm({ ...dispatchForm, git_commit: e.target.checked })
                  }
                />
                {t("Authorize local Git commit in worktree/repo")}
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
                {t("I authorize delegating these approved edits with the selected tool and permissions")}
              </label>
              <div className="insights-actions">
                <button
                  type="submit"
                  className="button primary"
                  disabled={busy || !dispatchForm.user_authorized}
                >
                  {t("Send unified message")}
                </button>
                <button
                  type="button"
                  className="button"
                  onClick={() => setDispatchOpen(false)}
                >
                  {t("Cancel")}
                </button>
              </div>
            </form>
          )}

          <div className="insights-list">
            {filtered.length === 0 ? (
              <p>
                {t(
                  "No workflow proposals match the current filter. Enable a trigger policy or run a manual scan under Targets & digests.",
                )}
              </p>
            ) : grouped ? (
              groupedProposals.map((group) => (
                <React.Fragment key={group.target_root}>
                  <div className="insights-group-heading">
                    {group.target_root} · {t("{count} proposals", { count: group.proposals.length })}
                  </div>
                  {group.proposals.map((p) => (
                    <ProposalCard
                      key={p.id}
                      proposal={p}
                      selected={selectedIds.includes(p.id)}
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
                        mutate(
                          { op: "edit_proposal", id, edit },
                          t("Proposal updated."),
                        )
                      }
                      onMerge={(id) =>
                        mutate(
                          { op: "merge_worktree", id, keep_worktree: false },
                          t("Worktree changes merged into target repository."),
                        )
                      }
                    />
                  ))}
                </React.Fragment>
              ))
            ) : (
              filtered.map((p) => (
                <ProposalCard
                  key={p.id}
                  proposal={p}
                  selected={selectedIds.includes(p.id)}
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
                    mutate(
                      { op: "edit_proposal", id, edit },
                      t("Proposal updated."),
                    )
                  }
                  onMerge={(id) =>
                    mutate(
                      { op: "merge_worktree", id, keep_worktree: false },
                      t("Worktree changes merged into target repository."),
                    )
                  }
                />
              ))
            )}
          </div>
        </section>
      )}

      {tab === "policies" && (
        <section className="panel">
          <div className="insights-toolbar">
            <strong>{t("Starter presets")}:</strong>
            {(data?.presets || []).map((preset) => (
              <button
                key={preset.key}
                type="button"
                className="button"
                disabled={busy}
                title={preset.description}
                onClick={() =>
                  mutate(
                    { op: "save_policy", policy: preset.policy },
                    t("Preset policy added (disabled by default)."),
                  )
                }
              >
                + {preset.name}
              </button>
            ))}
            <button
              type="button"
              className="button primary"
              onClick={() => {
                setPolicyForm(emptyPolicyForm());
                setPolicyFormOpen(true);
              }}
            >
              {t("New trigger policy")}
            </button>
          </div>

          {policyFormOpen && (
            <form
              className="insights-stack"
              onSubmit={async (e) => {
                e.preventDefault();
                const res = await mutate(
                  { op: "save_policy", policy: buildPolicyPayload(policyForm) },
                  t("Trigger policy saved."),
                );
                if (res) setPolicyFormOpen(false);
              }}
            >
              <h3>{policyForm.id ? t("Edit trigger policy") : t("Create trigger policy")}</h3>
              <div className="insights-form-grid">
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
                    <option value="auto_distill">{t("Auto read-only AI distillation")}</option>
                  </select>
                </label>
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
              {policyForm.action_mode === "auto_distill" && (
                <div className="insights-drawer">
                  <div className="insights-form-grid">
                    <label>
                      {t("Read-only distiller tool")}
                      <input
                        value={policyForm.distill_tool}
                        onChange={(e) =>
                          setPolicyForm({ ...policyForm, distill_tool: e.target.value })
                        }
                        required
                      />
                    </label>
                    <label>
                      {t("Model (blank = configured default)")}
                      <input
                        value={policyForm.distill_model}
                        onChange={(e) =>
                          setPolicyForm({ ...policyForm, distill_model: e.target.value })
                        }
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
                    {t(
                      "Authorize automatic read-only distillation runs under this policy (capped at 1 background slot and quota floor)",
                    )}
                  </label>
                </div>
              )}
              <label className="insights-check">
                <input
                  type="checkbox"
                  checked={policyForm.enabled}
                  onChange={(e) =>
                    setPolicyForm({ ...policyForm, enabled: e.target.checked })
                  }
                />
                {t("Enable policy immediately")}
              </label>
              <div className="insights-actions">
                <button type="submit" className="button primary" disabled={busy}>
                  {t("Save policy")}
                </button>
                <button
                  type="button"
                  className="button"
                  onClick={() => setPolicyFormOpen(false)}
                >
                  {t("Cancel")}
                </button>
              </div>
            </form>
          )}

          <div className="insights-list">
            {(data?.policies || []).length === 0 ? (
              <p>
                {t(
                  "No trigger policies configured yet. Add a starter preset above or create a custom policy.",
                )}
              </p>
            ) : (
              (data?.policies || []).map((p) => (
                <article key={p.id} className="insights-card">
                  <div className="insights-card-head">
                    <strong>{p.name}</strong>
                    <div className="insights-badges">
                      <span
                        className={`insights-chip ${p.enabled ? "status-approved" : ""}`}
                      >
                        {p.enabled ? t("Enabled") : t("Disabled")}
                      </span>
                      <span className="insights-chip">
                        {p.action_mode === "auto_distill"
                          ? t("Auto read-only AI distillation")
                          : t("Digest only")}
                      </span>
                      <span className="insights-chip">
                        {t("Quota floor {pct}%", { pct: p.min_quota_pct })}
                      </span>
                      <span className="insights-chip">
                        {t("Max {count}/day", { count: p.max_runs_per_day })}
                      </span>
                    </div>
                  </div>
                  <pre className="insights-pre">{JSON.stringify(p.triggers)}</pre>
                  <div className="insights-actions">
                    <button
                      type="button"
                      className="button"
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
                      onClick={() => {
                        setPolicyForm(policyToForm(p));
                        setPolicyFormOpen(true);
                      }}
                    >
                      {t("Edit")}
                    </button>
                    <button
                      type="button"
                      className="button"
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
              ))
            )}
          </div>
        </section>
      )}

      {tab === "targets" && (
        <div className="insights-page">
          <section className="panel">
            <div className="insights-stack">
              <h3>{t("Knowledge targets (skills & documentation roots)")}</h3>
              <form
                className="insights-form-grid"
                onSubmit={async (e) => {
                  e.preventDefault();
                  const res = await mutate(
                    {
                      op: "add_target",
                      target: {
                        kind: targetForm.kind,
                        name: targetForm.name.trim() || null,
                        root_path: targetForm.root_path.trim(),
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
                <label>
                  {t("Absolute directory path")}
                  <input
                    value={targetForm.root_path}
                    onChange={(e) =>
                      setTargetForm({ ...targetForm, root_path: e.target.value })
                    }
                    placeholder="/path/to/skills"
                    required
                  />
                </label>
                <label>
                  {t("Display name (optional)")}
                  <input
                    value={targetForm.name}
                    onChange={(e) =>
                      setTargetForm({ ...targetForm, name: e.target.value })
                    }
                  />
                </label>
                <div className="insights-actions">
                  <button type="submit" className="button primary" disabled={busy}>
                    {t("Register target")}
                  </button>
                </div>
              </form>

              <div className="insights-list">
                {(data?.targets || []).map((tg) => (
                  <div key={tg.id} className="insights-card">
                    <div className="insights-card-head">
                      <strong>{tg.name}</strong>
                      <div className="insights-badges">
                        <span className="insights-chip">{targetKindLabel(tg.kind, t)}</span>
                        <span className="insights-chip">
                          {tg.is_git_repo ? "Git" : t("Non-Git (snapshot hash)")}
                        </span>
                        {tg.auto_discovered && (
                          <span className="insights-chip">{t("Auto-discovered")}</span>
                        )}
                      </div>
                    </div>
                    <div className="insights-paths">
                      <code>{tg.root_path}</code>
                    </div>
                    <div className="insights-actions">
                      <button
                        type="button"
                        className="button"
                        disabled={busy}
                        onClick={() => mutate({ op: "remove_target", id: tg.id })}
                      >
                        {t("Remove")}
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            </div>
          </section>

          <section className="panel">
            <div className="insights-toolbar">
              <strong>{t("Deterministic extraction digests")}</strong>
              <input
                type="text"
                placeholder={t("Optional distiller tool (e.g. agy)")}
                value={scanDistillTool}
                onChange={(e) => setScanDistillTool(e.target.value)}
              />
              <input
                type="text"
                placeholder={t("Optional model")}
                value={scanDistillModel}
                onChange={(e) => setScanDistillModel(e.target.value)}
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
                {t("Scan Codex now")}
              </button>
            </div>
            <div className="insights-list">
              {(data?.digests || []).length === 0 ? (
                <p>{t("No extraction digests recorded yet.")}</p>
              ) : (
                (data?.digests || []).map((d) => (
                  <article key={d.id} className="insights-card">
                    <div className="insights-card-head">
                      <code>{d.thread_id}</code>
                      <div className="insights-badges">
                        <span className={`insights-chip status-${d.status}`}>
                          {digestStatusLabel(d.status, t)}
                        </span>
                        {(d.trigger_reasons || []).map((r) => (
                          <span key={r} className="insights-chip">
                            {r}
                          </span>
                        ))}
                      </div>
                    </div>
                    <div className="insights-paths">
                      <code>{d.cwd}</code>
                      <span>{date(d.created_at)}</span>
                    </div>
                    {d.error && <p className="error">{d.error}</p>}
                    <div className="insights-actions">
                      {d.distill_job_id && openJob && (
                        <button
                          type="button"
                          className="button"
                          onClick={() => openJob(d.distill_job_id)}
                        >
                          {t("Open distillation job")}
                        </button>
                      )}
                      {d.status !== "distilling" && (
                        <button
                          type="button"
                          className="button"
                          disabled={busy}
                          onClick={() =>
                            mutate(
                              {
                                op: "distill_digest",
                                digest_id: d.id,
                                distill_target: {
                                  target: {
                                    tool: scanDistillTool.trim() || "agy",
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
                    </div>
                  </article>
                ))
              )}
            </div>
          </section>
        </div>
      )}
    </div>
  );
}
