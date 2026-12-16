import React from "react";
import { Icon } from "./Icons.jsx";

export function FeedbackHeading({ icon, title, status, tone }) {
  return <div className="feedback-heading">
    <span className="feedback-icon"><Icon name={icon} size={17} /></span>
    <h3>{title}</h3>
    <span className={`feedback-badge${tone ? ` ${tone}` : ""}`}>{status}</span>
  </div>;
}

export function FeedbackDisclosure({ title, count, children, onToggle }) {
  return <details className="feedback-disclosure" onToggle={onToggle}>
    <summary><Icon name="arrow" size={14} />{title}
      {count != null && <span className="feedback-count">{count}</span>}
    </summary>
    <div className="feedback-disclosure-body">{children}</div>
  </details>;
}
