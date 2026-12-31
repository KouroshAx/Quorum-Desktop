// Context menus and dialogs. Anything that pops up lives behind this provider, so rows in the
// tree only need to say "show this menu here".

import { createContext, useCallback, useContext, useEffect, useMemo, useState } from "react";
import type { MouseEvent, ReactNode } from "react";
import {
  Ban, Check, Copy, DoorOpen, Edit3, Eye, EyeOff, FolderOpen, FolderPlus, Headphones, Info, LogOut, MessageSquare, Mic, Moon,
  MoveRight, Pencil, ShieldCheck, ShieldMinus, ShieldPlus, Trash2, UserX, Users, VolumeX, X, Zap,
} from "lucide-react";
import { FileBrowserDialog } from "./components/FileBrowser";
import { useFriends } from "./friends";
import { useApp } from "./store";
import { buildTree, channelLabel, isDecorativeSpacer } from "./util";
import type { ChannelNode } from "./util";
import type { ChannelInfo, ClientInfo, StatusId } from "./types";
import { ContextMenu } from "./components/ContextMenu";
import type { MenuItem } from "./components/ContextMenu";
import { ChannelDialog, ChannelInfoDialog, ClientInfoDialog, ConfirmDialog, PromptDialog } from "./components/Dialogs";
import { CommandPalette } from "./components/Palette";

export type DialogSpec =
  | { kind: "prompt"; title: string; label: string; placeholder?: string; initial?: string; submit: string; danger?: boolean; extra?: "ban"; onSubmit: (value: string, extra: number) => void }
  | { kind: "channel"; mode: "create"; parent: number }
  | { kind: "channel"; mode: "edit"; channelId: number }
  | { kind: "confirm"; title: string; body: string; confirm: string; danger?: boolean; checkbox?: string; onConfirm: (checked: boolean) => void }
  | { kind: "clientInfo"; clientId: number }
  | { kind: "channelInfo"; channelId: number }
  | { kind: "files"; channelId: number; channelName: string };

interface Ui {
  showMenu(e: MouseEvent, items: MenuItem[]): void;
  showDialog(d: DialogSpec): void;
  closeDialog(): void;
  /** Ids of the users picked with Ctrl+click. */
  selection: number[];
  toggleSelect(id: number): void;
  clearSelection(): void;
}

const UiContext = createContext<Ui | null>(null);

export function useUi(): Ui {
  const u = useContext(UiContext);
  if (!u) throw new Error("useUi outside provider");
  return u;
}

export function UiProvider({ children }: { children: ReactNode }) {
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [dialog, setDialog] = useState<DialogSpec | null>(null);
  const { state } = useApp();
  const [selection, setSelection] = useState<number[]>([]);

  // People who leave, or a lost connection, drop out of the selection.
  useEffect(() => {
    const ids = new Set(state.snap?.clients.map((c) => c.id) ?? []);
    setSelection((sel) => {
      const next = sel.filter((id) => ids.has(id));
      return next.length === sel.length ? sel : next;
    });
  }, [state.snap]);
  const toggleSelect = useCallback((id: number) => setSelection((s) => (s.includes(id) ? s.filter((x) => x !== id) : [...s, id])), []);
  const clearSelection = useCallback(() => setSelection((s) => (s.length ? [] : s)), []);

  // Replace the browser's own right-click menu (Back, Print, Inspect…) everywhere. Our menus already
  // handle their own clicks; text fields get a small Cut / Copy / Paste menu so nothing is lost.
  useEffect(() => {
    const onContext = (e: globalThis.MouseEvent) => {
      e.preventDefault();
      const target = e.target as HTMLElement | null;
      const field = target?.closest("input, textarea") as HTMLInputElement | HTMLTextAreaElement | null;
      const isText = field && !["checkbox", "radio", "range", "color", "file", "button", "submit"].includes((field as HTMLInputElement).type ?? "text");
      if (field && isText) {
        const hasSel = (field.selectionStart ?? 0) !== (field.selectionEnd ?? 0);
        const secret = (field as HTMLInputElement).type === "password";
        const run = (cmd: string) => { field.focus(); document.execCommand(cmd); };
        setMenu({
          x: e.clientX, y: e.clientY,
          items: [
            { label: "Cut", disabled: !hasSel || secret || field.readOnly, onClick: () => run("cut") },
            { label: "Copy", disabled: !hasSel || secret, onClick: () => run("copy") },
            {
              label: "Paste", disabled: field.readOnly || field.disabled,
              onClick: () => { field.focus(); navigator.clipboard?.readText().then((t) => document.execCommand("insertText", false, t)).catch(() => undefined); },
            },
            { kind: "sep" },
            { label: "Select all", onClick: () => { field.focus(); field.select(); } },
          ],
        });
        return;
      }
      const selected = window.getSelection()?.toString();
      if (selected) {
        setMenu({ x: e.clientX, y: e.clientY, items: [{ label: "Copy", onClick: () => { void navigator.clipboard?.writeText(selected); } }] });
      }
    };
    document.addEventListener("contextmenu", onContext);
    return () => document.removeEventListener("contextmenu", onContext);
  }, []);

  const showMenu = useCallback<Ui["showMenu"]>((e, items) => {
    e.preventDefault();
    e.stopPropagation();
    setMenu({ x: e.clientX, y: e.clientY, items });
  }, []);
  const closeDialog = useCallback(() => setDialog(null), []);

  const value = useMemo<Ui>(
    () => ({ showMenu, showDialog: setDialog, closeDialog, selection, toggleSelect, clearSelection }),
    [showMenu, closeDialog, selection, toggleSelect, clearSelection],
  );

  return (
    <UiContext.Provider value={value}>
      {children}
      {menu && <ContextMenu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
      {dialog?.kind === "prompt" && <PromptDialog spec={dialog} onClose={closeDialog} />}
      {dialog?.kind === "channel" && <ChannelDialog spec={dialog} onClose={closeDialog} />}
      {dialog?.kind === "confirm" && <ConfirmDialog spec={dialog} onClose={closeDialog} />}
      {dialog?.kind === "clientInfo" && <ClientInfoDialog clientId={dialog.clientId} onClose={closeDialog} />}
      {dialog?.kind === "channelInfo" && <ChannelInfoDialog channelId={dialog.channelId} onClose={closeDialog} />}
      {dialog?.kind === "files" && <FileBrowserDialog channelId={dialog.channelId} channelName={dialog.channelName} onClose={closeDialog} />}
      <CommandPalette />
    </UiContext.Provider>
  );
}

// ------------------------------------------------------------------ menus

/** Builders for the right-click menus. The server decides what the user may do; refusals show as toasts. */
export function useMenus() {
  const { state, settings, whisper, inputMuted, outputMuted, userVolume, actions } = useApp();
  const { showDialog, selection, clearSelection } = useUi();
  const snap = state.snap;
  const { isFriend, toggleFriend } = useFriends();

  const copy = (text: string, what: string) => {
    navigator.clipboard?.writeText(text).then(
      () => actions.toast(`${what} copied`, "info"),
      () => actions.toast("Could not access the clipboard"),
    );
  };

  const groupItems = (c: ClientInfo): MenuItem[] =>
    (snap?.serverGroups ?? []).map((g) => {
      const has = c.serverGroups.includes(g.id);
      return {
        label: g.name,
        checked: has,
        onClick: () => (has ? actions.groupRemove(c.id, g.id) : actions.groupAdd(c.id, g.id)),
      };
    });

  const statusItem = (id: StatusId, label: string, icon: typeof Moon): MenuItem => ({
    label, icon, checked: settings.status === id, onClick: () => actions.updateSettings({ status: id }),
  });

  const userMenu = (c: ClientInfo): MenuItem[] => {
    if (!snap) return [];
    if (c.id === snap.ownId) {
      return [
        { label: "Client info", icon: Info, onClick: () => showDialog({ kind: "clientInfo", clientId: c.id }) },
        {
          label: "Change nickname…", icon: Pencil,
          onClick: () => showDialog({
            kind: "prompt", title: "Change your nickname", label: "New nickname (everyone on the server sees it)", initial: c.name, submit: "Change",
            onSubmit: (v) => actions.setNickname(v),
          }),
        },
        { kind: "sep" },
        { label: "Status", icon: Moon, children: [statusItem("online", "Online", Check), statusItem("away", "Away", Moon), statusItem("busy", "Busy", Ban)] },
        { label: inputMuted ? "Unmute microphone" : "Mute microphone", icon: Mic, onClick: actions.toggleInputMute },
        { label: outputMuted ? "Unmute speakers" : "Mute speakers", icon: Headphones, onClick: actions.toggleOutputMute },
        { kind: "sep" },
        { label: "Server groups", icon: ShieldCheck, children: groupItems(c) },
        { label: "Copy unique ID", icon: Copy, disabled: !c.uid, onClick: () => c.uid && copy(c.uid, "Unique ID") },
      ];
    }
    const whispering = whisper.clients.includes(c.id);
    const muted = userVolume(c.name) === 0;
    return [
      { label: "Send private message", icon: MessageSquare, onClick: () => actions.openPm(c.id, c.name) },
      {
        label: "Poke…", icon: Zap,
        onClick: () => showDialog({
          kind: "prompt", title: `Poke ${c.name}`, label: "Message", placeholder: "Hey!", submit: "Poke",
          onSubmit: (v) => actions.poke(c.id, v),
        }),
      },
      { label: whispering ? "Stop whispering to this user" : "Whisper to this user", icon: whispering ? EyeOff : Eye, onClick: () => actions.toggleWhisperClient(c.id), hint: settings.whisperKey ? undefined : "needs a whisper key" },
      { label: muted ? "Unmute for me" : "Mute for me", icon: VolumeX, onClick: () => actions.setUserVolume(c.id, c.name, muted ? 1 : 0) },
      {
        label: c.uid && isFriend(c.uid) ? "★ Remove friend" : "☆ Add friend",
        disabled: !c.uid,
        onClick: () => c.uid && toggleFriend(c.uid, c.name),
      },
      { kind: "sep" },
      { label: "Move to my channel", icon: MoveRight, disabled: c.channel === snap.ownChannel, onClick: () => actions.joinChannel(snap.ownChannel, undefined, c.id) },
      { label: "Move to channel", icon: MoveRight, children: channelChoices([c.id]) },
      { label: "Server groups", icon: ShieldCheck, children: groupItems(c) },
      { kind: "sep" },
      {
        label: "Kick from channel…", icon: DoorOpen, danger: true,
        onClick: () => showDialog({
          kind: "prompt", title: `Kick ${c.name} from channel`, label: "Reason (optional)", submit: "Kick", danger: true,
          onSubmit: (v) => actions.kick(c.id, false, v),
        }),
      },
      {
        label: "Kick from server…", icon: LogOut, danger: true,
        onClick: () => showDialog({
          kind: "prompt", title: `Kick ${c.name} from server`, label: "Reason (optional)", submit: "Kick", danger: true,
          onSubmit: (v) => actions.kick(c.id, true, v),
        }),
      },
      {
        label: "Ban…", icon: UserX, danger: true,
        onClick: () => showDialog({
          kind: "prompt", title: `Ban ${c.name}`, label: "Reason (optional)", submit: "Ban", danger: true, extra: "ban",
          onSubmit: (v, minutes) => actions.ban(c.id, minutes, v),
        }),
      },
      { kind: "sep" },
      { label: "Client info", icon: Info, onClick: () => showDialog({ kind: "clientInfo", clientId: c.id }) },
      { label: "Copy nickname", icon: Copy, onClick: () => copy(c.name, "Nickname") },
      { label: "Copy unique ID", icon: Copy, disabled: !c.uid, onClick: () => c.uid && copy(c.uid, "Unique ID") },
    ];
  };

  /** Move people to a channel. Moving yourself into a protected channel asks for its password. */
  const moveTo = (ids: number[], ch: ChannelInfo) => {
    if (!snap) return;
    for (const id of ids) {
      if (id === snap.ownId && ch.hasPassword) {
        showDialog({
          kind: "prompt", title: `Join ${channelLabel(ch.name)}`, label: "Channel password", submit: "Join",
          onSubmit: (v) => actions.joinChannel(ch.id, v),
        });
      } else {
        actions.joinChannel(ch.id, undefined, id === snap.ownId ? undefined : id);
      }
    }
  };

  const channelChoices = (ids: number[]): MenuItem[] => {
    if (!snap) return [];
    const out: MenuItem[] = [];
    const walk = (nodes: ChannelNode[], depth: number) => {
      for (const n of nodes) {
        if (isDecorativeSpacer(n.channel)) { walk(n.children, depth + 1); continue; }
        out.push({ label: `${depth ? "↳ " : ""}${channelLabel(n.channel.name)}`, onClick: () => moveTo(ids, n.channel) });
        walk(n.children, depth + 1);
      }
    };
    walk(buildTree(snap.channels, []), 0);
    return out;
  };

  /** The menu for several Ctrl-selected users at once. */
  const selectionMenu = (ids: number[]): MenuItem[] => {
    if (!snap) return [];
    const others = ids.filter((id) => id !== snap.ownId);
    const groups = snap.serverGroups;
    return [
      { label: `${ids.length} users selected`, icon: Users, disabled: true },
      { kind: "sep" },
      { label: "Move to my channel", icon: MoveRight, onClick: () => others.forEach((id) => actions.joinChannel(snap.ownChannel, undefined, id)) },
      { label: "Move to channel", icon: MoveRight, children: channelChoices(ids) },
      { label: "Add role", icon: ShieldPlus, disabled: !groups.length, children: groups.map((g) => ({ label: g.name, onClick: () => ids.forEach((id) => actions.groupAdd(id, g.id)) })) },
      { label: "Remove role", icon: ShieldMinus, disabled: !groups.length, children: groups.map((g) => ({ label: g.name, onClick: () => ids.forEach((id) => actions.groupRemove(id, g.id)) })) },
      { kind: "sep" },
      {
        label: "Poke all…", icon: Zap, disabled: !others.length,
        onClick: () => showDialog({ kind: "prompt", title: `Poke ${others.length} users`, label: "Message", placeholder: "Hey!", submit: "Poke", onSubmit: (v) => others.forEach((id) => actions.poke(id, v)) }),
      },
      {
        label: "Kick from channel…", icon: DoorOpen, danger: true, disabled: !others.length,
        onClick: () => showDialog({ kind: "prompt", title: `Kick ${others.length} users from channel`, label: "Reason (optional)", submit: "Kick", danger: true, onSubmit: (v) => others.forEach((id) => actions.kick(id, false, v)) }),
      },
      {
        label: "Kick from server…", icon: LogOut, danger: true, disabled: !others.length,
        onClick: () => showDialog({ kind: "prompt", title: `Kick ${others.length} users from server`, label: "Reason (optional)", submit: "Kick", danger: true, onSubmit: (v) => others.forEach((id) => actions.kick(id, true, v)) }),
      },
      {
        label: "Ban…", icon: UserX, danger: true, disabled: !others.length,
        onClick: () => showDialog({ kind: "prompt", title: `Ban ${others.length} users`, label: "Reason (optional)", submit: "Ban", danger: true, extra: "ban", onSubmit: (v, minutes) => others.forEach((id) => actions.ban(id, minutes, v)) }),
      },
      { kind: "sep" },
      { label: "Clear selection", icon: X, onClick: clearSelection },
    ];
  };

  const channelMenu = (ch: ChannelInfo, opts?: { spacer?: boolean }): MenuItem[] => {
    if (!snap) return [];
    const whispering = whisper.channels.includes(ch.id);
    return [
      { label: "Join channel", icon: DoorOpen, disabled: ch.id === snap.ownChannel, onClick: () => actions.joinChannel(ch.id) },
      { label: whispering ? "Stop whispering to this channel" : "Whisper to this channel", icon: whispering ? EyeOff : Eye, onClick: () => actions.toggleWhisperChannel(ch.id) },
      { label: "Channel info", icon: Info, onClick: () => { actions.requestDescription(ch.id); showDialog({ kind: "channelInfo", channelId: ch.id }); } },
      ...(opts?.spacer ? [] : [{ label: "Browse files…", icon: FolderOpen, onClick: () => showDialog({ kind: "files", channelId: ch.id, channelName: ch.name }) } as MenuItem]),
      { kind: "sep" },
      { label: "Create sub-channel…", icon: FolderPlus, onClick: () => showDialog({ kind: "channel", mode: "create", parent: ch.id }) },
      { label: "Edit channel…", icon: Edit3, onClick: () => { actions.requestDescription(ch.id); showDialog({ kind: "channel", mode: "edit", channelId: ch.id }); } },
      {
        label: "Delete channel…", icon: Trash2, danger: true,
        onClick: () => showDialog({
          kind: "confirm", title: `Delete “${ch.name}”?`, danger: true, confirm: "Delete channel",
          body: "This cannot be undone. Sub-channels go with it.",
          checkbox: "Delete even if people are inside",
          onConfirm: (force) => actions.deleteChannel(ch.id, force),
        }),
      },
    ];
  };

  const rootMenu = (extra: MenuItem[] = []): MenuItem[] => [
    { label: "Create channel…", icon: FolderPlus, onClick: () => showDialog({ kind: "channel", mode: "create", parent: 0 }) },
    ...extra,
    { kind: "sep" },
    { label: "Disconnect", icon: LogOut, onClick: actions.disconnect },
  ];


  return { userMenu, channelMenu, rootMenu, selectionMenu, moveTo, selection };
}
