import React, { useId, useLayoutEffect, useRef, useState } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { looksLikeFolderPath, targetKindLabel } from "../../insights.js";
import { Badge, Dialog, Fact, FolderButton, Path, Problem, Search, useAction, useDesk, useFocusAfterRender, visibleText } from "./Shared.jsx";
import { Icon } from "../Icons.jsx";

function FolderLabel({ item }) {
  const { t } = useLocale();
  return <div className="rv-folder-label">
    <div className="rv-row">
      <strong><bdi>{visibleText(item.name)}</bdi></strong>
      <span className="rv-muted">{targetKindLabel(item.kind, t)}{item.auto_discovered && " · " + t("Detected automatically")}</span>
    </div>
    <Path path={item.root_path} />
  </div>;
}

function filter(rows, search) {
  const text = search.trim().toLowerCase();
  return rows.filter(r => (r.name + " " + r.root_path).toLowerCase().includes(text));
}

export function DirectoryChoices({ manual = false, heading, values, onChange, items = [], expanded = false, onRefresh }) {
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
    if (!filter([targets.get(id)].filter(Boolean), search).length) setSearch("");
    onChange(values.filter(key => key !== id));
  }
  function manage() {
    show(Directories, { onRefresh, onChoose: !atLimit ? add : null });
  }
  return <div className="rv-stack tight">
    <div className="rv-between">
      <h3 ref={heading} tabIndex={manual ? -1 : undefined}>{manual ? t("Folders for suggestions") : t("Additional folders")}</h3>
      <button type="button" className="rv-link" onClick={manage}>{t("Manage folders")}</button>
    </div>
    {expanded && !values.length && manual ? <div className="rv-note warn">
      <strong>{t("Choose at least one folder.")}</strong>
      <p>{t("Use Manage folders to add or enable a missing folder.")}</p>
    </div> : <p className="rv-muted">{manual
      ? t("AI receives the session summary and copies of documents from the selected folders.")
      : t("Documents from these folders will accompany the session summary.")}</p>}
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

function affectedRules(policies, item) {
  const fixed = [], automatic = [];
  for (const rule of policies) {
    if (rule.action_mode !== "auto_distill") continue;
    const legacy = rule.include_project == null && !rule.target_ids.length;
    if (rule.target_ids.includes(item.id)) fixed.push(rule);
    else if (rule.enabled && (legacy || item.kind === "project" && rule.include_project)) automatic.push(rule);
  }
  return { fixed, automatic };
}

function RuleList({ rules }) {
  const { t } = useLocale();
  return <ul className="rv-list">{rules.map(rule => <li key={rule.id}>
    {rule.name} {!rule.enabled && <Badge>{t("Off")}</Badge>}
  </li>)}</ul>;
}

function folderAction(item, remove) {
  const { id, updated_at } = item;
  return remove ? { op: "remove_target", id, updated_at }
    : { op: "set_target_enabled", id, updated_at, enabled: !item.enabled };
}

function FolderConfirmation({ item, remove, onDone }) {
  const { t } = useLocale();
  const { workspace, close } = useDesk();
  const action = useAction();
  const { fixed, automatic } = affectedRules(workspace.policies, item);
  const enabling = !remove && !item.enabled;
  const current = workspace.targets.find(row => row.id === item.id);
  const changed = current?.updated_at !== item.updated_at;
  const submit = () => action.run(folderAction(item, remove), () => {
    close();
    onDone();
  });
  const title = remove ? t("Remove this folder from the list?")
    : enabling ? t("Enable this folder?") : t("Disable this folder?");
  return <Dialog compact title={title} busy={action.busy} footer={
    <button className="button primary" type="button" onClick={submit} disabled={action.busy || changed}>
      {remove ? t("Remove listing") : enabling ? t("Enable") : t("Disable")}
    </button>}>
    <FolderLabel item={item} />
    {changed ? <div role="alert" className="rv-note warn">{t("The folder settings changed. Check the latest list and try again.")}</div> : <>
      {!!fixed.length && <div className="rv-stack tight">
        <h3>{t("Rules that explicitly use this folder")}</h3>
        <RuleList rules={fixed} />
        <p className="rv-warning">{enabling
          ? t("These rules can send document copies to AI when enabled.")
          : remove ? t("Edit these rules to select another folder before their next AI analysis.")
            : t("AI analysis for these rules needs this folder. Re-enable it or edit the rules to continue.")}</p>
      </div>}
      {!!automatic.length && <div className="rv-stack tight">
        <h3>{item.kind === "project" ? t("Rules that can use matching projects") : t("Rules that use all shared folders")}</h3>
        <RuleList rules={automatic} />
        <p className="rv-muted">{enabling ? t("These rules can include this folder’s documents in AI requests.")
          : t("The rules stay on. They can still read session activity.")}</p>
      </div>}
      {remove && item.kind === "project" && <p className="rv-warning">{t("Projects can be detected again. Disable the folder to keep it excluded.")}</p>}
      <div className="rv-row rv-safety"><Icon name="shield" size={17} />{t("Files and history are kept.")}</div>
      <Problem error={action.error} action />
    </>}
  </Dialog>;
}

function FolderRow({ item, run, onDone }) {
  const { t } = useLocale();
  const { workspace, show } = useDesk();
  const { fixed, automatic } = affectedRules(workspace.policies, item);
  const confirm = fixed.length > 0 || automatic.length > 0;
  function change(remove) {
    const message = remove ? "Folder removed. Files are unchanged."
      : item.enabled ? "Folder disabled." : "Folder enabled.";
    if (remove || confirm) show(FolderConfirmation, { item, remove, onDone: () => onDone(message) });
    else run(folderAction(item, false), message);
  }
  return <article className="rv-directory rv-stack tight">
    <div className="rv-between">
      <FolderLabel item={item} />
      <Badge tone={item.enabled ? "positive" : ""}>{item.enabled ? t("Enabled") : t("Disabled")}</Badge>
    </div>
    <div className="rv-between">
      <span className="rv-muted">{item.is_git_repo
        ? t("Git · Separate copy by default")
        : t("If approved, edits go to the originals")}</span>
      <div className="rv-row">
        <button type="button" className="rv-link" onClick={() => change(false)}>
          {item.enabled ? t("Disable") : t("Enable")}{confirm && "…"}
        </button>
        <button type="button" className="rv-link" onClick={() => change(true)}>{t("Remove folder…")}</button>
      </div>
    </div>
  </article>;
}

export function Directories({ onRefresh, onChoose }) {
  const { t } = useLocale();
  const { workspace, session, close } = useDesk();
  const action = useAction();
  const [search, setSearch] = useState("");
  const [form, setForm] = useState(null);
  const [notice, setNotice] = useState(null);
  const confirmation = useRef(null);
  const kind = useRef(null);
  const addButton = useRef(null);
  const focusAfterRender = useFocusAfterRender();
  const targets = filter(workspace.targets, search);
  const dynamic = form ? affectedRules(workspace.policies, form).automatic : [];
  const exists = form && workspace.targets.find(tg => tg.root_path === form.root_path.trim());
  const relative = form?.root_path.trim() && !looksLikeFolderPath(form.root_path);
  const nameTooLong = form && new TextEncoder().encode(form.name.trim()).length > 120;
  const canAdd = form?.root_path.trim() && !relative && !exists && !nameTooLong;
  useLayoutEffect(() => {
    const node = form ? kind.current : confirmation.current;
    if (node && !action.busy && !action.error) {
      node.focus({ preventScroll: true });
      node.scrollIntoView({ block: "nearest" });
    }
  }, [!!form, notice, action.busy]);
  function done(message, added) {
    action.clear();
    setForm(null);
    if (added) setSearch("");
    setNotice({ message, added });
    onRefresh?.();
  }
  function run(body, message) {
    setNotice(null);
    action.run(body, result => done(message, body.op === "add_target" ? result.target : null));
  }
  function finishForm(searchFor) {
    if (searchFor) setSearch(searchFor);
    setForm(null);
    action.clear();
    focusAfterRender(() => addButton.current?.focus());
  }
  return <Dialog busy={action.busy} title={form ? t("Add folder") : t("Manage folders")}>
    {!form && <dl className="rv-facts">
      <Fact label={t("Projects")}>{t("Creating a summary detects the session’s project automatically.")}</Fact>
      <Fact label={t("Docs and skills")}>{t("Add folders here to make them available for analysis.")}</Fact>
    </dl>}
    <fieldset disabled={action.busy} className="rv-stack">
      {form ? <form className="rv-stack" onSubmit={e => {
        e.preventDefault();
        if (canAdd) run({ op: "add_target", target: { ...form, root_path: form.root_path.trim(), name: form.name.trim() || null } },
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
          <input aria-invalid={!!relative} value={form.root_path} required onChange={e => setForm({ ...form, root_path: e.target.value })} />
        </label>
        <div className="rv-row">
          <FolderButton onPick={root_path => setForm({ ...form, root_path })} />
          {session?.cwd && <button className="rv-link" type="button" onClick={() => setForm({ ...form, root_path: session.cwd, kind: "project" })}>{t("Use the selected session’s folder")}</button>}
        </div>
        {relative && <span className="rv-warning">{t("Enter a full path or use Choose folder.")}</span>}
        {exists && <div className="rv-note rv-between">
          <span>{t("This folder is already listed.")}</span>
          <button type="button" className="rv-link" onClick={() => finishForm(exists.root_path)}>{t("View folder")}</button>
        </div>}
        <label>{t("Display name (optional)")}
          <input aria-invalid={nameTooLong} value={form.name} onChange={e => setForm({ ...form, name: e.target.value })} />
        </label>
        {nameTooLong && <span className="rv-warning">{t("Shorten the display name to 120 bytes or less.")}</span>}
        {!!dynamic.length && <div className="rv-note warn rv-stack tight">
          <strong>{form.kind === "project"
            ? t("These rules can send this project’s documents to AI for matching sessions.")
            : t("These rules include every shared folder you enable, including new ones.")}</strong>
          <RuleList rules={dynamic} />
        </div>}
        <p className="rv-safety"><Icon name="shield" size={18} />{t("Adding a folder does not start a task or allow file edits.")}</p>
        <div className="rv-row">
          <button className="button primary" disabled={!canAdd}>{t("Add folder")}</button>
          <button className="button" type="button" onClick={() => finishForm()}>{t("Cancel")}</button>
        </div>
      </form> : <div className="rv-row">
        <button ref={addButton} type="button" className="button primary" onClick={() => {
          setForm({ kind: "doc_root", name: "", root_path: "" });
          setNotice(null);
          action.clear();
        }}><Icon name="plus" size={16} />{t("Add folder")}</button>
        {(search || workspace.targets.length > 4) && <Search label={t("Find a folder")} value={search} onChange={setSearch} />}
      </div>}
      <Problem error={action.error} action />
      {notice && <div tabIndex={-1} ref={confirmation} className="rv-note success rv-between">
        <span role="status">{t(notice.message)}</span>
        {notice.added && onChoose && workspace.targets.some(row => row.id === notice.added.id && row.enabled) &&
          <button type="button" className="button" onClick={() => { onChoose(notice.added.id); close(); }}>
            {t("Select {folder} and return", { folder: visibleText(notice.added.name) })}
          </button>}
      </div>}
      {!form && (targets.length ? <div className="rv-directory-list">
        {targets.map(item => <FolderRow key={item.id} item={item} run={run} onDone={done} />)}
      </div> : <p className="rv-muted">{search
        ? t("No matching folders. Try a shorter name or clear the search.")
        : t("No folders yet. Select a session and create a summary to detect its project.")}</p>)}
    </fieldset>
  </Dialog>;
}
