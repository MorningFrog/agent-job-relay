import React, { useState } from "react";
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

export function DirectoryChoices({ manual = false, values, onChange, skip = [], items = [], expanded = false, onRefresh }) {
  const { t } = useLocale();
  const { workspace, show } = useDesk();
  const [search, setSearch] = useState("");
  const enabled = [...new Map([...items, ...workspace.targets].map(item => [item.id, item])).values()]
    .filter(item => item.enabled !== false && !skip.includes(item.id));
  const available = enabled.filter(row => !values.includes(row.id));
  const choices = filter(available, search);
  function checkbox(item, checked) {
    return <label className="rv-check rv-folder" key={item.id}>
      <input type="checkbox" checked={checked}
        disabled={!checked && values.length >= 64}
        onChange={() => onChange(checked ? values.filter(id => item.id !== id) : [...values, item.id])} />
      <FolderLabel item={item} />
    </label>;
  }
  return <div className="rv-stack tight">
    <div className="rv-between">
      <h3>{manual ? t("Folders for suggestions") : t("Additional folders")}</h3>
      <button type="button" className="rv-link" onClick={() => show(Directories, { onRefresh })}>{t("Manage folders")}</button>
    </div>
    <p className="rv-muted">{t("Documents from these folders will accompany the session summary.")}</p>
    {values.map(id => {
      const current = enabled.find(item => item.id === id);
      if (current) return checkbox(current, true);
      const disabled = workspace.targets.find(item => item.id === id);
      return <div className="rv-between rv-note warn" key={id}>
        <span>{disabled?.name} {t("Folder unavailable")}</span>
        <button className="button" type="button" onClick={() => onChange(values.filter(key => key !== id))}>{t("Remove from selection")}</button>
      </div>;
    })}
    {available.length > 0 && <details open={expanded || undefined}>
      <summary>{t("Choose other folders ({count})", { count: available.length })}</summary>
      {available.length > 5 && <Search value={search} onChange={setSearch} label={t("Find a folder")} />}
      <div className="rv-choices">
        {choices.map(item => checkbox(item, false))}
        {!choices.length && <p>{t("No matching folders. Try a shorter name or clear the search.")}</p>}
      </div>
    </details>}
  </div>;
}

export function Directories({ onRefresh }) {
  const { t } = useLocale();
  const { workspace, session } = useDesk();
  const action = useAction();
  const [search, setSearch] = useState("");
  const [form, setForm] = useState(null);
  const [removing, setRemoving] = useState("");
  const [notice, setNotice] = useState("");
  const targets = filter(workspace.targets, search);
  const dynamic = workspace.policies.filter(r => r.enabled && r.action_mode === "auto_distill"
    && r.include_project == null && !r.target_ids.length);
  const exists = form && workspace.targets.find(tg => tg.root_path === form.root_path.trim());
  function run(body, success) {
    setNotice("");
    action.run(body, () => {
      setForm(null);
      setRemoving("");
      setSearch("");
      setNotice(success);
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
          <select value={form.kind} onChange={e => setForm({ ...form, kind: e.target.value })}>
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
          setNotice("");
          action.clear();
        }}><Icon name="plus" size={16} />{t("Add folder")}</button>
        {workspace.targets.length > 4 && <Search label={t("Find a folder")} value={search} onChange={setSearch} />}
      </div>}
      <Problem error={action.error} action />
      {notice && <p role="status" className="rv-note success">{t(notice)}</p>}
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
          <button type="button" className="rv-link" onClick={() => run({ op: "set_target_enabled", id: item.id, enabled: !item.enabled },
            item.enabled ? "Folder disabled. Check rules that use it." : "Folder enabled.")}>{item.enabled ? t("Disable") : t("Enable")}</button>
          <button type="button" className="rv-link" onClick={() => setRemoving(item.id)}>{t("Remove folder…")}</button>
        </div>
        {removing === item.id && <div className="rv-note warn">
          <strong>{t("Remove this folder from the list?")}</strong>
          <ul>
            <li>{t("Files and history are kept.")}</li>
            <li>{t("Check any rules that use this folder.")}</li>
            {item.kind === "project" && <li>{t("Projects can be detected again. Disable the folder to keep it excluded.")}</li>}
          </ul>
          <div className="rv-row">
            <button className="button" type="button" onClick={() => setRemoving("")}>{t("Cancel")}</button>
            <button className="button" type="button" onClick={() => run({ op: "remove_target", id: item.id }, "Folder removed. Files are unchanged.")}>{t("Remove listing")}</button>
          </div>
        </div>}
      </div>)}
    </fieldset>
  </Dialog>;
}
