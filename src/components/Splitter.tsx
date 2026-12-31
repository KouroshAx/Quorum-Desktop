import { useRef } from "react";
import { useApp } from "../store";

const MIN = 220;
const MAX = 560;
const DEFAULT = 300;

/** Draggable divider between the channel list and the chat. Double-click resets it. */
export function Splitter() {
  const { settings, actions } = useApp();
  const drag = useRef<{ startX: number; startW: number } | null>(null);

  const clamp = (w: number) => Math.min(MAX, Math.max(MIN, Math.round(w)));

  return (
    <div
      className="splitter"
      role="separator"
      aria-orientation="vertical"
      aria-label="Resize channel list"
      aria-valuenow={settings.sidebarWidth}
      aria-valuemin={MIN}
      aria-valuemax={MAX}
      tabIndex={0}
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        drag.current = { startX: e.clientX, startW: settings.sidebarWidth };
        document.body.classList.add("resizing");
      }}
      onPointerMove={(e) => {
        if (!drag.current) return;
        actions.updateSettings({ sidebarWidth: clamp(drag.current.startW + e.clientX - drag.current.startX) });
      }}
      onPointerUp={() => { drag.current = null; document.body.classList.remove("resizing"); }}
      onPointerCancel={() => { drag.current = null; document.body.classList.remove("resizing"); }}
      onDoubleClick={() => actions.updateSettings({ sidebarWidth: DEFAULT })}
      onKeyDown={(e) => {
        if (e.key === "ArrowLeft") actions.updateSettings({ sidebarWidth: clamp(settings.sidebarWidth - 16) });
        if (e.key === "ArrowRight") actions.updateSettings({ sidebarWidth: clamp(settings.sidebarWidth + 16) });
      }}
    />
  );
}
