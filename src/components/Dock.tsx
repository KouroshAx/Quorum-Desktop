import { useRef, useState } from "react";
import { Check, Circle, CircleDot, Eye, Headphones, Mic, Moon, PhoneOff, ScreenShare, Shield, X } from "lucide-react";
import { MuteIcon } from "./MuteIcon";
import { useApp } from "../store";
import type { StatusId } from "../types";
import { prettyAccelerator } from "../util";
import { Avatar } from "./Avatar";
import { Portal } from "./Portal";
import { ShareDialog } from "./ShareDialog";

const STATUSES: Array<{ id: StatusId; label: string; hint: string }> = [
  { id: "online", label: "Online", hint: "Available" },
  { id: "away", label: "Away", hint: "Shows a message next to your name" },
  { id: "busy", label: "Busy", hint: "Do not disturb" },
];

export function Dock() {
  const { state, settings, inputMuted, outputMuted, whisper, recording, share, actions } = useApp();
  const [menu, setMenu] = useState(false);
  const [shareOpen, setShareOpen] = useState(false);
  const sharing = share.sharing;
  const watchers = sharing ? sharing.viewers.filter((v) => v.live).length : 0;
  const dockRef = useRef<HTMLElement>(null);
  const connected = state.conn === "connected";
  const ownSpeaking = !!state.snap && state.talking.has(state.snap.ownId);
  const me = state.snap?.clients.find((c) => c.id === state.snap?.ownId);
  const whisperNames = [
    ...whisper.channels.map((id) => state.snap?.channels.find((c) => c.id === id)?.name).filter(Boolean),
    ...whisper.clients.map((id) => state.snap?.clients.find((c) => c.id === id)?.name).filter(Boolean),
  ] as string[];
  const name = me?.name ?? (settings.nickname || "Not connected");

  const voiceHint =
    outputMuted ? "Deafened"
    : inputMuted ? "Microphone muted"
    : settings.voiceMode === "ptt" ? `Hold ${prettyAccelerator(settings.pttKey)} to talk`
    : settings.voiceMode === "vad" ? "Voice activation"
    : "Always transmitting";

  return (
    <footer ref={dockRef} className={`dock${ownSpeaking ? " live" : ""}${whisperNames.length || sharing ? " has-chip" : ""}`}>
      {whisperNames.length > 0 && (
        <div className="whisper-chip">
          <Eye size={14} />
          <span>Whisper: {whisperNames.join(", ")}{settings.whisperKey ? "" : " (set a whisper key in Settings)"}</span>
          <button className="icon-btn" onClick={actions.clearWhisper} aria-label="Clear whisper targets"><X size={13} /></button>
        </div>
      )}
      {sharing && (
        <div className="whisper-chip share-chip">
          <ScreenShare size={14} />
          <span>
            {sharing.state === "starting" ? "Starting to share…"
              : sharing.state === "error" ? (sharing.message ?? "Sharing stopped")
              : `Sharing ${sharing.title || "your screen"} · ${watchers} watching${sharing.message ? ` · ${sharing.message}` : ""}`}
          </span>
          <button className="icon-btn" onClick={actions.shareStop} aria-label="Stop sharing" title="Stop sharing"><X size={13} /></button>
        </div>
      )}
      <button className="dock-id" onClick={() => setMenu((m) => !m)} aria-haspopup="dialog" aria-expanded={menu} title="Set your status">
        <Avatar name={name} isOwn speaking={ownSpeaking} status={settings.status} />
        <span className="dock-text">
          <strong>{name}</strong>
          <span>{state.conn === "connecting" ? state.connMessage ?? "Connecting…" : connected ? voiceHint : "Offline"}</span>
        </span>
      </button>

      <div className="dock-actions">
        <button
          className={`icon-btn${inputMuted ? " off" : ""}`} onClick={actions.toggleInputMute}
          aria-pressed={inputMuted} title={inputMuted ? "Unmute microphone" : "Mute microphone"}
        >
          <MuteIcon icon={Mic} muted={inputMuted} />
        </button>
        <button
          className={`icon-btn${outputMuted ? " off" : ""}`} onClick={actions.toggleOutputMute}
          aria-pressed={outputMuted} title={outputMuted ? "Undeafen" : "Deafen"}
        >
          <MuteIcon icon={Headphones} muted={outputMuted} />
        </button>
        <button
          className={`icon-btn${recording ? " rec" : ""}`} onClick={() => actions.setRecording(!recording)}
          disabled={!connected} aria-pressed={recording} title={recording ? "Stop recording" : "Record the conversation"}
        >
          {recording ? <Circle size={16} fill="currentColor" /> : <CircleDot size={18} />}
        </button>
        <button
          className={`icon-btn${sharing ? " sharing" : ""}`}
          onClick={() => (sharing ? actions.shareStop() : setShareOpen(true))}
          disabled={!connected} aria-pressed={!!sharing} title={sharing ? "Stop sharing your screen" : "Share your screen"}
        >
          <ScreenShare size={18} />
        </button>
        <button className="icon-btn danger" onClick={actions.disconnect} disabled={state.conn === "disconnected"} title="Disconnect">
          <PhoneOff size={20} />
        </button>
      </div>

      {shareOpen && <ShareDialog onClose={() => setShareOpen(false)} />}

      {menu && (() => {
        // Drawn at page level, like the other popovers. Inside the dock, the Glass style's blur makes the
        // dock its own stacking context, which put the menu under the click-catcher and let channel names
        // show through unblurred.
        const r = dockRef.current?.getBoundingClientRect();
        const pos = r
          ? { position: "fixed" as const, left: r.left, width: r.width, right: "auto", bottom: window.innerHeight - r.top + 8, zIndex: 31 }
          : undefined;
        return (
          <Portal>
            <div className="menu-scrim" onMouseDown={() => setMenu(false)} />
            <div className="status-menu" role="dialog" aria-label="Status" style={pos}>
              {STATUSES.map((st) => (
                <button key={st.id} className={settings.status === st.id ? "active" : ""} onClick={() => actions.updateSettings({ status: st.id })}>
                  <i className={`presence-dot ${st.id}`} />
                  <span><strong>{st.label}</strong><small>{st.hint}</small></span>
                  {settings.status === st.id && <Check size={15} />}
                </button>
              ))}
              {settings.status === "away" && (
                <input
                  value={settings.awayText} maxLength={60} placeholder="Away message (optional)"
                  onChange={(e) => actions.updateSettings({ awayText: e.target.value })}
                />
              )}
              <p className="hint">{settings.status === "away" ? <Moon size={12} /> : <Shield size={12} />} Others see your status in the channel list.</p>
            </div>
          </Portal>
        );
      })()}
    </footer>
  );
}
