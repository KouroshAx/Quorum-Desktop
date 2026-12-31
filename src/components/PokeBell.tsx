import { useEffect } from "react";
import { Bell, BellRing, MessageSquare, Trash2, X, Zap } from "lucide-react";
import { useApp } from "../store";
import { Avatar } from "./Avatar";
import { Portal } from "./Portal";

function ago(ts: number): string {
  const s = Math.max(0, Math.round((Date.now() - ts) / 1000));
  if (s < 10) return "just now";
  if (s < 60) return `${s} s ago`;
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  return new Date(ts).toLocaleDateString();
}

/** Bell in the top right corner. It keeps every poke you have received. */
export function PokeBell() {
  const { state, actions } = useApp();
  const unread = state.pokes.filter((p) => !p.read).length;
  const open = state.bellOpen;

  return (
    <div className="bell-wrap">
      <button className={`bell${unread ? " ringing" : ""}`} onClick={() => actions.setBell(!open)} aria-haspopup="dialog" aria-expanded={open}
        title={unread ? `${unread} new poke${unread > 1 ? "s" : ""}` : "Pokes"}>
        {unread ? <BellRing size={19} /> : <Bell size={19} />}
        {unread > 0 && <span className="bell-badge">{unread > 9 ? "9+" : unread}</span>}
      </button>
    </div>
  );
}

function BellPanel() {
  const { state, actions } = useApp();

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") actions.setBell(false); };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [actions]);

  return (
    <Portal>
      <div className="menu-scrim" onMouseDown={() => actions.setBell(false)} />
      <div className="bell-panel" role="dialog" aria-label="Pokes">
        <header>
          <strong>Pokes</strong>
          {state.pokes.length > 0 && (
            <button className="bell-clear" onClick={actions.clearPokes}><Trash2 size={14} /> Clear all</button>
          )}
        </header>
        {state.pokes.length === 0 ? (
          <p className="bell-empty"><Zap size={20} /> Nobody has poked you yet.</p>
        ) : (
          <ul>
            {state.pokes.map((p) => {
              const online = state.snap?.clients.find((c) => c.id === p.fromId && c.name === p.fromName);
              return (
                <li key={p.id} className={p.read ? "" : "new"}>
                  <Avatar name={p.fromName} uid={online?.uid} />
                  <div className="bell-body">
                    <div className="bell-line"><strong>{p.fromName}</strong><time>{ago(p.ts)}</time></div>
                    <p>{p.text || "poked you"}</p>
                  </div>
                  {online && (
                    <button className="icon-btn" title="Reply in a private message" onClick={() => { actions.openPm(online.id, online.name); actions.setBell(false); }}>
                      <MessageSquare size={16} />
                    </button>
                  )}
                  <button className="icon-btn" title="Remove" onClick={() => actions.removePoke(p.id)}><X size={15} /></button>
                </li>
              );
            })}
          </ul>
        )}
        <footer>
          <button className="bell-preview" onClick={actions.previewPoke}>Preview a notification</button>
        </footer>
      </div>
    </Portal>
  );
}

/**
 * A persistent popup notification pill at the top of the window whenever someone pokes you,
 * plus the shared Pokes panel. Stays visible until you click it or dismiss it.
 */
export function PokePill() {
  const { state, actions } = useApp();
  const pill = state.pokePill;
  const unread = state.pokes.filter((p) => !p.read).length;
  const online = pill ? state.snap?.clients.find((c) => c.id === pill.fromId && c.name === pill.fromName) : undefined;

  return (
    <>
      {pill && (
        <Portal>
          <div className="poke-pill" role="alert" key={pill.id}>
            <button className="poke-pill-main" onClick={() => actions.setBell(true)} title="Open your pokes">
              <span className="poke-bolt">
                <Zap size={16} />
                {unread > 1 && <span className="poke-count">{unread > 9 ? "9+" : unread}</span>}
              </span>
              <Avatar name={pill.fromName} uid={online?.uid} small />
              <span className="poke-text">
                <span className="poke-head"><strong>{pill.fromName}</strong> poked you</span>
                {pill.text ? <em>{pill.text}</em> : null}
              </span>
            </button>
            <button className="icon-btn" onClick={actions.dismissPill} aria-label="Dismiss"><X size={15} /></button>
          </div>
        </Portal>
      )}
      {state.bellOpen && <BellPanel />}
    </>
  );
}
