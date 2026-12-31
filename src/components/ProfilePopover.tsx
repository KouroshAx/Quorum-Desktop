import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Camera, Info, MessageSquare, Trash2, VolumeX, Zap } from "lucide-react";
import { useApp } from "../store";
import type { ClientInfo } from "../types";
import { statusOf } from "../util";
import { useUi } from "../ui";
import { Avatar } from "./Avatar";
import { Portal } from "./Portal";
import { fileToAvatar } from "../util";

function formatDuration(totalSecs: number): string {
  const s = Math.max(0, Math.floor(totalSecs));
  const d = Math.floor(s / 86400);
  const h = Math.floor((s % 86400) / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (d > 0) return `${d} d ${h} h`;
  if (h > 0) return `${h} h ${m} min`;
  if (m > 0) return `${m} min`;
  return `${s} s`;
}

function pingClass(ms: number): string {
  return ms < 80 ? "good" : ms < 170 ? "ok" : "bad";
}

/** The little window that opens when you click a person: picture, roles, ping and time on the server. */
export function ProfilePopover({ client, rect, onClose }: { client: ClientInfo; rect: DOMRect; onClose: () => void }) {
  const { state, icons, userVolume, avatarOf, actions } = useApp();
  const { showDialog } = useUi();
  const snap = state.snap;
  // Always read the live record, so ping and roles update while the window is open.
  const live = snap?.clients.find((c) => c.id === client.id) ?? client;
  const isOwn = !!snap && live.id === snap.ownId;
  const key = live.uid ?? live.name;
  const hasPicture = avatarOf(live.name, isOwn, live.uid) !== null;
  const volume = userVolume(live.name);
  const status = statusOf(live.away);

  const roles = (snap?.serverGroups ?? []).filter((g) => live.serverGroups.includes(g.id));
  const iconIds = roles.map((r) => r.icon).filter((i) => i > 1000);

  // Ask the server for connection info now and every few seconds, and for the role icons once.
  useEffect(() => {
    actions.requestClientInfo(live.id);
    const t = window.setInterval(() => actions.requestClientInfo(live.id), 8000);
    return () => window.clearInterval(t);
  }, [live.id, actions]);
  const iconKey = iconIds.join(",");
  useEffect(() => {
    if (iconIds.length) actions.requestIcons(iconIds);
  }, [iconKey]); // eslint-disable-line react-hooks/exhaustive-deps

  // The server reports "connected for N seconds" at one moment; keep counting from there.
  const stamp = useRef<{ secs: number; at: number } | null>(null);
  const [, tick] = useState(0);
  if (live.connectedSecs !== null && (!stamp.current || stamp.current.secs !== live.connectedSecs)) {
    stamp.current = { secs: live.connectedSecs, at: Date.now() };
  }
  useEffect(() => {
    const t = window.setInterval(() => tick((n) => n + 1), 1000);
    return () => window.clearInterval(t);
  }, []);
  const inServer = stamp.current ? stamp.current.secs + (Date.now() - stamp.current.at) / 1000 : null;

  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: rect.right + 8, top: rect.top });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const left = rect.right + 8 + r.width > window.innerWidth - 8 ? Math.max(8, rect.left - r.width - 8) : rect.right + 8;
    setPos({ left, top: Math.max(8, Math.min(rect.top, window.innerHeight - r.height - 8)) });
  }, [rect, roles.length]);

  const pick = async (file: File | undefined) => {
    if (!file) return;
    try { actions.setAvatar(isOwn ? "" : key, await fileToAvatar(file, 128)); } catch (e) { actions.toast(String(e)); }
  };
  const setOwn = async (file: File | undefined) => {
    if (!file) return;
    try { actions.updateSettings({ avatar: await fileToAvatar(file, 256) }); } catch (e) { actions.toast(String(e)); }
  };

  return (
    <Portal>
      <div className="menu-scrim" onMouseDown={onClose} />
      <div ref={ref} className="profile" style={pos} role="dialog" aria-label={`Profile of ${live.name}`}>
        <div className="profile-top">
          <label className="profile-pic" title={hasPicture ? "Change picture" : "Choose a picture from your files"}>
            <Avatar name={live.name} uid={live.uid} isOwn={isOwn} status={status} />
            <span className="profile-pic-edit"><Camera size={16} /></span>
            <input type="file" accept="image/*" hidden
              onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ""; void (isOwn ? setOwn(f) : pick(f)); }} />
          </label>
          <div className="profile-id">
            <strong>{live.name}{isOwn && <em> (you)</em>}</strong>
            <span>{status === "online" ? "Online" : status === "busy" ? "Busy" : `Away${live.away ? `: ${live.away}` : ""}`}</span>
          </div>
        </div>
        {hasPicture && (
          <button className="profile-remove" onClick={() => (isOwn ? actions.updateSettings({ avatar: "" }) : actions.setAvatar(key, null))}>
            <Trash2 size={13} /> Remove picture
          </button>
        )}

        <dl className="profile-stats">
          <div>
            <dt>Ping</dt>
            <dd>{live.pingMs !== null ? <span className={`ping ${pingClass(live.pingMs)}`}>{live.pingMs} ms</span> : <span className="muted">checking…</span>}</dd>
          </div>
          <div>
            <dt>In server for</dt>
            <dd>{inServer !== null ? formatDuration(inServer) : <span className="muted">checking…</span>}</dd>
          </div>
        </dl>

        <div className="profile-roles">
          <h4>Roles</h4>
          {roles.length === 0 ? (
            <p className="muted">No roles</p>
          ) : (
            <ul>
              {roles.map((r) => {
                const url = icons[r.icon];
                return (
                  <li key={r.id} className="role">
                    {r.icon > 1000 && url ? <img src={url} alt="" width={16} height={16} /> : <i className="role-dot" />}
                    {r.name}
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        {!isOwn && (
          <label className="slider-row profile-volume">
            <span>Volume for you <output>{Math.round(volume * 100)}%</output></span>
            <input type="range" min={0} max={2} step={0.05} value={volume}
              onChange={(e) => actions.setUserVolume(live.id, live.name, Number(e.target.value))} />
          </label>
        )}

        <div className="profile-actions">
          {!isOwn && <button onClick={() => { actions.openPm(live.id, live.name); onClose(); }}><MessageSquare size={15} /> Message</button>}
          {!isOwn && (
            <button onClick={() => { onClose(); showDialog({ kind: "prompt", title: `Poke ${live.name}`, label: "Message", placeholder: "Hey!", submit: "Poke", onSubmit: (v) => actions.poke(live.id, v) }); }}>
              <Zap size={15} /> Poke
            </button>
          )}
          {!isOwn && (
            <button onClick={() => actions.setUserVolume(live.id, live.name, volume === 0 ? 1 : 0)}><VolumeX size={15} /> {volume === 0 ? "Unmute" : "Mute"}</button>
          )}
          <button onClick={() => { onClose(); showDialog({ kind: "clientInfo", clientId: live.id }); }}><Info size={15} /> All details</button>
        </div>
      </div>
    </Portal>
  );
}
