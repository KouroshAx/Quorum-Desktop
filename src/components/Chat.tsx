import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown, AtSign, Check, Copy, CornerUpLeft, ExternalLink, Mic, Paperclip, Pin, Reply, Search, Send, Smile, X,
} from "lucide-react";
import { useApp, tabOf } from "../store";
import type { ChatMessage, ChatTarget } from "../types";
import {
  channelLabel, dayKey, expandShortcodes, extractLinks, formatDayDivider, formatReplyWire,
  formatTime, isEmojiOnly, mentionsMe, parseReplyWire, renderChatText,
} from "../util";
import { recordRecentEmoji, searchEmojis } from "../emojiData";
import { Avatar } from "./Avatar";
import { EmojiPicker } from "./EmojiPicker";
import { NetStatus } from "./NetStatus";
import { PokeBell } from "./PokeBell";
import { Portal } from "./Portal";
import { HistoryPanel } from "./HistoryPanel";
import { MediaCard, errText } from "./MediaCard";
import { VoiceBar } from "./VoiceBar";
import { getApi } from "../api";
import { MAX_FILE_BYTES, formatSize, makeMediaText, parseMediaText } from "../media";
import { markDone } from "../mediaStore";

const PINS_KEY = "quorum.pins.v1";

interface PinnedMsg {
  id: string;
  ts: number;
  fromName: string;
  text: string;
}

function loadPins(): Record<string, PinnedMsg[]> {
  try {
    const raw = localStorage.getItem(PINS_KEY);
    return raw ? (JSON.parse(raw) as Record<string, PinnedMsg[]>) : {};
  } catch { return {}; }
}

function savePins(pins: Record<string, PinnedMsg[]>) {
  try { localStorage.setItem(PINS_KEY, JSON.stringify(pins)); } catch { /* ignore */ }
}

type AcItem =
  | { kind: "emoji"; key: string; glyph: string; label: string; insert: string }
  | { kind: "mention"; key: string; label: string; sub?: string; insert: string };

function findAutocomplete(draft: string, caret: number, clients: Array<{ id: number; name: string; inChannel: boolean }>, allowEveryone: boolean): { start: number; items: AcItem[] } | null {
  const before = draft.slice(0, caret);
  const em = /(?:^|\s):([a-z0-9_+-]{2,})$/i.exec(before);
  if (em) {
    const start = caret - em[1].length - 1;
    const hits = searchEmojis(em[1], 8);
    if (hits.length === 0) return null;
    return {
      start,
      items: hits.map((h) => ({ kind: "emoji", key: h.e, glyph: h.e, label: `:${h.n}:`, insert: `${h.e} ` })),
    };
  }
  const mm = /(?:^|\s)@([^\s@]{0,24})$/i.exec(before);
  if (mm) {
    const q = mm[1].toLowerCase();
    const start = caret - mm[1].length - 1;
    const out: AcItem[] = [];
    const sorted = [...clients].sort((a, b) => (a.inChannel === b.inChannel ? a.name.localeCompare(b.name) : a.inChannel ? -1 : 1));
    for (const c of sorted) {
      if (!q || c.name.toLowerCase().includes(q)) {
        out.push({ kind: "mention", key: `u:${c.id}`, label: c.name, sub: c.inChannel ? "In channel" : undefined, insert: `@${c.name} ` });
      }
      if (out.length >= 7) break;
    }
    if (allowEveryone) {
      if (!q || "everyone".startsWith(q)) out.push({ kind: "mention", key: "everyone", label: "everyone", sub: "Highlight everyone", insert: "@everyone " });
      if (!q || "here".startsWith(q)) out.push({ kind: "mention", key: "here", label: "here", sub: "Highlight channel", insert: "@here " });
    }
    return out.length ? { start, items: out.slice(0, 8) } : null;
  }
  return null;
}

export function Chat() {
  const { state, serverAddress, actions } = useApp();
  const { activeTab, snap, chats, unread, pmPeers } = state;
  const [draft, setDraft] = useState("");
  const [caret, setCaret] = useState(0);
  const [acIdx, setAcIdx] = useState(0);
  const [emojiOpen, setEmojiOpen] = useState(false);
  const [replyTo, setReplyTo] = useState<{ author: string; snippet: string } | null>(null);
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQ, setSearchQ] = useState("");
  const [pinsOpen, setPinsOpen] = useState(false);
  const [allPins, setAllPins] = useState<Record<string, PinnedMsg[]>>(loadPins);
  const [scrolledUp, setScrolledUp] = useState(false);
  const [flashId, setFlashId] = useState<string | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const atBottom = useRef(true);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const dragDepth = useRef(0);
  const [dropping, setDropping] = useState(false);
  const [preparing, setPreparing] = useState<string | null>(null);
  const [recording, setRecording] = useState(false);

  const pinBucket = `${(serverAddress || "local").toLowerCase()}::${activeTab}`;
  const tabPins = allPins[pinBucket] ?? [];
  const pinnedIds = useMemo(() => new Set(tabPins.map((p) => p.id)), [tabPins]);

  const ownClient = useMemo(() => snap?.clients.find((c) => c.id === snap.ownId), [snap]);
  const ownName = ownClient?.name ?? null;
  const clientNames = useMemo(() => (snap?.clients ?? []).map((c) => c.name), [snap]);
  const acClients = useMemo(
    () => (snap?.clients ?? []).filter((c) => c.id !== snap?.ownId).map((c) => ({ id: c.id, name: c.name, inChannel: c.channel === snap?.ownChannel })),
    [snap],
  );

  const tabs = useMemo(() => {
    const t = [{ key: "channel", label: "Channel" }, { key: "server", label: "Server" }, { key: "history", label: "History" }];
    for (const [id, name] of Object.entries(pmPeers)) t.push({ key: `pm:${id}`, label: name });
    return t;
  }, [pmPeers]);

  const messages = useMemo(() => chats.filter((m) => tabOf(m) === activeTab), [chats, activeTab]);
  const searchResults = useMemo(() => {
    const q = searchQ.trim().toLowerCase();
    if (!searchOpen || !q) return null;
    return messages.filter((m) => m.text.toLowerCase().includes(q) || m.fromName.toLowerCase().includes(q));
  }, [messages, searchOpen, searchQ]);

  const lastMsgId = messages.length ? messages[messages.length - 1].id : "";
  const lastMsgOwn = messages.length ? messages[messages.length - 1].own : false;

  const ac = useMemo(
    () => (activeTab !== "history" ? findAutocomplete(draft, caret, acClients, activeTab === "channel" || activeTab === "server") : null),
    [draft, caret, acClients, activeTab],
  );
  useEffect(() => { setAcIdx(0); }, [ac?.start, ac?.items.length]);

  // Ctrl+F opens in-chat search.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "f" && activeTab !== "history") {
        e.preventDefault();
        setSearchOpen(true);
        requestAnimationFrame(() => searchInputRef.current?.focus());
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [activeTab]);

  // Auto-grow textarea cleanly up to max-height.
  useLayoutEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 140)}px`;
  }, [draft, activeTab, recording]);

  // Always jump straight to the newest message when Chat mounts or the tab changes.
  useLayoutEffect(() => {
    atBottom.current = true;
    setScrolledUp(false);
    setReplyTo(null);
    setPinsOpen(false);
    const snapBottom = () => {
      const el = listRef.current;
      if (el && atBottom.current) el.scrollTop = el.scrollHeight;
    };
    snapBottom();
    const raf1 = requestAnimationFrame(snapBottom);
    const raf2 = requestAnimationFrame(() => requestAnimationFrame(snapBottom));
    const t = window.setTimeout(snapBottom, 80);
    return () => {
      cancelAnimationFrame(raf1);
      cancelAnimationFrame(raf2);
      window.clearTimeout(t);
    };
  }, [activeTab]);

  // Keep pinned to the bottom when new messages arrive (if already near the bottom or you just sent it).
  useLayoutEffect(() => {
    if (!lastMsgId) return;
    if (lastMsgOwn) { atBottom.current = true; setScrolledUp(false); }
    const el = listRef.current;
    if (!el || !atBottom.current) return;
    el.scrollTop = el.scrollHeight;
    const raf = requestAnimationFrame(() => {
      if (listRef.current && atBottom.current) listRef.current.scrollTop = listRef.current.scrollHeight;
    });
    return () => cancelAnimationFrame(raf);
  }, [messages.length, lastMsgId, lastMsgOwn]);

  // Re-pin if images/media cards finish loading or the viewport resizes while at the bottom.
  useEffect(() => {
    const el = listRef.current;
    if (!el) return;
    const snapBottom = () => { if (atBottom.current) el.scrollTop = el.scrollHeight; };
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(snapBottom) : null;
    ro?.observe(el);
    el.addEventListener("load", snapBottom, true);
    return () => {
      ro?.disconnect();
      el.removeEventListener("load", snapBottom, true);
    };
  }, [activeTab]);

  const ownChannel = snap?.channels.find((c) => c.id === snap.ownChannel);
  const connected = state.conn === "connected";

  const target: ChatTarget | null =
    activeTab === "channel" ? { kind: "channel" }
    : activeTab === "server" ? { kind: "server" }
    : activeTab.startsWith("pm:") ? { kind: "client", id: Number(activeTab.slice(3)) }
    : null;

  const copyText = useCallback((text: string) => {
    void navigator.clipboard?.writeText(text).then(
      () => actions.toast("Copied to clipboard", "info"),
      () => actions.toast("Could not copy to clipboard"),
    );
  }, [actions]);

  const togglePin = useCallback((m: ChatMessage) => {
    setAllPins((prev) => {
      const list = prev[pinBucket] ?? [];
      const exists = list.some((p) => p.id === m.id);
      const nextList = exists
        ? list.filter((p) => p.id !== m.id)
        : [{ id: m.id, ts: m.ts, fromName: m.fromName, text: m.text }, ...list].slice(0, 50);
      const next = { ...prev, [pinBucket]: nextList };
      savePins(next);
      return next;
    });
  }, [pinBucket]);

  const jumpToMessage = useCallback((id: string) => {
    setPinsOpen(false);
    setSearchOpen(false);
    setSearchQ("");
    requestAnimationFrame(() => {
      const node = listRef.current?.querySelector<HTMLElement>(`[data-msg-id="${CSS.escape(id)}"]`);
      if (!node) return;
      atBottom.current = false;
      node.scrollIntoView({ behavior: "smooth", block: "center" });
      setFlashId(id);
      window.setTimeout(() => setFlashId((cur) => (cur === id ? null : cur)), 1800);
    });
  }, []);

  const jumpToBottom = useCallback(() => {
    atBottom.current = true;
    setScrolledUp(false);
    if (listRef.current) listRef.current.scrollTop = listRef.current.scrollHeight;
  }, []);

  const applyAc = (item: AcItem) => {
    if (!ac) return;
    if (item.kind === "emoji") recordRecentEmoji(item.glyph);
    const next = draft.slice(0, ac.start) + item.insert + draft.slice(caret);
    const nextCaret = ac.start + item.insert.length;
    setDraft(next);
    setCaret(nextCaret);
    requestAnimationFrame(() => {
      const el = inputRef.current;
      if (el) { el.focus(); el.setSelectionRange(nextCaret, nextCaret); }
    });
  };

  const wrapSelection = (before: string, after = before) => {
    const el = inputRef.current;
    if (!el) return;
    const s = el.selectionStart ?? draft.length;
    const e = el.selectionEnd ?? draft.length;
    const sel = draft.slice(s, e);
    const next = draft.slice(0, s) + before + sel + after + draft.slice(e);
    setDraft(next);
    const pos = sel ? e + before.length + after.length : s + before.length;
    setCaret(pos);
    requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(sel ? s + before.length : pos, sel ? e + before.length : pos);
    });
  };

  const startReply = useCallback((m: ChatMessage) => {
    const parsed = parseReplyWire(m.text);
    const media = parseMediaText(m.text);
    const snippet = media ? `[${media.kind}] ${media.name}` : (parsed ? parsed.body : m.text);
    setReplyTo({ author: m.fromName, snippet });
    inputRef.current?.focus();
  }, []);

  const insertMention = useCallback((name: string) => {
    const token = `@${name} `;
    setDraft((d) => (d && !/\s$/.test(d) ? `${d} ${token}` : `${d}${token}`));
    requestAnimationFrame(() => inputRef.current?.focus());
  }, []);

  const submit = () => {
    if (!target || !draft.trim()) return;
    const expanded = expandShortcodes(draft.trim());
    const payload = replyTo ? formatReplyWire(replyTo.author, replyTo.snippet, expanded) : expanded;
    actions.send(target, payload);
    setDraft("");
    setCaret(0);
    setReplyTo(null);
  };

  const sendFiles = async (files: File[]) => {
    const to = target;
    if (!to || !connected || files.length === 0) return;
    const api = await getApi();
    for (const f of files) {
      if (f.size === 0) { actions.toast(`${f.name || "That file"} is empty.`); continue; }
      if (f.size > MAX_FILE_BYTES) { actions.toast(`${f.name} is too large to send (the limit is ${formatSize(MAX_FILE_BYTES)}).`); continue; }
      setPreparing(`Preparing ${f.name || "file"}…`);
      try {
        const p = await api.mediaStage(f, (done, total) => setPreparing(`Preparing ${f.name || "file"} (${Math.round((done / total) * 100)}%)…`));
        markDone(p.mid, p.path, p.size);
        actions.send(to, makeMediaText(p));
      } catch (err) {
        actions.toast(errText(err));
      }
    }
    setPreparing(null);
  };

  const hasFiles = (e: React.DragEvent) => Array.from(e.dataTransfer.types).includes("Files");

  const placeholder =
    activeTab === "channel" ? "Message this channel"
    : activeTab === "server" ? "Message everyone on the server"
    : `Message ${pmPeers[Number(activeTab.slice(3))] ?? "user"}`;

  const displayMessages = searchResults ?? messages;

  return (
    <section
      className={`chat${dropping ? " dropping" : ""}`}
      onDragEnter={(e) => { if (!hasFiles(e)) return; e.preventDefault(); dragDepth.current += 1; setDropping(true); }}
      onDragOver={(e) => { if (hasFiles(e)) e.preventDefault(); }}
      onDragLeave={(e) => { if (!hasFiles(e)) return; dragDepth.current = Math.max(0, dragDepth.current - 1); if (dragDepth.current === 0) setDropping(false); }}
      onDrop={(e) => {
        if (!hasFiles(e)) return;
        e.preventDefault();
        dragDepth.current = 0;
        setDropping(false);
        void sendFiles(Array.from(e.dataTransfer.files));
      }}
    >
      <header className="chat-head">
        <PokeBell />
        <div className="chat-title">
          {/* The server name is already on the sidebar header; here show only where you are. */}
          <h1>{ownChannel ? channelLabel(ownChannel.name) : snap?.serverName ?? "Quorum"}</h1>
          {ownChannel?.topic ? <p>{ownChannel.topic}</p> : null}
        </div>
        {activeTab !== "history" && (
          <div className="chat-head-tools">
            <button
              type="button"
              className={`icon-btn chat-tool${pinsOpen ? " active" : ""}`}
              title="Pinned messages"
              aria-label="Pinned messages"
              onClick={() => setPinsOpen((o) => !o)}
            >
              <Pin size={16} />
              {tabPins.length > 0 && <span className="chat-tool-badge">{tabPins.length}</span>}
            </button>
            <button
              type="button"
              className={`icon-btn chat-tool${searchOpen ? " active" : ""}`}
              title="Search chat (Ctrl+F)"
              aria-label="Search chat"
              onClick={() => {
                setSearchOpen((o) => {
                  const next = !o;
                  if (next) requestAnimationFrame(() => searchInputRef.current?.focus());
                  else setSearchQ("");
                  return next;
                });
              }}
            >
              <Search size={16} />
            </button>
          </div>
        )}
        <nav className="tabs" role="tablist">
          {tabs.map((t) => (
            <button
              key={t.key} role="tab" aria-selected={activeTab === t.key}
              className={activeTab === t.key ? "active" : ""} onClick={() => actions.setTab(t.key)}
            >
              {t.label}
              {unread[t.key] ? <span className="badge">{unread[t.key]}</span> : null}
            </button>
          ))}
        </nav>
      </header>

      {searchOpen && activeTab !== "history" && (
        <div className="chat-search-bar">
          <Search size={14} />
          <input
            ref={searchInputRef}
            value={searchQ}
            placeholder="Search messages in this chat…"
            onChange={(e) => setSearchQ(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Escape") { setSearchOpen(false); setSearchQ(""); } }}
          />
          {searchResults && <span className="chat-search-count">{searchResults.length} {searchResults.length === 1 ? "result" : "results"}</span>}
          <button type="button" className="icon-btn" aria-label="Close search" onClick={() => { setSearchOpen(false); setSearchQ(""); }}>
            <X size={14} />
          </button>
        </div>
      )}

      {pinsOpen && (
        <Portal>
          <div className="menu-scrim" onMouseDown={() => setPinsOpen(false)} />
          <div className="chat-pins" role="dialog" aria-label="Pinned messages">
            <div className="chat-pins-head">
              <strong>Pinned messages</strong>
              <button type="button" className="icon-btn" aria-label="Close" onClick={() => setPinsOpen(false)}><X size={15} /></button>
            </div>
            <div className="chat-pins-list">
              {tabPins.length === 0 ? (
                <div className="chat-pins-empty">No pinned messages in this tab.</div>
              ) : (
                tabPins.map((p) => {
                  const parsed = parseReplyWire(p.text);
                  const media = parseMediaText(p.text);
                  const body = media ? `[${media.kind}] ${media.name}` : (parsed ? parsed.body : p.text);
                  return (
                    <div key={p.id} className="chat-pin-item">
                      <div className="chat-pin-meta">
                        <strong>{p.fromName}</strong>
                        <time>{formatTime(p.ts)}</time>
                        <button type="button" className="chat-pin-jump" onClick={() => jumpToMessage(p.id)}>Jump</button>
                        <button
                          type="button" className="icon-btn" aria-label="Unpin" title="Unpin"
                          onClick={() => setAllPins((prev) => {
                            const next = { ...prev, [pinBucket]: (prev[pinBucket] ?? []).filter((x) => x.id !== p.id) };
                            savePins(next);
                            return next;
                          })}
                        >
                          <X size={13} />
                        </button>
                      </div>
                      <p>{body}</p>
                    </div>
                  );
                })
              )}
            </div>
          </div>
        </Portal>
      )}

      {activeTab === "history" ? <HistoryPanel /> : (
      <div className="messages-wrap">
        <div
          className="messages"
          ref={listRef}
          aria-live="polite"
          onScroll={() => {
            const el = listRef.current;
            if (!el) return;
            const near = el.scrollHeight - el.scrollTop - el.clientHeight < 90;
            atBottom.current = near;
            setScrolledUp(!near && el.scrollHeight > el.clientHeight + 160);
          }}
        >
          {displayMessages.length === 0 ? (
            <div className="chat-empty">
              {searchResults ? "No matching messages." : connected ? "Nothing here yet. Say something." : "Connect to a server to chat."}
            </div>
          ) : (
            displayMessages.map((m, i) => {
              const prev = displayMessages[i - 1];
              const newDay = !prev || dayKey(prev.ts) !== dayKey(m.ts);
              const sessionSplit = !!prev?.hist && !m.hist;
              return (
                <Fragment key={m.id}>
                  {newDay && <div className="divider"><span>{formatDayDivider(m.ts)}</span></div>}
                  {sessionSplit && <div className="divider"><span>New this session</span></div>}
                  <Message
                    m={m}
                    prev={newDay || sessionSplit ? undefined : prev}
                    ownName={ownName}
                    clientNames={clientNames}
                    pinned={pinnedIds.has(m.id)}
                    flashed={flashId === m.id}
                    onReply={() => startReply(m)}
                    onCopy={(txt) => copyText(txt)}
                    onMention={() => insertMention(m.fromName)}
                    onTogglePin={() => togglePin(m)}
                  />
                </Fragment>
              );
            })
          )}
        </div>
        {scrolledUp && !searchResults && (
          <button type="button" className="jump-bottom" onClick={jumpToBottom}>
            <ArrowDown size={14} /> Jump to latest
          </button>
        )}
      </div>
      )}

      {dropping && <div className="drop-hint">Drop to send</div>}
      {preparing && <div className="media-preparing" role="status"><span className="spinner" /> {preparing}</div>}

      {activeTab !== "history" && recording && target && (
        <VoiceBar target={target} onDone={() => setRecording(false)} />
      )}
      {activeTab !== "history" && !recording && (
      <div className="composer-wrap">
        {ac && (
          <div className="chat-ac" role="listbox">
            {ac.items.map((item, idx) => (
              <button
                key={item.key}
                type="button"
                role="option"
                aria-selected={idx === acIdx}
                className={`chat-ac-row${idx === acIdx ? " active" : ""}`}
                onMouseDown={(e) => { e.preventDefault(); applyAc(item); }}
              >
                {item.kind === "emoji" ? (
                  <>
                    <span className="chat-ac-emoji">{item.glyph}</span>
                    <span className="chat-ac-label">{item.label}</span>
                  </>
                ) : (
                  <>
                    <AtSign size={14} className="chat-ac-at" />
                    <span className="chat-ac-label">{item.label}</span>
                    {item.sub && <small>{item.sub}</small>}
                  </>
                )}
              </button>
            ))}
          </div>
        )}
        {replyTo && (
          <div className="reply-bar">
            <CornerUpLeft size={14} />
            <span className="reply-bar-text">Replying to <strong>{replyTo.author}</strong> — {replyTo.snippet}</span>
            <button type="button" className="icon-btn" aria-label="Cancel reply" onClick={() => setReplyTo(null)}>
              <X size={14} />
            </button>
          </div>
        )}
        <form className="composer" onSubmit={(e) => { e.preventDefault(); submit(); }}>
          <div className="composer-field">
          <textarea
            ref={inputRef}
            rows={1} value={draft} disabled={!connected} placeholder={placeholder}
            onChange={(e) => { setDraft(e.target.value); setCaret(e.target.selectionStart ?? e.target.value.length); }}
            onSelect={(e) => setCaret(e.currentTarget.selectionStart ?? draft.length)}
            onKeyDown={(e) => {
              if (ac) {
                if (e.key === "ArrowDown") { e.preventDefault(); setAcIdx((i) => (i + 1) % ac.items.length); return; }
                if (e.key === "ArrowUp") { e.preventDefault(); setAcIdx((i) => (i - 1 + ac.items.length) % ac.items.length); return; }
                if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) { e.preventDefault(); applyAc(ac.items[acIdx] ?? ac.items[0]); return; }
                if (e.key === "Escape") { e.preventDefault(); setCaret(0); return; }
              }
              if ((e.ctrlKey || e.metaKey) && !e.altKey) {
                const k = e.key.toLowerCase();
                if (k === "b") { e.preventDefault(); wrapSelection("**"); return; }
                if (k === "i") { e.preventDefault(); wrapSelection("*"); return; }
                if (k === "e") { e.preventDefault(); wrapSelection("`"); return; }
                if (k === "s" && e.shiftKey) { e.preventDefault(); wrapSelection("||"); return; }
              }
              if (e.key === "Escape" && replyTo) { e.preventDefault(); setReplyTo(null); return; }
              if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); submit(); }
            }}
            onPaste={(e) => {
              const files = Array.from(e.clipboardData.files);
              if (files.length > 0) { e.preventDefault(); void sendFiles(files); }
            }}
          />
          {draft.length >= 700 && (
            <span className={`char-count${draft.length > 980 ? " warn" : ""}`}>{1024 - draft.length}</span>
          )}
          <button type="button" className="icon-btn emoji-btn" aria-label="Emoji" disabled={!connected} onClick={() => setEmojiOpen((o) => !o)}>
            <Smile size={19} />
          </button>
          {emojiOpen && (
            <EmojiPicker
              onClose={() => setEmojiOpen(false)}
              onPick={(e) => {
                const el = inputRef.current;
                const s = el?.selectionStart ?? draft.length;
                const end = el?.selectionEnd ?? draft.length;
                const next = draft.slice(0, s) + e + draft.slice(end);
                const pos = s + e.length;
                setDraft(next);
                setCaret(pos);
                requestAnimationFrame(() => { el?.focus(); el?.setSelectionRange(pos, pos); });
              }}
            />
          )}
          </div>
          <input ref={fileRef} type="file" multiple hidden onChange={(e) => { const f = Array.from(e.target.files ?? []); e.target.value = ""; void sendFiles(f); }} />
          <button type="button" className="icon-btn" aria-label="Attach a file" title="Attach a file" disabled={!connected || !target} onClick={() => fileRef.current?.click()}>
            <Paperclip size={18} />
          </button>
          <button type="button" className="icon-btn" aria-label="Record a voice message" title="Record a voice message" disabled={!connected || !target} onClick={() => setRecording(true)}>
            <Mic size={18} />
          </button>
          <button className="icon-btn send" type="submit" disabled={!connected || !draft.trim()} aria-label="Send">
            <Send size={18} />
          </button>
        </form>
      </div>
      )}
      <NetStatus />
    </section>
  );
}

function Message({
  m, prev, ownName, clientNames, pinned, flashed, onReply, onCopy, onMention, onTogglePin,
}: {
  m: ChatMessage;
  prev?: ChatMessage;
  ownName: string | null;
  clientNames: string[];
  pinned: boolean;
  flashed: boolean;
  onReply: () => void;
  onCopy: (text: string) => void;
  onMention: () => void;
  onTogglePin: () => void;
}) {
  const { state, actions, settings } = useApp();
  const [copied, setCopied] = useState(false);
  const uid = state.snap?.clients.find((c) => c.id === m.fromId)?.uid;
  const parsedReply = useMemo(() => parseReplyWire(m.text), [m.text]);
  const bodyText = parsedReply ? parsedReply.body : m.text;
  const media = useMemo(() => parseMediaText(bodyText), [bodyText]);
  const links = useMemo(() => (media ? [] : extractLinks(bodyText)), [bodyText, media]);
  const jumbo = useMemo(() => !media && isEmojiOnly(bodyText), [bodyText, media]);
  const isMentioned = useMemo(() => !m.own && !media && mentionsMe(bodyText, ownName), [bodyText, m.own, media, ownName]);
  const grouped = !parsedReply && prev && prev.fromId === m.fromId && prev.own === m.own && m.ts - prev.ts < 5 * 60_000 && !!prev.hist === !!m.hist;

  const doCopy = () => {
    onCopy(bodyText);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1200);
  };

  return (
    <div
      data-msg-id={m.id}
      className={`msg${grouped ? " grouped" : ""}${m.own ? " own" : ""}${m.hist ? " hist" : ""}${isMentioned ? " mentioned" : ""}${pinned ? " pinned" : ""}${flashed ? " flashed" : ""}`}
    >
      {!grouped && <Avatar name={m.fromName} uid={uid} isOwn={m.own} small />}
      <div className="msg-body">
        {parsedReply && (
          <div className="msg-reply">
            <CornerUpLeft size={12} />
            <strong>{parsedReply.author}</strong>
            <span>{parsedReply.snippet}</span>
          </div>
        )}
        {!grouped && (
          <div className="msg-meta">
            <strong>{m.fromName}</strong>
            <time>{formatTime(m.ts)}</time>
            {pinned && <Pin size={11} className="msg-pin-tag" aria-label="Pinned" />}
          </div>
        )}
        {media ? (
          <MediaCard m={m} media={media} />
        ) : jumbo ? (
          <p className="msg-jumbo">{bodyText.trim()}</p>
        ) : (
          <div className="msg-text">{renderChatText(bodyText, actions.openUrl, { ownName, clientNames, onCopy })}</div>
        )}
        {links.map((l) =>
          l.image && settings.imagePreviews ? (
            <button key={l.url} className="preview-image" onClick={() => actions.openUrl(l.url)} title={l.url}>
              <img src={l.url} alt="" loading="lazy" referrerPolicy="no-referrer"
                onError={(e) => { (e.currentTarget.parentElement as HTMLElement).style.display = "none"; }} />
            </button>
          ) : (
            <button key={l.url} className="link-chip" onClick={() => actions.openUrl(l.url)} title={l.url}>
              <img src={`https://www.google.com/s2/favicons?domain=${l.host}&sz=32`} alt="" width={16} height={16}
                onError={(e) => { e.currentTarget.style.display = "none"; }} />
              <span>{l.host}</span>
              <ExternalLink size={13} />
            </button>
          ),
        )}
      </div>
      <div className="msg-actions" aria-label="Message actions">
        <button type="button" title="Reply" aria-label="Reply" onClick={onReply}><Reply size={14} /></button>
        {!media && (
          <button type="button" title="Copy text" aria-label="Copy text" onClick={doCopy}>
            {copied ? <Check size={14} /> : <Copy size={14} />}
          </button>
        )}
        {!m.own && <button type="button" title={`Mention @${m.fromName}`} aria-label={`Mention ${m.fromName}`} onClick={onMention}><AtSign size={14} /></button>}
        <button type="button" className={pinned ? "active" : ""} title={pinned ? "Unpin" : "Pin"} aria-label={pinned ? "Unpin" : "Pin"} onClick={onTogglePin}><Pin size={14} /></button>
      </div>
    </div>
  );
}
