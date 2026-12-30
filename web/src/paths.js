// Show directional overrides literally so text and file names read in their
// stored order. Keep genuine right-to-left language text as written.
export function visibleText(value) {
  return value?.replace(/[\u202a-\u202e\u2066-\u2069]/g, ch => "\\u" + ch.codePointAt(0).toString(16));
}

// Use the shortest distinct suffix in a list. Repeated occurrences of one
// path share the same name. Preserve the original spelling at the root.
export function pathLabelMap(paths) {
  const distinct = new Map();
  const suffixes = new Map();
  for (const path of new Set(paths)) {
    const parts = (path || "").split(/[\\/]/).filter(Boolean);
    distinct.set(path, parts);
    let node = suffixes;
    for (let i = parts.length - 1; i >= 0; i--) {
      const name = parts[i];
      if (!node.has(name)) node.set(name, { count: 0, parents: new Map() });
      const entry = node.get(name);
      entry.count++;
      node = entry.parents;
    }
  }
  for (const [path, parts] of distinct) {
    let node = suffixes;
    let label = path || "";
    for (let i = parts.length - 1; i > 0; i--) {
      const entry = node.get(parts[i]);
      if (entry.count === 1) {
        label = parts.slice(i).join("/");
        break;
      }
      node = entry.parents;
    }
    distinct.set(path, label);
  }
  return distinct;
}

export function pathLabels(paths) {
  const labels = pathLabelMap(paths);
  return paths.map(path => labels.get(path));
}
