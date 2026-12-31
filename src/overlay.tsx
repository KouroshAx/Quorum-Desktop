// The voice overlay itself: no window chrome, click-through, drawn in a screen corner.
// Everyone in your voice channel is listed, dimmed until they talk, with mic / deafen status.
import { useEffect, useState } from "react";
import { HeadphoneOff, MicOff } from "lucide-react";
import { OVERLAY_AVATARS, OVERLAY_EVENT, OVERLAY_READY } from "./overlayWindow";
import type { OverlayConfig, OverlayPayload } from "./overlayWindow";

const MAX_ROWS = 10;
const MARGIN = 16;        // logical px from the screen edge
const BOTTOM_EXTRA = 48;  // keeps bottom anchors clear of a taskbar

const hue = (s: string) => { let h = 0; for (const ch of s) h = (h * 31 + ch.charCodeAt(0)) % 360; return h; };

async function place(cfg: OverlayConfig) {
  const { getCurrentWindow, primaryMonitor } = await import("@tauri-apps/api/window");
  const { LogicalSize, PhysicalPosition } = await import("@tauri-apps/api/dpi");
  const win = getCurrentWindow();
  const mon = await primaryMonitor();
  const w = Math.round(260 * cfg.scale);
  const h = Math.round(420 * cfg.scale);
  await win.setSize(new LogicalSize(w, h));
  if (mon) {
    const sf = mon.scaleFactor;
    const right = cfg.anchor === "tr" || cfg.anchor === "br";
    const bottom = cfg.anchor === "bl" || cfg.anchor === "br";
    const x = mon.position.x + (right ? mon.size.width - (w + MARGIN) * sf : MARGIN * sf);
    const y = mon.position.y + (bottom ? mon.size.height - (h + MARGIN + BOTTOM_EXTRA) * sf : MARGIN * sf);
    await win.setPosition(new PhysicalPosition(Math.round(x), Math.round(y)));
  }
  await win.setAlwaysOnTop(true);
  await win.setIgnoreCursorEvents(true); // clicks fall straight through to the game
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("prepare_overlay").catch(() => {});
  await win.show();
}

export function TalkOverlay() {
  const [data, setData] = useState<OverlayPayload | null>(null);
  const [avatars, setAvatars] = useState<Record<number, string>>({});

  useEffect(() => {
    document.documentElement.classList.add("q-overlay-root");
    let off: (() => void) | undefined;
    let dead = false;
    void (async () => {
      const { listen, emit } = await import("@tauri-apps/api/event");
      const un = await listen<OverlayPayload>(OVERLAY_EVENT, (e) => setData(e.payload));
      const unAv = await listen<Record<number, string>>(OVERLAY_AVATARS, (e) => setAvatars(e.payload));
      if (dead) { un(); unAv(); return; }
      off = () => { un(); unAv(); };
      await emit(OVERLAY_READY, {});
    })();
    return () => { dead = true; off?.(); };
  }, []);

  const cfg = data?.cfg;
  useEffect(() => {
    if (!cfg) return;
    document.documentElement.style.fontSize = `${13 * cfg.scale}px`;
    void place(cfg).catch((e) => console.error("overlay placement failed", e));
  }, [cfg?.anchor, cfg?.scale]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!data || !cfg) return <div className="q-ov" />;

  const visible = data.members.filter((m) => cfg.showSilent || m.talking);
  const shown = visible.slice(0, MAX_ROWS);
  const extra = visible.length - shown.length;
  const right = cfg.anchor === "tr" || cfg.anchor === "br";
  const bottom = cfg.anchor === "bl" || cfg.anchor === "br";

  return (
    <div className={`q-ov${right ? " right" : ""}${bottom ? " bottom" : ""}`} style={{ ["--ov" as string]: cfg.opacity }}>
      {shown.map((m) => (
        <div key={m.id} className={`q-ov-row${m.talking ? " talking" : ""}`}>
          <span className="q-ov-avatar" style={{ background: `hsl(${hue(m.name)} 38% 38%)` }}>
            {avatars[m.id] ? <img src={avatars[m.id]} alt="" draggable={false} /> : m.name.slice(0, 1).toUpperCase()}
          </span>
          <span className="q-ov-name">{m.name}</span>
          {cfg.icons && (m.mic || m.deaf) && (
            <span className="q-ov-flags">
              {m.mic && <MicOff size="1em" />}
              {m.deaf && <HeadphoneOff size="1em" />}
            </span>
          )}
        </div>
      ))}
      {extra > 0 && <div className="q-ov-more">+{extra} more</div>}
    </div>
  );
}
