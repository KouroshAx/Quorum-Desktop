// Server history: who joined, left, switched channel, was kicked or banned, as the server reports it.
import { useEffect, useMemo, useRef, useState } from "react";
import { ArrowRightLeft, Ban, LogIn, LogOut, Server, ShieldAlert, Unplug, UserX } from "lucide-react";
import { useApp } from "../store";
import type { HistoryEntry } from "../types";
import { channelLabel } from "../util";

type Filter = "all" | "presence" | "moves" | "punish";

const FILTERS: Array<{ id: Filter; label: string }> = [
  { id: "all", label: "All" },
  { id: "presence", label: "Joins & leaves" },
  { id: "moves", label: "Channel moves" },
];

const GROUP: Record<HistoryEntry["kind"], Filter> = {
  join: "presence", leave: "presence", timeout: "presence", "server-stop": "presence",
  switch: "moves", moved: "moves",
  "kick-channel": "punish", "kick-server": "punish", ban: "punish",
};

function span(secs: number | null): string {
  if (secs === null) return "";
  if (secs === 0) return "permanently";
  const d = Math.floor(secs / 86400), h = Math.floor((secs % 86400) / 3600), m = Math.floor((secs % 3600) / 60), s = secs % 60;
  const parts = [d && `${d}d`, h && `${h}h`, m && `${m}m`, !d && !h && !m && `${s}s`].filter(Boolean);
  return `for ${parts.join(" ")}`;
}

function Icon({ kind }: { kind: HistoryEntry["kind"] }) {
  const p = { size: 14 };
  switch (kind) {
    case "join": return <LogIn {...p} />;
    case "leave": return <LogOut {...p} />;
    case "timeout": return <Unplug {...p} />;
    case "server-stop": return <Server {...p} />;
    case "switch": case "moved": return <ArrowRightLeft {...p} />;
    case "kick-channel": case "kick-server": return <UserX {...p} />;
    case "ban": return <Ban {...p} />;
    default: return <ShieldAlert {...p} />;
  }
}

function What({ e }: { e: HistoryEntry }) {
  const who = <strong>{e.own ? `${e.name} (you)` : e.name}</strong>;
  const by = e.by ? <> by <strong>{e.by}</strong></> : null;
  const from = e.from ? channelLabel(e.from) : null;
  const to = e.to ? channelLabel(e.to) : null;
  switch (e.kind) {
    case "join": return <>{who} joined the server{to ? <> in <em>{to}</em></> : null}</>;
    case "leave": return <>{who} left the server{from ? <> from <em>{from}</em></> : null}</>;
    case "timeout": return <>{who} lost connection (timed out)</>;
    case "server-stop": return <>{who} was disconnected: the server stopped</>;
    case "switch": return <>{who} switched from <em>{from ?? "?"}</em> to <em>{to ?? "?"}</em></>;
    case "moved": return <>{who} was moved from <em>{from ?? "?"}</em> to <em>{to ?? "?"}</em>{by}</>;
    case "kick-channel": return <>{who} was kicked from <em>{from ?? "the channel"}</em>{by}</>;
    case "kick-server": return <>{who} was kicked from the server{by}</>;
    case "ban": return <>{who} was banned from the server{by}{e.banSecs !== null ? <> {span(e.banSecs)}</> : null}</>;
  }
}

export function HistoryPanel() {
  const { state } = useApp();
  const [filter, setFilter] = useState<Filter>("all");
  const listRef = useRef<HTMLDivElement>(null);
  const stick = useRef(true);

  const rows = useMemo(
    () => state.serverHistory.filter((e) => filter === "all" || GROUP[e.kind] === filter),
    [state.serverHistory, filter],
  );

  // Follow new entries unless the person has scrolled up to read.
  useEffect(() => {
    const el = listRef.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [rows.length]);

  return (
    <div className="hist-panel">
      <div className="hist-filters" role="tablist">
        {FILTERS.map((f) => (
          <button key={f.id} role="tab" aria-selected={filter === f.id} className={filter === f.id ? "active" : ""} onClick={() => setFilter(f.id)}>
            {f.label}
          </button>
        ))}
      </div>
      <div
        className="hist-list" ref={listRef}
        onScroll={(e) => { const el = e.currentTarget; stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40; }}
      >
        {rows.length === 0 ? (
          <div className="chat-empty">
            {state.conn === "connected"
              ? "Nothing yet. Joins, leaves, channel switches, kicks and bans show up here as they happen."
              : "Connect to a server to see its history."}
          </div>
        ) : rows.map((e) => (
          <div key={e.id} className={`hist-row k-${GROUP[e.kind]}${e.mine ? " mine" : ""}`}>
            <time>{new Date(e.ts).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" })}</time>
            <span className={`hist-ico ${e.kind}`}><Icon kind={e.kind} /></span>
            <div className="hist-text">
              <div><What e={e} /></div>
              {e.reason && <div className="hist-reason">“{e.reason}”</div>}
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}
