import { useEffect, useState } from "react";
import { useApp } from "../store";
import type { Bookmark } from "../types";
import { Modal } from "./Modal";
import { fileToAvatar, hueOf, initials } from "../util";
import { ImagePlus, Trash2 } from "lucide-react";

export function ConnectDialog({ bookmark, onClose }: { bookmark: Bookmark | null; onClose: () => void }) {
  const { actions, settings } = useApp();
  const [label, setLabel] = useState(bookmark?.label ?? "");
  const [address, setAddress] = useState(bookmark?.address ?? "");
  const [password, setPassword] = useState(bookmark?.serverPassword ?? "");
  const [channel, setChannel] = useState(bookmark?.channel ?? "");
  const [nickname, setNickname] = useState(settings.nickname);
  const [identity, setIdentity] = useState(bookmark?.identity ?? "");
  const [icon, setIcon] = useState(bookmark?.icon ?? "");
  const [identities, setIdentities] = useState<string[]>(["default"]);
  useEffect(() => {
    actions.api().then((api) => api.listIdentities()).then((l) => setIdentities(l.map((i) => i.name))).catch(() => undefined);
  }, [actions]);

  const canSubmit = address.trim().length > 0 && nickname.trim().length > 0;

  const persist = (): Bookmark => {
    const b: Bookmark = {
      id: bookmark?.id ?? crypto.randomUUID(),
      label: label.trim() || address.trim(),
      address: address.trim(),
      serverPassword: password,
      channel: channel.trim(),
      identity: identity || undefined,
      icon: icon || undefined,
    };
    actions.saveBookmark(b);
    if (nickname !== settings.nickname) actions.updateSettings({ nickname: nickname.trim() });
    return b;
  };

  return (
    <Modal title={bookmark ? "Edit server" : "Add a server"} onClose={onClose}>
      <form
        className="form"
        onSubmit={(e) => {
          e.preventDefault();
          if (!canSubmit) return;
          const b = persist();
          actions.connect(
            { address: b.address, nickname: nickname.trim(), serverPassword: b.serverPassword, channel: b.channel, identity: b.identity },
            b.id,
          );
          onClose();
        }}
      >
        <div className="server-pic">
          <span className="server-pic-preview" style={{ ["--hue" as string]: hueOf(label || address || "server") }}>
            {icon ? <img src={icon} alt="" /> : initials(label || address || "S")}
          </span>
          <div>
            <label className="btn ghost file-btn">
              <ImagePlus size={15} /> {icon ? "Change picture" : "Choose a picture"}
              <input type="file" accept="image/*" hidden onChange={async (e) => {
                const f = e.target.files?.[0];
                e.target.value = "";
                if (!f) return;
                try { setIcon(await fileToAvatar(f, 128)); } catch (err) { actions.toast(String(err)); }
              }} />
            </label>
            {icon && <button type="button" className="btn ghost" onClick={() => setIcon("")}><Trash2 size={15} /> Remove</button>}
            <p className="hint">Shown in your server list. Only you see it.</p>
          </div>
        </div>
        <label>
          Server address
          <input autoFocus value={address} onChange={(e) => setAddress(e.target.value)} placeholder="ts.example.com or 192.168.1.20:9987" />
        </label>
        <label>
          Your nickname
          <input value={nickname} onChange={(e) => setNickname(e.target.value)} placeholder="How others see you" />
        </label>
        <div className="form-row">
          <label>
            Name in the list
            <input value={label} onChange={(e) => setLabel(e.target.value)} placeholder="Optional" />
          </label>
          <label>
            Server password
            <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} placeholder="If it has one" />
          </label>
        </div>
        <label>
          Join this channel first
          <input value={channel} onChange={(e) => setChannel(e.target.value)} placeholder="Optional, e.g. Lobby/Game night" />
        </label>
        <label>
          Identity
          <select value={identity} onChange={(e) => setIdentity(e.target.value)}>
            <option value="">Use my current one ({settings.identity})</option>
            {identities.map((n) => <option key={n} value={n}>{n}</option>)}
          </select>
        </label>
        <div className="form-actions">
          {bookmark && (
            <button type="button" className="btn danger" onClick={() => { actions.deleteBookmark(bookmark.id); onClose(); }}>
              Delete
            </button>
          )}
          <span className="spacer" />
          <button type="button" className="btn ghost" onClick={() => { if (canSubmit) persist(); onClose(); }}>
            Save only
          </button>
          <button type="submit" className="btn primary" disabled={!canSubmit}>Save and connect</button>
        </div>
      </form>
    </Modal>
  );
}
