import { useEffect, useState } from "react";
import { AppWindow, Monitor } from "lucide-react";
import { Modal } from "./Modal";
import { getApi } from "../api";
import { useApp } from "../store";
import type { ShareSources } from "../types";

/** Matches the presets in the backend (`Quality::preset`). */
export const QUALITIES: Array<{ id: string; label: string; mbps: number }> = [
  { id: "720p30", label: "720p, 30 fps", mbps: 2.5 },
  { id: "1080p30", label: "1080p, 30 fps", mbps: 5 },
  { id: "1080p60", label: "1080p, 60 fps (needs a fast connection)", mbps: 8 },
  { id: "1440p30", label: "1440p, 30 fps (needs a fast connection)", mbps: 8 },
];

type Pick = { kind: "monitor" | "window"; id: number };

export function ShareDialog({ onClose }: { onClose: () => void }) {
  const { settings, share, actions } = useApp();
  const [sources, setSources] = useState<ShareSources | null>(null);
  const [tab, setTab] = useState<"monitor" | "window">("monitor");
  const [pick, setPick] = useState<Pick | null>(null);
  const [error, setError] = useState<string | null>(null);
  const quality = QUALITIES.find((q) => q.id === settings.shareQuality) ?? QUALITIES[1];

  useEffect(() => {
    let cancelled = false;
    getApi()
      .then((api) => api.shareSources())
      .then((s) => {
        if (cancelled) return;
        setSources(s);
        if (s.monitors.length > 0) setPick({ kind: "monitor", id: s.monitors[0].id });
        else if (s.windows.length > 0) { setTab("window"); setPick({ kind: "window", id: s.windows[0].id }); }
      })
      .catch((e) => { if (!cancelled) setError(String(e)); });
    return () => { cancelled = true; };
  }, []);

  if (!share.supported) {
    return (
      <Modal title="Share your screen" onClose={onClose}>
        <div className="form">
          <p className="hint">Sharing your screen is only available on Windows. You can still watch other people&apos;s shares.</p>
          <button className="btn ghost" onClick={onClose}>OK</button>
        </div>
      </Modal>
    );
  }

  const start = () => {
    if (!pick) return;
    actions.shareStart(pick.kind, pick.id, quality.id, settings.shareAudio);
    onClose();
  };

  return (
    <Modal title="Share your screen" onClose={onClose} wide>
      <div className="form share-dialog">
        <div className="seg" role="tablist">
          <button role="tab" aria-selected={tab === "monitor"} className={tab === "monitor" ? "active" : ""} onClick={() => setTab("monitor")}>
            <Monitor size={15} /> Screens
          </button>
          <button role="tab" aria-selected={tab === "window"} className={tab === "window" ? "active" : ""} onClick={() => setTab("window")}>
            <AppWindow size={15} /> Windows
          </button>
        </div>

        {error && <p className="hint error">Could not list what can be shared: {error}</p>}
        {!sources && !error && <p className="hint">Looking for screens and windows…</p>}

        {sources && (
          <ul className="share-sources" role="listbox" aria-label={tab === "monitor" ? "Screens" : "Windows"}>
            {tab === "monitor" && sources.monitors.map((m) => (
              <li key={`m${m.id}`}>
                <button
                  role="option" aria-selected={pick?.kind === "monitor" && pick.id === m.id}
                  className={pick?.kind === "monitor" && pick.id === m.id ? "active" : ""}
                  onClick={() => setPick({ kind: "monitor", id: m.id })}
                >
                  <Monitor size={18} />
                  <span><strong>{m.name}</strong><small>{m.w} × {m.h}</small></span>
                </button>
              </li>
            ))}
            {tab === "window" && sources.windows.map((w) => (
              <li key={`w${w.id}`}>
                <button
                  role="option" aria-selected={pick?.kind === "window" && pick.id === w.id}
                  className={pick?.kind === "window" && pick.id === w.id ? "active" : ""}
                  onClick={() => setPick({ kind: "window", id: w.id })}
                >
                  <AppWindow size={18} />
                  <span><strong>{w.title}</strong><small>{w.process}</small></span>
                </button>
              </li>
            ))}
            {tab === "monitor" && sources.monitors.length === 0 && <li className="hint">No screens found.</li>}
            {tab === "window" && sources.windows.length === 0 && <li className="hint">No windows found.</li>}
          </ul>
        )}

        <label>
          Quality
          <select value={quality.id} onChange={(e) => actions.updateSettings({ shareQuality: e.target.value })}>
            {QUALITIES.map((q) => <option key={q.id} value={q.id}>{q.label}</option>)}
          </select>
        </label>
        <label className="check">
          <input type="checkbox" checked={settings.shareAudio} onChange={(e) => actions.updateSettings({ shareAudio: e.target.checked })} />
          Share computer sound
        </label>

        <div className="form-actions">
          <button className="btn ghost" onClick={onClose}>Cancel</button>
          <button className="btn primary" onClick={start} disabled={!pick}>Start sharing</button>
        </div>
      </div>
    </Modal>
  );
}
