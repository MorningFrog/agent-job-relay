import { useEffect, useState } from "react";
import { postJson } from "./transport.js";

export function useInsightsCount(token, page) {
  const [count, setCount] = useState(0);
  useEffect(() => {
    if (!token || page === "insights") return;
    const ctrl = new AbortController();
    let timer;
    async function load() {
      try {
        const data = await postJson("/api/insights", { op: "summary" }, token, fetch, ctrl.signal);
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
