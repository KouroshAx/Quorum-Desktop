// Local friends, keyed by TeamSpeak unique ID so they work across servers.
// Shared module-level cache + listener set so every hook instance stays in sync.
import { useEffect, useState } from "react";

export interface Friend { uid: string; name: string; addedAt: number; note?: string }

const KEY = "quorum.friends.v1";

function load(): Record<string, Friend> {
  try {
    const raw = localStorage.getItem(KEY);
    return raw ? (JSON.parse(raw) as Record<string, Friend>) : {};
  } catch { return {}; }
}

let cache: Record<string, Friend> | null = null;
const listeners = new Set<() => void>();
function read(): Record<string, Friend> {
  if (!cache) cache = load();
  return cache;
}
function write(next: Record<string, Friend>) {
  cache = next;
  try { localStorage.setItem(KEY, JSON.stringify(next)); } catch { /* ignore */ }
  listeners.forEach((l) => l());
}

export function useFriends() {
  const [, tick] = useState(0);
  useEffect(() => {
    const fn = () => tick((x) => x + 1);
    listeners.add(fn);
    return () => { listeners.delete(fn); };
  }, []);
  const friends = read();
  const isFriend = (uid?: string | null) => !!uid && !!friends[uid];
  const toggleFriend = (uid: string, name: string) => {
    const cur = { ...read() };
    if (cur[uid]) delete cur[uid];
    else cur[uid] = { uid, name, addedAt: Date.now() };
    write(cur);
  };
  const removeFriend = (uid: string) => {
    const cur = { ...read() };
    if (!cur[uid]) return;
    delete cur[uid];
    write(cur);
  };
  return { friends: Object.values(friends), isFriend, toggleFriend, removeFriend };
}
