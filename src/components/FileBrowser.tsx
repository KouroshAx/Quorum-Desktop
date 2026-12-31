// Channel file browser dialog. Opened from the channel context menu.
// Uses the same dialog styling/animation as other dialogs (q-pop-in from Batch 1).
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { getApi } from "../api";
import { useApp } from "../store";
import type { FileEntry } from "../types";
import { channelLabel } from "../util";

function join(base: string, name: string) {
  return base === "/" ? `/${name}` : `${base.replace(/\/$/, "")}/${name}`;
}
function parentOf(p: string) {
  if (p === "/" || !p.includes("/")) return "/";
  const cut = p.replace(/\/$/, "").lastIndexOf("/");
  return cut <= 0 ? "/" : p.slice(0, cut);
}

export function FileBrowserDialog({ channelId, channelName, onClose }: { channelId: number; channelName: string; onClose: () => void }) {
  const { actions } = useApp();
  const [path, setPath] = useState("/");
  const [entries, setEntries] = useState<FileEntry[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = async (dir: string) => {
    setBusy(true); setError(null);
    try {
      const api = await getApi();
      const list = await api.listFiles(channelId, dir);
      setEntries([...list].sort((a, b) => Number(b.isDir) - Number(a.isDir) || a.name.localeCompare(b.name)));
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };
  useEffect(() => { void load(path); }, [path]); // eslint-disable-line react-hooks/exhaustive-deps

  const download = async (e: FileEntry) => {
    try {
      const api = await getApi();
      const saved = await api.downloadFile(channelId, join(path, e.name));
      actions.toast(`Saved ${e.name} → ${saved}`, "info");
    } catch (err) { actions.toast(String(err)); }
  };
  const remove = async (e: FileEntry) => {
    if (!window.confirm(`Delete ${e.name}?`)) return;
    try {
      const api = await getApi();
      await api.deleteFile(channelId, join(path, e.name));
      void load(path);
    } catch (err) { actions.toast(String(err)); }
  };
  const upload = async (file: File) => {
    if (file.size > 64 * 1024 * 1024) { actions.toast("File is larger than 64 MB"); return; }
    const buf = new Uint8Array(await file.arrayBuffer());
    let bin = "";
    for (let i = 0; i < buf.length; i += 0x8000) bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
    try {
      const api = await getApi();
      await api.uploadFile(channelId, path, file.name, btoa(bin), true);
      void load(path);
    } catch (err) { actions.toast(String(err)); }
  };

  return createPortal(
    <div className="q-files-backdrop" onMouseDown={onClose}>
      <div className="q-files" onMouseDown={(e) => e.stopPropagation()}>
        <div className="q-files-head">
          <strong>Files — {channelLabel(channelName)}</strong>
          <button className="q-files-x" onClick={onClose}>✕</button>
        </div>
        <div className="q-files-crumb">
          <button disabled={path === "/"} onClick={() => setPath(parentOf(path))}>↑ Up</button>
          <span>{path}</span>
        </div>
        <div className="q-files-list">
          {busy && <div className="q-files-empty">Loading…</div>}
          {!busy && error && <div className="q-files-empty">{error}</div>}
          {!busy && !error && entries.length === 0 && <div className="q-files-empty">Empty folder</div>}
          {!busy && !error && entries.map((e) => (
            <div key={e.name} className="q-files-row">
              <span className="q-files-name">{e.isDir ? "📁" : "📄"} {e.name}</span>
              <span className="q-files-size">{e.isDir ? "" : `${Math.max(1, Math.round(e.size / 1024))} KB`}</span>
              {e.isDir
                ? <button onClick={() => setPath(join(path, e.name))}>Open</button>
                : <button onClick={() => void download(e)}>Save</button>}
              <button className="q-files-del" onClick={() => void remove(e)}>Delete</button>
            </div>
          ))}
        </div>
        <label className="q-files-upload">
          Upload file
          <input type="file" hidden onChange={(e) => { const f = e.target.files?.[0]; if (f) void upload(f); e.target.value = ""; }} />
        </label>
      </div>
    </div>,
    document.body,
  );
}
