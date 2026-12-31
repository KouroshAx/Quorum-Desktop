import { useState } from "react";
import { Plus, Settings as Cog, Users } from "lucide-react";
import { useApp } from "../store";
import type { Bookmark } from "../types";
import { hueOf, initials } from "../util";
import { ConnectDialog } from "./ConnectDialog";
import { FriendsModal } from "./FriendsPanel";
import { SettingsDialog } from "./SettingsDialog";

export function Rail() {
  const { state, bookmarks, actions } = useApp();
  const [editing, setEditing] = useState<Bookmark | "new" | null>(null);
  const [friendsOpen, setFriendsOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);

  return (
    <aside className="rail" aria-label="Servers">
      <div className="rail-list">
        {bookmarks.map((b) => {
          const active = state.activeBookmark === b.id && state.conn !== "disconnected";
          return (
            <button
              key={b.id}
              className={`server${active ? " active" : ""}`}
              style={{ ["--hue" as string]: hueOf(b.label) }}
              title={`${b.label} — ${b.address}`}
              onClick={() => (active ? actions.disconnect() : actions.connectBookmark(b))}
              onContextMenu={(e) => { e.preventDefault(); setEditing(b); }}
            >
              {b.icon ? <img src={b.icon} alt={b.label} draggable={false} /> : initials(b.label)}
            </button>
          );
        })}
        <button className="server add" title="Add a server" aria-label="Add a server" onClick={() => setEditing("new")}>
          <Plus size={20} />
        </button>
      </div>
      <div className="rail-foot">
        <button className="icon-btn" title="Friends" aria-label="Friends" onClick={() => setFriendsOpen(true)}>
          <Users size={20} />
        </button>
        <button className="icon-btn" title="Settings" aria-label="Settings" onClick={() => setSettingsOpen(true)}>
          <Cog size={20} className="q-settings-icon" />
        </button>
      </div>
      {editing && <ConnectDialog bookmark={editing === "new" ? null : editing} onClose={() => setEditing(null)} />}
      {friendsOpen && <FriendsModal onClose={() => setFriendsOpen(false)} />}
      {settingsOpen && <SettingsDialog onClose={() => setSettingsOpen(false)} />}
    </aside>
  );
}
