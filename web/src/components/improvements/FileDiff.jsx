import React, { useMemo } from "react";
import { useLocale } from "../../LocaleProvider.jsx";
import { Path, visibleText } from "./Shared.jsx";

// The reviewed patch stays untouched. A removed line uses its original line
// number. Added and unchanged lines use the number in the resulting document.
export function diffRows(patch, t) {
  const lines = patch.split("\n");
  // Very large runs of short or blank lines can fit in a 512 KiB patch.
  // Group adjacent lines of the same kind without dropping any of the text.
  const groupSize = Math.ceil(lines.length / 2000);
  const rows = [];
  let before, after, added = 0, removed = 0;
  for (const raw of lines) {
    if (!raw) continue;
    const range = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(raw);
    if (range) {
      const first = before == null;
      before = Number(range[1]);
      after = Number(range[2]);
      if (first && Math.max(before, after) === 1) continue;
      const text = !before || !after || before === after ? t("From line {line}", { line: before || after })
        : t("Original line {before} → Updated line {after}", { before, after });
      rows.push({ tone: "hunk", text });
      continue;
    }
    if (before == null) {
      const mode = /^(old|new|deleted) (?:file )?mode (\d+)$/.exec(raw);
      if (!mode) continue;
      const [, kind, code] = mode;
      if (kind === "new" && code === "100644" && raw.startsWith("new file mode ")) continue;
      const permission = code === "100755" ? t("Executable") : code === "100644" ? t("Regular file") : code;
      rows.push({ tone: "metadata", text: kind === "new" ? t("New permissions · {permission}", { permission })
        : t("Original permissions · {permission}", { permission }) });
      continue;
    }
    if (!/^[+ -]/.test(raw)) {
      rows.push({ tone: "metadata", text: raw === "\\ No newline at end of file"
        ? t("No newline at the end of this file") : visibleText(raw) });
      continue;
    }
    const plus = raw[0] === "+", minus = raw[0] === "-";
    const tone = plus ? "added" : minus ? "removed" : "context";
    const line = minus ? before : after;
    if (plus) added++;
    else before++;
    if (minus) removed++;
    else after++;
    const text = visibleText(raw.slice(1));
    const previous = rows.at(-1);
    if (previous?.tone === tone && line - previous.line < groupSize) {
      previous.text += "\n" + text;
      previous.end = line;
    } else {
      rows.push({ line, mark: plus ? "+" : minus ? "−" : "", tone, text });
    }
  }
  if (before == null && /^new file mode /m.test(patch)) {
    rows.push({ tone: "metadata", text: t("This creates an empty file.") });
  }
  return { rows, added, removed };
}

export function FileDiff({ file }) {
  const { t } = useLocale();
  const { rows, added, removed } = useMemo(() => diffRows(file.diff, t), [file.diff, t]);
  return <details className="rv-diff" open>
    <summary><Path path={file.path} /> {file.new_file || file.diff.includes("\nnew file mode ") ? t("New file") : file.diff.includes("\ndeleted file mode ") ? t("Deleted file") : ""}
      {" · "} <strong className="positive">+{added}</strong> <strong className="negative">−{removed}</strong>
    </summary>
    <pre dir="ltr" tabIndex={0} aria-label={t("Changes in {file}", { file: visibleText(file.path) })}>
      {rows.map((row, i) => row.line == null ? <span key={i} className={row.tone}>{row.text}</span>
        : <span key={i} className={"rv-diff-line " + row.tone}>
          <span className="rv-line-number" aria-hidden="true">{row.line}{row.end && "–" + row.end}</span>
          <span className="rv-line-mark">{row.mark}</span>
          <span>{row.text + "\n"}</span>
        </span>)}
    </pre>
  </details>;
}
