import React, { useId, useState } from "react";
import { useLocale } from "../LocaleProvider.jsx";
import { activeStatuses, allStatuses, allTypes, names, taskTypeNames } from "../view.js";
import { Icon } from "./Icons.jsx";
import "./TaskFilters.css";

function FilterGroup({ title, options, labels, selected, onChange, children }) {
  const { t } = useLocale();
  const id = useId();
  function toggle(value) {
    const next = new Set(selected);
    if (next.has(value)) next.delete(value);
    else next.add(value);
    onChange(options.filter(option => next.has(option)));
  }
  return (
    <div role="group" aria-labelledby={id} className="task-filter-group">
      <div className="filter-heading">
        <strong id={id}>{title}</strong>
        <span>{selected.length} / {options.length}</span>
        <div className="filter-actions">
          {children}
          <button type="button" className="text-action" disabled={selected.length === options.length}
            onClick={() => onChange(options)}>{t("Select all")}</button>
          <button type="button" className="text-action" disabled={!selected.length}
            onClick={() => onChange([])}>{t("Clear all")}</button>
        </div>
      </div>
      <div className="filter-options">
        {options.map(value => (
          <label key={value}>
            <input type="checkbox" checked={selected.includes(value)} onChange={() => toggle(value)} />
            {t(labels[value])}
          </label>
        ))}
      </div>
    </div>
  );
}

export function TaskFilters({ types, setTypes, statuses, setStatuses, children }) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const id = useId();
  const restricted = types.length !== allTypes.length || statuses.length !== allStatuses.length;
  return <>
    <div className="toolbar task-filters">
      {children}
      <button type="button" className="button filter-toggle" aria-expanded={open} aria-controls={id}
        onClick={() => setOpen(!open)}>
        <Icon name="filter" size={15} />{t("Filters")}<Icon name="arrow" size={13} />
      </button>
    </div>
    <div id={id} hidden={!open} className="task-filter-panel">
      <FilterGroup title={t("Task type")} labels={taskTypeNames} options={allTypes}
        selected={types} onChange={setTypes} />
      <FilterGroup title={t("Status")} labels={names} options={allStatuses}
        selected={statuses} onChange={setStatuses}>
        <button type="button" className="text-action" onClick={() => setStatuses(activeStatuses)}>
          {t("Active only")}
        </button>
      </FilterGroup>
    </div>
    {!open && restricted && <div className="filter-summary">
      {types.length !== allTypes.length && <span>{t("Task type")} · {types.map(type => t(taskTypeNames[type])).join(", ") || t("None")}</span>}
      {statuses.length !== allStatuses.length && <span>{t("Status")} · {statuses.map(status => t(names[status])).join(", ") || t("None")}</span>}
    </div>}
  </>;
}
