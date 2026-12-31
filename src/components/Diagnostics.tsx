import { useCallback, useEffect, useRef, useState } from "react";
import { useApp } from "../store";

/** Recent connection and protocol messages. */
export function Diagnostics() {
  const { actions } = useApp();
  const [lines, setLines] = useState<string[]>([]);
  const box = useRef<HTMLPreElement>(null);

  const refresh = useCallback(async () => {
    try {
      const api = await actions.api();
      setLines(await api.getLogs());
    } catch { /* ignore */ }
  }, [actions]);

  useEffect(() => {
    void refresh();
    const t = window.setInterval(() => void refresh(), 2000);
    return () => window.clearInterval(t);
  }, [refresh]);

  useEffect(() => {
    const el = box.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [lines.length]);

  return (
    <div className="form">
      <pre className="logbox" ref={box}>{lines.length ? lines.join("\n") : "Nothing logged yet."}</pre>
      <div className="form-actions">
        <button className="btn ghost" onClick={() => {
          navigator.clipboard?.writeText(lines.join("\n")).then(
            () => actions.toast("Log copied", "info"), () => actions.toast("Could not access the clipboard"));
        }}>Copy log</button>
        <button className="btn ghost" onClick={async () => { const api = await actions.api(); await api.clearLogs(); void refresh(); }}>Clear</button>
      </div>
    </div>
  );
}
