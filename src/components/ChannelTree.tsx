import { useEffect, useMemo, useState } from "react";
import { Check, ChevronDown, ChevronRight, Lock, MicOff, MonitorPlay, Moon, Radio, Search, VolumeX, X } from "lucide-react";
import { useApp } from "../store";
import type { ChannelInfo, ClientInfo } from "../types";
import { buildTree, channelLabel, filterTree, iconFor, parseSpacer, statusOf } from "../util";
import { Avatar } from "./Avatar";
import type { ChannelNode } from "../util";
import { Modal } from "./Modal";
import { ProfilePopover } from "./ProfilePopover";
import { useMenus, useUi } from "../ui";
import { useFriends } from "../friends";

function Equalizer() {
  return (
    <span className="eq" aria-label="Speaking">
      <i /><i /><i /><i />
    </span>
  );
}

const DRAG_TYPE = "text/quorum-client";

function parseDragIds(e: React.DragEvent): number[] {
  return e.dataTransfer.getData(DRAG_TYPE).split(",").map(Number).filter((n) => !Number.isNaN(n));
}

// Dropping onto a person is handled by their channel's drop zone (ChannelBranch), not here.
function UserRow({ client, isOwn, speaking, onMenu }: {
  client: ClientInfo; isOwn: boolean; speaking: boolean;
  onMenu: (c: ClientInfo, rect: DOMRect) => void;
}) {
  const status = statusOf(client.away);
  const { userMenu, selectionMenu } = useMenus();
  const { showMenu, selection, toggleSelect, clearSelection } = useUi();
  const selected = selection.includes(client.id);
  const { isFriend } = useFriends();
  const { share, actions } = useApp();
  const sharing = !isOwn ? share.available.find((a) => a.clientId === client.id) : undefined;
  return (
    <button
      onContextMenu={(e) => showMenu(e, selected && selection.length > 1 ? selectionMenu(selection) : userMenu(client))}
      className={`user${speaking ? " speaking" : ""}${isOwn ? " own" : ""}${selected ? " selected" : ""}`}
      aria-pressed={selected}
      draggable
      onDragStart={(e) => {
        // Dragging a selected person drags everyone selected; anyone else drags alone.
        const ids = selected ? selection : [client.id];
        e.dataTransfer.setData(DRAG_TYPE, ids.join(","));
        e.dataTransfer.effectAllowed = "move";
        const ghost = document.createElement("div");
        ghost.className = "drag-ghost";
        ghost.textContent = ids.length > 1 ? `${ids.length} users` : client.name;
        document.body.appendChild(ghost);
        e.dataTransfer.setDragImage(ghost, 14, 14);
        window.setTimeout(() => ghost.remove(), 0);
      }}
      onClick={(e) => {
        // Ctrl (or Cmd) + click builds a selection; a plain click opens the profile.
        if (e.ctrlKey || e.metaKey) { toggleSelect(client.id); return; }
        clearSelection();
        onMenu(client, e.currentTarget.getBoundingClientRect());
      }}
      title={client.away ? `${status === "busy" ? "Busy" : "Away"}${status === "away" ? `: ${client.away}` : ""}` : client.name}
    >
      <Avatar name={client.name} uid={client.uid} isOwn={isOwn} speaking={speaking} status={status} />
      <span className="user-name">{client.name}{isOwn && <em> (you)</em>}{client.uid && isFriend(client.uid) && <span className="q-friend-star" title="Friend">★</span>}</span>
      <span className="user-flags">
        {speaking && <Equalizer />}
        {sharing && (
          <span
            role="button" tabIndex={0} className={`flag-share${sharing.watching ? " on" : ""}`}
            title={sharing.watching ? `Watching ${client.name}'s screen` : `Watch ${client.name}'s screen: ${sharing.title}`}
            aria-label={`Watch ${client.name}'s screen`}
            onClick={(e) => { e.stopPropagation(); if (!sharing.watching) actions.watchShare(client.id); }}
            onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); e.stopPropagation(); if (!sharing.watching) actions.watchShare(client.id); } }}
          >
            <MonitorPlay size={15} />
          </span>
        )}
        {client.recording && <Radio size={14} className="flag-rec" aria-label="Recording" />}
        {status === "away" && <Moon size={14} aria-label="Away" />}
        {client.inputMuted && <MicOff size={14} aria-label="Microphone muted" />}
        {client.outputMuted && <VolumeX size={14} aria-label="Speakers muted" />}
        {selected && <Check size={14} className="flag-selected" aria-label="Selected" />}
      </span>
    </button>
  );
}

function ChannelBranch({ node, depth, onJoin, onMenu, collapsed, toggle, forceOpen, onDropClient }: {
  node: ChannelNode; depth: number; forceOpen: boolean;
  onDropClient: (ids: number[], c: ChannelInfo) => void;
  onJoin: (c: ChannelInfo) => void;
  onMenu: (c: ClientInfo, rect: DOMRect) => void;
  collapsed: Set<number>; toggle: (id: number) => void;
}) {
  const { state } = useApp();
  const snap = state.snap!;
  const { channel } = node;
  const isCurrent = snap.ownChannel === channel.id;
  const hasKids = node.children.length > 0;
  const total = node.clients.length;
  // A spacer-named channel is a plain divider only while nobody is in it. With people inside (or when
  // you are in it) it is a real room, so it is shown as one, minus the bracket code.
  const spacerInfo = depth === 0 ? parseSpacer(channel.name) : null;
  const spacer = spacerInfo && total === 0 && !isCurrent ? spacerInfo : null;
  const label = spacerInfo && !spacer ? spacerInfo.text || channel.name : channel.name;
  const isCollapsed = !spacer && !forceOpen && collapsed.has(channel.id);
  const [over, setOver] = useState(false);
  const { channelMenu } = useMenus();
  const { showMenu } = useUi();
  // The drop zone is the channel row plus its member list (not sub-channels, they have their own).
  // Moving between elements inside the zone fires dragleave too, so only clear when the pointer really left it.
  const dropProps = {
    onDragOver: (e: React.DragEvent) => {
      if (!e.dataTransfer.types.includes(DRAG_TYPE)) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "move";
      if (!over) setOver(true);
    },
    onDragLeave: (e: React.DragEvent) => {
      if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setOver(false);
    },
    onDrop: (e: React.DragEvent) => {
      setOver(false);
      if (!e.dataTransfer.types.includes(DRAG_TYPE)) return;
      e.preventDefault();
      const ids = parseDragIds(e);
      if (ids.length) onDropClient(ids, channel);
    },
  };
  // A cancelled drag (Esc, dropped outside the tree) never sends dragleave to us; clear the outline then too.
  useEffect(() => {
    if (!over) return;
    const clear = () => setOver(false);
    window.addEventListener("dragend", clear);
    window.addEventListener("drop", clear);
    return () => { window.removeEventListener("dragend", clear); window.removeEventListener("drop", clear); };
  }, [over]);
  const Icon = iconFor(label);
  const anySpeaking = node.clients.some((c) => state.talking.has(c.id));

  return (
    <li>
      <div className={`ch-drop${over ? " drop-target" : ""}`} {...dropProps}>
      {spacer ? (
        <div
          className={`spacer-row ${spacer.align}`}
          onContextMenu={(e) => showMenu(e, channelMenu(channel, { spacer: true }))}
          onDoubleClick={() => onJoin(channel)}
          title={spacer.text && !spacer.repeat ? "Double-click to join" : undefined}
        >
          <span className="spacer-text">
            {spacer.repeat && spacer.text ? spacer.text.repeat(Math.ceil(300 / spacer.text.length)) : spacer.text}
          </span>
        </div>
      ) : (
      <div
        className={`channel${isCurrent ? " current" : ""}`}
        style={{ paddingLeft: 8 + depth * 14 }}
        onDoubleClick={() => onJoin(channel)}
        onContextMenu={(e) => showMenu(e, channelMenu(channel))}
      >
        <button
          className="twisty" onClick={() => toggle(channel.id)}
          aria-label={isCollapsed ? "Expand" : "Collapse"} disabled={!hasKids && total === 0}
        >
          {hasKids || total ? (isCollapsed ? <ChevronRight size={14} /> : <ChevronDown size={14} />) : <span style={{ width: 14 }} />}
        </button>
        <button className="channel-name" onClick={() => onJoin(channel)} title="Join this channel">
          <span className="channel-tile"><Icon size={14} /></span>
          <span>{label}</span>
          {channel.hasPassword && <Lock size={12} aria-label="Password protected" />}
        </button>
        {total > 0 && <span className={`count${anySpeaking ? " live" : ""}`}>{total}</span>}
      </div>
      )}
      {!isCollapsed && node.clients.length > 0 && (
        <ul className="users" style={{ paddingLeft: 30 + depth * 14, ["--d" as string]: depth }}>
          {node.clients.map((c) => (
            <li key={c.id}>
              <UserRow client={c} isOwn={c.id === snap.ownId} speaking={state.talking.has(c.id)} onMenu={onMenu} />
            </li>
          ))}
        </ul>
      )}
      </div>
      {!isCollapsed && (
        <>
          {hasKids && (
            <ul>
              {node.children.map((n) => (
                <ChannelBranch key={n.channel.id} node={n} depth={depth + 1} onJoin={onJoin} onMenu={onMenu} collapsed={collapsed} toggle={toggle} forceOpen={forceOpen} onDropClient={onDropClient} />
              ))}
            </ul>
          )}
        </>
      )}
    </li>
  );
}

export function ChannelTree() {
  const { state, actions } = useApp();
  const snap = state.snap;
  const [collapsed, setCollapsed] = useState<Set<number>>(new Set());
  const [menu, setMenu] = useState<{ client: ClientInfo; rect: DOMRect } | null>(null);
  const [pwFor, setPwFor] = useState<ChannelInfo | null>(null);
  const [pw, setPw] = useState("");
  const [query, setQuery] = useState("");
  const { rootMenu, moveTo } = useMenus();
  const { showMenu, selection, clearSelection } = useUi();

  useEffect(() => {
    if (!selection.length) return;
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") clearSelection(); };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selection.length, clearSelection]);

  const tree = useMemo(() => {
    if (!snap) return [];
    const full = buildTree(snap.channels, snap.clients);
    return query.trim() ? filterTree(full, query.trim().toLowerCase()) : full;
  }, [snap, query]);

  if (!snap) {
    return (
      <div className="tree-empty">
        {state.conn === "connecting" ? (
          <>
            <div className="spinner" />
            <p>{state.connMessage ?? "Connecting…"}</p>
          </>
        ) : (
          <>
            <p className="tree-empty-title">Not connected</p>
            <p>Pick a server on the left, or add one with the plus button.</p>
          </>
        )}
      </div>
    );
  }

  const join = (c: ChannelInfo) => {
    if (c.id === snap.ownChannel) return;
    if (c.hasPassword) { setPw(""); setPwFor(c); } else actions.joinChannel(c.id);
  };
  const toggle = (id: number) =>
    setCollapsed((s) => { const n = new Set(s); if (n.has(id)) n.delete(id); else n.add(id); return n; });

  return (
    <>
      {selection.length > 0 && (
        <div className="select-bar" role="status">
          <strong>{selection.length} selected</strong>
          <span>Drag onto a channel, or right-click</span>
          <button className="icon-btn" aria-label="Clear selection" onClick={clearSelection}><X size={14} /></button>
        </div>
      )}
      <div className="tree-search">
        <Search size={14} />
        <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Find a channel or person" aria-label="Search channels and people" />
        {query && <button className="icon-btn" aria-label="Clear search" onClick={() => setQuery("")}><X size={14} /></button>}
      </div>
      {tree.length === 0 && <p className="tree-none">Nothing matches “{query}”.</p>}
      <ul
        className="tree" role="tree"
        onContextMenu={(e) => showMenu(e, rootMenu([
          { kind: "sep" },
          { label: "Expand all", onClick: () => setCollapsed(new Set()) },
          { label: "Collapse all", onClick: () => setCollapsed(new Set(snap.channels.map((c) => c.id))) },
        ]))}
      >
        {tree.map((n) => (
          <ChannelBranch
            key={n.channel.id} node={n} depth={0} onJoin={join} onMenu={(client, rect) => setMenu({ client, rect })}
            collapsed={collapsed} toggle={toggle} forceOpen={query.trim() !== ""}
            onDropClient={(ids, c) => { moveTo(ids, c); clearSelection(); }}
          />
        ))}
      </ul>
      {menu && <ProfilePopover client={menu.client} rect={menu.rect} onClose={() => setMenu(null)} />}
      {pwFor && (
        <Modal title={`Join ${channelLabel(pwFor.name)}`} onClose={() => setPwFor(null)}>
          <form
            className="form"
            onSubmit={(e) => { e.preventDefault(); actions.joinChannel(pwFor.id, pw); setPwFor(null); }}
          >
            <label>
              Channel password
              <input type="password" autoFocus value={pw} onChange={(e) => setPw(e.target.value)} />
            </label>
            <div className="form-actions">
              <button type="button" className="btn ghost" onClick={() => setPwFor(null)}>Cancel</button>
              <button type="submit" className="btn primary">Join channel</button>
            </div>
          </form>
        </Modal>
      )}
    </>
  );
}
