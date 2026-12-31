// The voice overlay is a transparent, frameless, click-through, always-on-top window (label "talkers").
// The main window feeds it live state over events; the overlay places and draws itself.
import { isTauri } from "./api";

export const OVERLAY_LABEL = "talkers";
export const OVERLAY_EVENT = "quorum-overlay";
export const OVERLAY_READY = "quorum-overlay-ready";
/** Profile pictures travel separately (member id -> image) so the big images aren't resent on every talking change. */
export const OVERLAY_AVATARS = "quorum-overlay-avatars";

export interface OverlayMember {
  id: number;
  name: string;
  talking: boolean;
  mic: boolean;   // microphone muted
  deaf: boolean;  // speakers muted
  own: boolean;
}
export interface OverlayConfig {
  anchor: "tl" | "tr" | "bl" | "br";
  scale: number;
  opacity: number;
  showSilent: boolean;
  icons: boolean;
}
export interface OverlayPayload { cfg: OverlayConfig; members: OverlayMember[] }

export async function openOverlay(): Promise<void> {
  if (!isTauri) return;
  try {
    const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow");
    if (await WebviewWindow.getByLabel(OVERLAY_LABEL)) return;
    const win = new WebviewWindow(OVERLAY_LABEL, {
      url: "index.html?overlay=1",
      title: "Quorum overlay",
      width: 300,
      height: 440,
      visible: false, // the overlay shows itself once it has put itself in its corner
      decorations: false,
      transparent: true,
      shadow: false,
      alwaysOnTop: true,
      skipTaskbar: true,
      resizable: false,
      focus: false,
    });
    await win.once("tauri://error", (e) => console.error("overlay failed", e));
  } catch (e) { console.error("overlay failed", e); }
}

export async function closeOverlay(): Promise<void> {
  if (!isTauri) return;
  try {
    const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow");
    const w = await WebviewWindow.getByLabel(OVERLAY_LABEL);
    if (w) await w.close();
  } catch { /* already gone */ }
}
