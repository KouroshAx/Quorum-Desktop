import { useCallback, useEffect, useState } from "react";
import { Check, Copy, Trash2, TrendingUp } from "lucide-react";
import { useApp } from "../store";
import type { IdentityEntry } from "../types";

export function IdentityManager() {
  const { settings, actions } = useApp();
  const [list, setList] = useState<IdentityEntry[]>([]);
  const [newName, setNewName] = useState("");
  const [importName, setImportName] = useState("");
  const [importData, setImportData] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [target, setTarget] = useState(24);

  const refresh = useCallback(async () => {
    try {
      const api = await actions.api();
      setList(await api.listIdentities());
    } catch (e) { actions.toast(String(e)); }
  }, [actions]);
  useEffect(() => { void refresh(); }, [refresh]);

  const run = async (label: string, fn: () => Promise<unknown>) => {
    setBusy(label);
    try { await fn(); await refresh(); } catch (e) { actions.toast(String(e)); }
    setBusy(null);
  };

  return (
    <div className="form">
      <p className="hint">
        An identity is the key a server uses to recognise you (your groups and permissions belong to it). Keep a separate one per
        community if you want to stay unlinked. Some servers require a minimum security level.
      </p>
      <ul className="id-list">
        {list.map((i) => (
          <li key={i.name} className={settings.identity === i.name ? "active" : ""}>
            <button className="id-main" onClick={() => actions.updateSettings({ identity: i.name })} title="Use this identity">
              <span className="id-check">{settings.identity === i.name ? <Check size={15} /> : null}</span>
              <strong>{i.name}</strong>
              <small>security level {i.level}</small>
            </button>
            <button className="icon-btn" title="Copy export to clipboard" onClick={() => run("export", async () => {
              const api = await actions.api();
              await navigator.clipboard.writeText(await api.exportIdentity(i.name));
              actions.toast(`Identity “${i.name}” copied. Keep it private.`, "info");
            })}><Copy size={16} /></button>
            <button className="icon-btn" title={`Raise security level to ${target}`} disabled={busy !== null || i.level >= target} onClick={() => run(`up-${i.name}`, async () => {
              const api = await actions.api();
              const level = await api.upgradeIdentity(i.name, target);
              actions.toast(`“${i.name}” is now at level ${level}`, "info");
            })}><TrendingUp size={16} /></button>
            <button className="icon-btn danger" title="Delete" disabled={list.length <= 1 || busy !== null} onClick={() => {
              if (!window.confirm(`Delete identity “${i.name}”? This cannot be undone unless you exported it.`)) return;
              void run("delete", async () => {
                const api = await actions.api();
                await api.deleteIdentity(i.name);
                if (settings.identity === i.name) actions.updateSettings({ identity: "default" });
              });
            }}><Trash2 size={16} /></button>
          </li>
        ))}
      </ul>
      {busy?.startsWith("up-") && <p className="hint">Raising the security level can take a minute. You can keep using the app meanwhile.</p>}
      <label className="slider-row">
        <span>Target security level <output>{target}</output></span>
        <input type="range" min={8} max={32} value={target} onChange={(e) => setTarget(Number(e.target.value))} />
      </label>

      <div className="id-new">
        <input placeholder="New identity name" value={newName} onChange={(e) => setNewName(e.target.value)} />
        <button className="btn ghost" disabled={!newName.trim() || busy !== null} onClick={() => run("create", async () => {
          const api = await actions.api();
          await api.createIdentity(newName.trim());
          setNewName("");
        })}>Create</button>
      </div>
      <details className="id-import">
        <summary>Import an identity</summary>
        <p className="hint">Paste an export from this app, or the identity key string from the official TeamSpeak client.</p>
        <input placeholder="Name for the imported identity" value={importName} onChange={(e) => setImportName(e.target.value)} />
        <textarea className="textarea" rows={3} placeholder="Paste identity data" value={importData} onChange={(e) => setImportData(e.target.value)} />
        <button className="btn ghost" disabled={!importName.trim() || !importData.trim() || busy !== null} onClick={() => run("import", async () => {
          const api = await actions.api();
          await api.importIdentity(importName.trim(), importData);
          setImportName(""); setImportData("");
        })}>Import</button>
      </details>
    </div>
  );
}
