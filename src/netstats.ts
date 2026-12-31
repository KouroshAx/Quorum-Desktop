// Connection history lives outside React state, so sampling every two seconds
// does not re-render the whole interface.

import { useSyncExternalStore } from "react";

export interface NetSample {
  t: number;
  ping: number | null;
  lossIn: number | null;
  lossOut: number | null;
}

interface Snapshot {
  samples: NetSample[];
  ip: string | null;
}

const MAX_SAMPLES = 450; // 15 minutes at one sample every two seconds
let current: Snapshot = { samples: [], ip: null };
const subscribers = new Set<() => void>();

function set(next: Snapshot) {
  current = next;
  subscribers.forEach((cb) => cb());
}

// How often we ask the server for our own connection info. Each request is a few reliable commands in
// both directions, so it only runs fast while the graph panel is actually open.
export const IDLE_SAMPLE_SECS = 20;
export const FAST_SAMPLE_SECS = 3;
let fastSampling = false;
export function setFastSampling(on: boolean) { fastSampling = on; }
export function sampleEverySecs(): number { return fastSampling ? FAST_SAMPLE_SECS : IDLE_SAMPLE_SECS; }

export function pushSample(sample: NetSample, ip: string | null) {
  set({ samples: [...current.samples.slice(-(MAX_SAMPLES - 1)), sample], ip: ip ?? current.ip });
}

export function clearSamples() {
  if (current.samples.length || current.ip) set({ samples: [], ip: null });
}

export function useNetStats(): Snapshot {
  return useSyncExternalStore(
    (cb) => { subscribers.add(cb); return () => { subscribers.delete(cb); }; },
    () => current,
  );
}

/**
 * The server's loss figure covers a single second, and with few packets in that second one missing packet reads as
 * 30% or more. A rolling average is what "how is my connection" should be judged on.
 */
export function recentAverage(samples: NetSample[], secs = 60): { ping: number | null; lossIn: number | null; lossOut: number | null } {
  if (!samples.length) return { ping: null, lossIn: null, lossOut: null };
  const end = samples[samples.length - 1].t;
  const recent = samples.filter((s) => s.t >= end - secs * 1000);
  const avg = (key: "ping" | "lossIn" | "lossOut") => {
    const v = recent.map((s) => s[key]).filter((x): x is number => x !== null);
    return v.length ? v.reduce((a, b) => a + b, 0) / v.length : null;
  };
  return { ping: avg("ping"), lossIn: avg("lossIn"), lossOut: avg("lossOut") };
}

export type Quality = "good" | "ok" | "bad" | "none";

export function qualityOf(ping: number | null, lossIn: number | null, lossOut: number | null): Quality {
  if (ping === null) return "none";
  const loss = Math.max(lossIn ?? 0, lossOut ?? 0);
  if (ping >= 160 || loss >= 5) return "bad";
  if (ping >= 70 || loss >= 1.5) return "ok";
  return "good";
}
