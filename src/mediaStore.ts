// What is known about each attachment this session: not fetched, on its way, here, or failed. Kept outside
// React state because progress arrives many times a second and only the matching card needs to redraw.

import { useSyncExternalStore } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { isTauri } from "./api";
import type { MediaEvent } from "./types";

export interface MediaEntry {
  state: "idle" | "loading" | "done" | "error";
  done: number;
  total: number;
  /** An address the web view can load the file from. */
  url?: string;
  message?: string;
}

const IDLE: MediaEntry = { state: "idle", done: 0, total: 0 };
const entries = new Map<string, MediaEntry>();
const listeners = new Set<() => void>();

function set(mid: string, e: MediaEntry) {
  entries.set(mid, e);
  listeners.forEach((l) => l());
}

function urlFor(path: string): string {
  if (/^(blob:|data:|https?:)/.test(path)) return path;
  return isTauri ? convertFileSrc(path) : path;
}

export function markDone(mid: string, path: string, size = 0) {
  set(mid, { state: "done", done: size, total: size, url: urlFor(path) });
}

export function markLoading(mid: string, total: number) {
  set(mid, { state: "loading", done: 0, total });
}

export function applyMediaEvent(ev: MediaEvent) {
  const prev = entries.get(ev.mid) ?? IDLE;
  switch (ev.state) {
    case "start":
      set(ev.mid, { state: "loading", done: 0, total: ev.total ?? prev.total });
      break;
    case "progress":
      set(ev.mid, { state: "loading", done: ev.done ?? prev.done, total: ev.total ?? prev.total });
      break;
    case "done":
      if (ev.path) markDone(ev.mid, ev.path, ev.total ?? prev.total);
      break;
    case "error":
      set(ev.mid, { state: "error", done: 0, total: prev.total, message: ev.message ?? "The transfer failed." });
      break;
  }
}

export function resetMedia(mid: string) {
  set(mid, IDLE);
}

export function useMedia(mid: string): MediaEntry {
  return useSyncExternalStore(
    (cb) => { listeners.add(cb); return () => { listeners.delete(cb); }; },
    () => entries.get(mid) ?? IDLE,
  );
}
