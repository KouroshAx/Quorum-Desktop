// Ctrl+K command palette: jump to channels, people, saved servers and quick actions.
// Self-contained: it listens for its own hotkey and renders through Portal, because overlays must not
// live inside a parent with backdrop-filter (Glass style would trap them).

import { useEffect, useMemo, useRef, useState } from "react";
import { useApp } from "../store";
import { useMenus } from "../ui";
import { isDecorativeSpacer, parseSpacer } from "../util";
import { Portal } from "./Portal";

interface Item {
  key: string;
  label: string;
  hint?: string;
  run: () => void;
}

export function CommandPalette() {
  const { state, bookmarks, inputMuted, outputMuted, actions } = useApp();
  const { moveTo } = useMenus();
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState("");
  const [sel, setSel] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const items = useMemo<Item[]>(() => {
    const out: Item[] = [];
    const snap = state.snap;
    if (snap) {
      for (const ch of snap.channels) {
        if (isDecorativeSpacer(ch)) continue;
        // A room whose name carries a [spacer] code is shown without it, as in the channel list.
        const spacer = ch.parent === 0 ? parseSpacer(ch.name) : null;
        out.push({
          key: `c${ch.id}`,
          label: spacer ? spacer.text || ch.name : ch.name,
          hint: ch.id === snap.ownChannel ? "current channel" : ch.hasPassword ? "join · password" : "join",
          // moveTo asks for the password first when the channel is protected.
          run: () => moveTo([snap.ownId], ch),
        });
      }
      for (const c of snap.clients) {
        if (c.id === snap.ownId) continue;
        out.push({ key: `u${c.id}`, label: c.name, hint: "message", run: () => actions.openPm(c.id, c.name) });
      }
    }
    for (const b of bookmarks) {
      out.push({ key: `b${b.id}`, label: b.label || b.address, hint: "connect", run: () => actions.connectBookmark(b) });
    }
    out.push(
      { key: "a-mic", label: inputMuted ? "Unmute microphone" : "Mute microphone", hint: "action", run: actions.toggleInputMute },
      { key: "a-spk", label: outputMuted ? "Unmute speakers" : "Mute speakers", hint: "action", run: actions.toggleOutputMute },
      { key: "a-server", label: "Go to server chat", hint: "action", run: () => actions.setTab("server") },
      { key: "a-channel", label: "Go to channel chat", hint: "action", run: () => actions.setTab("channel") },
    );
    if (state.conn === "connected") out.push({ key: "a-disc", label: "Disconnect", hint: "action", run: actions.disconnect });
    return out;
  }, [state.snap, state.conn, bookmarks, inputMuted, outputMuted, actions, moveTo]);

  const filtered = useMemo(() => {
    const query = q.trim().toLowerCase();
    if (!query) return items.slice(0, 9);
    const hits = items.filter((i) => i.label.toLowerCase().includes(query));
    // Names that start with what you typed come first.
    hits.sort((a, b) => Number(b.label.toLowerCase().startsWith(query)) - Number(a.label.toLowerCase().startsWith(query)));
    return hits.slice(0, 9);
  }, [items, q]);

  // Ctrl or Cmd + K opens and closes it.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setOpen((o) => {
          if (!o) { setQ(""); setSel(0); }
          return !o;
        });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => { if (open) inputRef.current?.focus(); }, [open]);

  useEffect(() => {
    listRef.current?.querySelector(".q-palette-item.active")?.scrollIntoView({ block: "nearest" });
  }, [sel, filtered]);

  if (!open) return null;

  const choose = (it: Item) => { setOpen(false); it.run(); };

  return (
    <Portal>
      <div className="q-palette-backdrop" onMouseDown={() => setOpen(false)}>
        <div className="q-palette" role="dialog" aria-label="Command palette" onMouseDown={(e) => e.stopPropagation()}>
          <input
            ref={inputRef}
            className="q-palette-input"
            placeholder="Search channels, people, actions…"
            value={q}
            aria-label="Search"
            onChange={(e) => { setQ(e.target.value); setSel(0); }}
            onKeyDown={(e) => {
              if (e.key === "Escape") setOpen(false);
              else if (e.key === "ArrowDown") { e.preventDefault(); setSel((s) => Math.min(s + 1, filtered.length - 1)); }
              else if (e.key === "ArrowUp") { e.preventDefault(); setSel((s) => Math.max(s - 1, 0)); }
              else if (e.key === "Enter" && filtered[sel]) choose(filtered[sel]);
            }}
          />
          <div className="q-palette-list" ref={listRef} role="listbox">
            {filtered.length === 0 && <div className="q-palette-empty">Nothing matches</div>}
            {filtered.map((it, i) => (
              <div
                key={it.key}
                role="option"
                aria-selected={i === sel}
                className={`q-palette-item${i === sel ? " active" : ""}`}
                onMouseEnter={() => setSel(i)}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => choose(it)}
              >
                <span className="q-palette-label">{it.label}</span>
                {it.hint && <span className="q-palette-hint">{it.hint}</span>}
              </div>
            ))}
          </div>
          <div className="q-palette-foot">↑↓ move · Enter select · Esc close</div>
        </div>
      </div>
    </Portal>
  );
}
