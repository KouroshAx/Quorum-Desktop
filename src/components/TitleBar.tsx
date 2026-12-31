// Our own window controls, replacing the operating system's title bar.
import { useEffect, useState } from "react";
import { Copy, Minus, PictureInPicture2, Square, X } from "lucide-react";
import { isTauri } from "../api";
import { useApp } from "../store";

export const TITLEBAR_HEIGHT = 32;

export function TitleBar() {
  const [maximized, setMaximized] = useState(false);
  const { settings, actions } = useApp();
  const overlayOn = settings.overlayEnabled;

  useEffect(() => {
    if (!isTauri) return;
    let off: (() => void) | undefined;
    let dead = false;
    void (async () => {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      const win = getCurrentWindow();
      const refresh = async () => { if (!dead) setMaximized(await win.isMaximized()); };
      await refresh();
      const un = await win.onResized(() => { void refresh(); });
      if (dead) un(); else off = un;
    })();
    return () => { dead = true; off?.(); };
  }, []);

  const act = async (what: "min" | "max" | "close") => {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const win = getCurrentWindow();
    if (what === "min") await win.minimize();
    else if (what === "max") await win.toggleMaximize();
    else await win.close();
  };

  return (
    <div className="titlebar" data-tauri-drag-region>
      <span className="titlebar-name" data-tauri-drag-region>Quorum</span>
      <div className="titlebar-btns">
        <button
          className={`tb-toggle${overlayOn ? " on" : ""}`} aria-pressed={overlayOn}
          aria-label="Voice overlay" title={overlayOn ? "Voice overlay: on" : "Voice overlay: off"}
          onClick={() => actions.updateSettings({ overlayEnabled: !overlayOn })}
        >
          <PictureInPicture2 size={15} strokeWidth={1.6} />
        </button>
        <span className="titlebar-sep" aria-hidden />
        <button aria-label="Minimize" title="Minimize" onClick={() => void act("min")}><Minus size={14} strokeWidth={1.6} /></button>
        <button aria-label={maximized ? "Restore" : "Maximize"} title={maximized ? "Restore" : "Maximize"} onClick={() => void act("max")}>
          {maximized ? <Copy size={12} strokeWidth={1.6} /> : <Square size={12} strokeWidth={1.6} />}
        </button>
        <button className="close" aria-label="Close" title="Close" onClick={() => void act("close")}><X size={14} strokeWidth={1.6} /></button>
      </div>
    </div>
  );
}
