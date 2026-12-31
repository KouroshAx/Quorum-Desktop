// Sidebar friends list + full Friends management section (works offline/disconnected so anyone can be unfriended).
import { useEffect, useMemo, useRef, useState } from "react";
import { MessageSquare, PhoneForwarded, Search, UserMinus, Users, X } from "lucide-react";
import { useApp } from "../store";
import { useFriends } from "../friends";
import { notifyUser } from "../notify";
import { channelLabel } from "../util";
import { Avatar } from "./Avatar";
import { Modal } from "./Modal";

export function FriendsPanel() {
  const { state, actions } = useApp();
  const { friends, removeFriend } = useFriends();
  const [manageOpen, setManageOpen] = useState(false);
  const prevOnline = useRef<Set<string> | null>(null);

  const byUid = useMemo(() => new Map((state.snap?.clients ?? []).map((c) => [c.uid, c])), [state.snap]);

  // Tell the person when a friend shows up while the window is in the background.
  // The first snapshot after connecting only sets the baseline, so joining a busy server stays quiet.
  useEffect(() => {
    if (!state.snap) { prevOnline.current = null; return; }
    const now = new Set(friends.filter((f) => byUid.has(f.uid)).map((f) => f.uid));
    const prev = prevOnline.current;
    prevOnline.current = now;
    if (!prev) return;
    for (const f of friends) {
      if (now.has(f.uid) && !prev.has(f.uid)) void notifyUser(byUid.get(f.uid)?.name ?? f.name, "came online");
    }
  }); // eslint-disable-line react-hooks/exhaustive-deps

  if (friends.length === 0) return null;
  const online = friends.filter((f) => byUid.has(f.uid)).sort((a, b) => a.name.localeCompare(b.name));
  const offline = friends.filter((f) => !byUid.has(f.uid)).sort((a, b) => a.name.localeCompare(b.name));

  return (
    <div className="q-friends">
      <div className="q-friends-head">
        <span className="q-friends-title">Friends ({online.length}/{friends.length})</span>
        <button className="q-friends-manage" title="Manage friends" aria-label="Manage friends" onClick={() => setManageOpen(true)}>
          <Users size={13} />
        </button>
      </div>
      <div className="q-friends-list">
        {[...online, ...offline].map((f) => {
          const c = byUid.get(f.uid);
          const displayName = c?.name ?? f.name;
          return (
            <div key={f.uid} className={`q-friends-row ${c ? "on" : ""}`}>
              <span className="q-friends-dot" />
              <span className="q-friends-name" title={displayName}>{displayName}</span>
              {c && (
                <>
                  <button title="Join their channel" onClick={() => actions.joinChannel(c.channel)}>Join</button>
                  <button title="Message" onClick={() => actions.openPm(c.id, c.name)}>PM</button>
                </>
              )}
              <button
                className="q-friends-rm"
                title={`Unfriend ${displayName}`}
                aria-label={`Unfriend ${displayName}`}
                onClick={() => removeFriend(f.uid)}
              >
                <X size={13} />
              </button>
            </div>
          );
        })}
      </div>
      {manageOpen && <FriendsModal onClose={() => setManageOpen(false)} />}
    </div>
  );
}

export function FriendsSection({ onAction }: { onAction?: () => void }) {
  const { state, actions } = useApp();
  const { friends, removeFriend } = useFriends();
  const [filter, setFilter] = useState<"all" | "online">("all");
  const [query, setQuery] = useState("");
  const [confirmUid, setConfirmUid] = useState<string | null>(null);

  const byUid = useMemo(() => new Map((state.snap?.clients ?? []).map((c) => [c.uid, c])), [state.snap]);
  const chanById = useMemo(() => new Map((state.snap?.channels ?? []).map((ch) => [ch.id, ch.name])), [state.snap]);

  const sorted = useMemo(() => {
    const q = query.trim().toLowerCase();
    return [...friends]
      .filter((f) => {
        const c = byUid.get(f.uid);
        if (filter === "online" && !c) return false;
        if (!q) return true;
        return (c?.name ?? f.name).toLowerCase().includes(q) || f.name.toLowerCase().includes(q);
      })
      .sort((a, b) => {
        const ao = byUid.has(a.uid) ? 0 : 1;
        const bo = byUid.has(b.uid) ? 0 : 1;
        if (ao !== bo) return ao - bo;
        return (byUid.get(a.uid)?.name ?? a.name).localeCompare(byUid.get(b.uid)?.name ?? b.name);
      });
  }, [friends, byUid, filter, query]);

  const onlineCount = useMemo(() => friends.filter((f) => byUid.has(f.uid)).length, [friends, byUid]);

  return (
    <div className="friends-mgr">
      <div className="friends-bar">
        <div className="friends-tabs" role="tablist">
          <button type="button" role="tab" aria-selected={filter === "all"} className={filter === "all" ? "active" : ""} onClick={() => setFilter("all")}>
            All ({friends.length})
          </button>
          <button type="button" role="tab" aria-selected={filter === "online"} className={filter === "online" ? "active" : ""} onClick={() => setFilter("online")}>
            Online ({onlineCount})
          </button>
        </div>
        <div className="friends-search">
          <Search size={14} />
          <input value={query} placeholder="Search friends…" onChange={(e) => setQuery(e.target.value)} />
          {query && <button type="button" className="icon-btn" aria-label="Clear search" onClick={() => setQuery("")}><X size={13} /></button>}
        </div>
      </div>

      <div className="friends-mgr-list">
        {sorted.length === 0 ? (
          <div className="friends-empty">
            {friends.length === 0 ? "No friends added yet." : filter === "online" ? "No friends online on this server." : "No matching friends."}
          </div>
        ) : (
          sorted.map((f) => {
            const c = byUid.get(f.uid);
            const displayName = c?.name ?? f.name;
            const chName = c ? chanById.get(c.channel) : undefined;
            const asking = confirmUid === f.uid;
            return (
              <div key={f.uid} className={`friends-card${c ? " on" : ""}`}>
                <Avatar name={displayName} uid={f.uid} small />
                <div className="friends-card-info">
                  <strong>{displayName}</strong>
                  <span>
                    <i className={`friends-card-dot${c ? " on" : ""}`} />
                    {c ? (chName ? channelLabel(chName) : "Online") : "Offline"}
                  </span>
                </div>
                <div className="friends-card-actions">
                  {c && !asking && (
                    <>
                      <button
                        type="button" className="icon-btn" title="Join their channel" aria-label={`Join ${displayName}`}
                        onClick={() => { actions.joinChannel(c.channel); onAction?.(); }}
                      >
                        <PhoneForwarded size={16} />
                      </button>
                      <button
                        type="button" className="icon-btn" title="Send private message" aria-label={`Message ${displayName}`}
                        onClick={() => { actions.openPm(c.id, c.name); onAction?.(); }}
                      >
                        <MessageSquare size={16} />
                      </button>
                    </>
                  )}
                  {asking ? (
                    <div className="friends-confirm">
                      <button type="button" className="btn ghost" onClick={() => setConfirmUid(null)}>Cancel</button>
                      <button type="button" className="btn danger" onClick={() => { removeFriend(f.uid); setConfirmUid(null); }}>Unfriend</button>
                    </div>
                  ) : (
                    <button
                      type="button" className="icon-btn danger" title={`Unfriend ${displayName}`} aria-label={`Unfriend ${displayName}`}
                      onClick={() => setConfirmUid(f.uid)}
                    >
                      <UserMinus size={16} />
                    </button>
                  )}
                </div>
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}

export function FriendsModal({ onClose }: { onClose: () => void }) {
  return (
    <Modal title="Friends" onClose={onClose} wide>
      <FriendsSection onAction={onClose} />
    </Modal>
  );
}
