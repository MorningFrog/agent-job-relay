import React, { useId, useLayoutEffect, useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { targetKindLabel } from "../../insights.js";
import { Badge, Dialog, Fact, FolderButton, Path, Problem, Search, useAction, useDesk } from "./Shared.jsx";
import { Icon } from "../Icons.jsx";

function FolderLabel({ item }) {
  const { t } = useLocale();
  return <div className="rv-folder-label">
    <div className="rv-row">
      <strong>{item.name}</strong>
      <span className="rv-muted">{targetKindLabel(item.kind, t)}{item.auto_discovered && " · " + t("Detected automatically")}</span>
    </div>
    <Path path={item.root_path} />
  </div>;
}

function filter(rows, search) {
  const text = search.trim().toLowerCase();
  return rows.filter(r => (r.name + " " + r.root_path).toLowerCase().includes(text));
}

export function DirectoryChoices({ manual = false, values, onChange, items = [], expanded = false, onRefresh }) {
  const { t } = useLocale();
  const { workspace, show } = useDesk();
  const [search, setSearch] = useState("");
  const [open, setOpen] = useState(false);
  const list = useId();
  // Keep the same keyed controls while toggling a folder. Filtering never
  // hides a checked folder or changes the scope of the pending request.
  const targets = new Map(workspace.targets.map(item => [item.id, item]));
  for (const item of items) {
    if (!targets.has(item.id)) targets.set(item.id, item);
  }
  const enabled = [...targets.values()].filter(item => item.enabled !== false);
  const other = enabled.filter(row => !values.includes(row.id));
  const matches = new Set(filter(other, search).map(item => item.id));
  const browsing = open || expanded;
  const available = enabled.filter(item => values.includes(item.id) || browsing && matches.has(item.id));
  const atLimit = values.length >= 64;
  function add(id) {
    if (expanded) setOpen(true);
    if (!atLimit && !values.includes(id)) onChange([...values, id]);
  }
  function remove(id) {
    setOpen(true);
    setSearch("");
    onChange(values.filter(key => key !== id));
  }
  function manage() {
    show(Directories, { onRefresh, onChoose: !atLimit ? add : null });
  }
  return <div className="rv-stack tight">
    <div className="rv-between">
      <h3>{manual ? t("Folders for suggestions") : t("Additional folders")}</h3>
      <button type="button" className="rv-link" onClick={manage}>{t("Manage folders")}</button>
    </div>
    <p className="rv-muted">{t("Documents from these folders will accompany the session summary.")}</p>
    {values.filter(id => !enabled.some(row => row.id === id)).map(id =>
      <div className="rv-between rv-note warn" key={id}>
        <span>{targets.get(id)?.name} {t("Folder unavailable")}</span>
        <button className="button" type="button" onClick={() => remove(id)}>{t("Remove from selection")}</button>
      </div>)}
    {!expanded && (other.length > 0 || open && enabled.length > 1) && <button type="button" className="rv-link rv-disclosure"
      aria-controls={list} aria-expanded={browsing} onClick={() => { setOpen(!browsing); setSearch(""); }}>
      <Icon name="arrow" size={16} />
      {browsing ? t("Show selected folders only ({count})", { count: values.length })
        : t("Choose other folders ({count})", { count: other.length })}
    </button>}
    {browsing && enabled.length > 5 && <Search value={search} onChange={setSearch} label={t("Find a folder")} />}
    {atLimit && <span className="rv-warning">{t("Choose up to 64 document and skill folders.")}</span>}
    <div id={list} className={browsing ? "rv-choices" : "rv-stack tight"} hidden={!available.length}>
      {available.map(item => {
        const checked = values.includes(item.id);
        return <label className="rv-check rv-folder" key={item.id}>
          <input type="checkbox" checked={checked} disabled={!checked && atLimit}
            onChange={() => checked ? remove(item.id) : add(item.id)} />
          <FolderLabel item={item} />
        </label>;
      })}
    </div>
    {browsing && search && !matches.size && <span className="rv-muted">{t("No more matches. Clear the search to see all folders.")}</span>}
  </div>;
}

export function Directories({ onRefresh, onChoose }) {
  const { t } = useLocale();
  const { workspace, session, close } = useDesk();
  const action = useAction();
  const [search, setSearch] = useState("");
  const [form, setForm] = useState(null);
  const [removing, setRemoving] = useState(null);
  const [notice, setNotice] = useState(null);
  const confirmation = useRef(null);
  const kind = useRef(null);
  useLayoutEffect(() => {
    const node = form ? kind.current : confirmation.current;
    if (node && !action.busy && !action.error) {
      node.focus({ preventScroll: true });
      node.scrollIntoView({ block: "nearest" });
    }
  }, [!!form, notice, action.busy]);
  const targets = filter(workspace.targets, search);
  const dynamic = workspace.policies.filter(r => r.enabled && r.action_mode === "auto_distill"
    && r.include_project == null && !r.target_ids.length);
  const exists = form && workspace.targets.find(tg => tg.root_path === form.root_path.trim());
  function run(body, success) {
    setNotice(null);
    action.run(body, result => {
      setForm(null);
      setRemoving(null);
      setSearch("");
      setNotice({ message: success, added: body.op === "add_target" ? result.target : null });
      onRefresh?.();
    });
  }
  return <Dialog busy={action.busy} title={t("Manage folders")}>
    {!form && <dl className="rv-facts">
      <Fact label={t("Projects")}>{t("Creating a summary detects the session’s project automatically.")}</Fact>
      <Fact label={t("Docs and skills")}>{t("Add folders here to make them available for analysis.")}</Fact>
    </dl>}
    {!!dynamic.length && <div className="rv-note warn">
      <strong>{t("These rules include every shared folder you enable, including new ones.")}</strong>
      <ul>{dynamic.map(rule => <li key={rule.id}>{rule.name}</li>)}</ul>
    </div>}
    <fieldset disabled={action.busy} className="rv-stack">
      {form ? <form className="rv-inset rv-stack" onSubmit={e => {
        e.preventDefault();
        if (!exists && form.root_path.trim()) run({ op: "add_target", target: { ...form, root_path: form.root_path.trim(), name: form.name.trim() || null } },
          "Folder added. Select it when reviewing the material.");
      }}>
        <label>{t("Folder type")}
          <select ref={kind} value={form.kind} onChange={e => setForm({ ...form, kind: e.target.value })}>
            {["doc_root", "skill_root", "project"].map(kind => <option key={kind} value={kind}>{targetKindLabel(kind, t)}</option>)}
          </select>
        </label>
        <p className="rv-muted">{form.kind === "skill_root"
          ? t("Select a single skill or a folder of skills. AI can read SKILL.md and Markdown files under references.")
          : form.kind === "doc_root"
          ? t("When you select this folder for analysis, AI can read Markdown files here and directly under docs. Hidden files are skipped.")
          : t("AI can review AGENTS.md, README.md, TODO.md, SKILL.md and Markdown files directly under docs.")}</p>
        <label>{t("Full folder path")}
          <input value={form.root_path} required onChange={e => setForm({ ...form, root_path: e.target.value })} />
        </label>
        <div className="rv-row">
          <FolderButton onPick={root_path => setForm({ ...form, root_path })} />
          {session?.cwd && <button className="rv-link" type="button" onClick={() => setForm({ ...form, root_path: session.cwd, kind: "project" })}>{t("Use the selected session’s folder")}</button>}
        </div>
        {exists && <span className="rv-warning">{t("This folder is already listed. Check whether it is enabled below.")}</span>}
        <label>{t("Display name (optional)")}
          <input value={form.name} onChange={e => setForm({ ...form, name: e.target.value })} />
        </label>
        <p className="rv-safety"><Icon name="shield" size={18} />{t("Adding a folder does not start a task or allow file edits.")}</p>
        <div className="rv-row">
          <button className="button primary" disabled={!form.root_path.trim() || !!exists}>{t("Add folder")}</button>
          <button className="button" type="button" onClick={() => { setForm(null); action.clear(); }}>{t("Cancel")}</button>
        </div>
      </form> : <div className="rv-row">
        <button type="button" className="button primary" onClick={() => {
          setForm({ kind: "doc_root", name: "", root_path: "" });
          setNotice(null);
          action.clear();
        }}><Icon name="plus" size={16} />{t("Add folder")}</button>
        {workspace.targets.length > 4 && <Search label={t("Find a folder")} value={search} onChange={setSearch} />}
      </div>}
      <Problem error={action.error} action />
      {notice && <div tabIndex={-1} ref={confirmation} className="rv-note success">
        <span role="status">{t(notice.message)}</span>
        {notice.added && onChoose && <div className="rv-row">
          <button type="button" className="button" onClick={() => { onChoose(notice.added.id); close(); }}>
            {t("Select {folder} and return", { folder: notice.added.name })}
          </button>
        </div>}
      </div>}
      {!targets.length && <p className="rv-muted">{search
        ? t("No matching folders. Try a shorter name or clear the search.")
        : t("No folders yet. Select a session and create a summary to detect its project.")}</p>}
      {targets.map(item => <div key={item.id} className="rv-inset rv-stack tight">
        <div className="rv-between">
          <FolderLabel item={item} />
          <Badge tone={item.enabled ? "positive" : ""}>{item.enabled ? t("Enabled") : t("Disabled")}</Badge>
        </div>
        <p className="rv-muted">{item.is_git_repo
          ? t("Git project · edits default to an independent copy.")
          : t("No Git repository at this level · approved edits write to the original files.")}</p>
        <div className="rv-row">
          <button type="button" className="rv-link" onClick={() => run({ op: "set_target_enabled", id: item.id, updated_at: item.updated_at, enabled: !item.enabled },
            item.enabled ? "Folder disabled. Check rules that use it." : "Folder enabled.")}>{item.enabled ? t("Disable") : t("Enable")}</button>
          <button type="button" className="rv-link" onClick={() => setRemoving(item)}>{t("Remove folder…")}</button>
        </div>
        {removing?.id === item.id && <div className="rv-note warn">
          <strong>{t("Remove this folder from the list?")}</strong>
          <ul>
            <li>{t("Files and history are kept.")}</li>
            <li>{t("Check any rules that use this folder.")}</li>
            {item.kind === "project" && <li>{t("Projects can be detected again. Disable the folder to keep it excluded.")}</li>}
          </ul>
          <div className="rv-row">
            <button className="button" type="button" onClick={() => setRemoving(null)}>{t("Cancel")}</button>
            <button className="button" type="button" onClick={() => run({ op: "remove_target", id: removing.id, updated_at: removing.updated_at }, "Folder removed. Files are unchanged.")}>{t("Remove listing")}</button>
          </div>
        </div>}
      </div>)}
    </fieldset>
  </Dialog>;
}
