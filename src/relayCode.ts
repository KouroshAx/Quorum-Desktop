// A "relay code" packs the relay setup (provider and its fields) into one line, so one person sets the relay up
// and the others just paste a single string. Older codes (Cloudflare only: {k, t}) still work.

import type { Settings } from "./types";

const PREFIX = "quorum-relay:";

export type RelayFields = Pick<
  Settings,
  "relayProvider" | "relayKeyId" | "relayToken" | "relayMeteredHost" | "relayMeteredKey" | "relayCustomUrl" | "relayCustomUser" | "relayCustomPass"
>;

function b64url(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let bin = "";
  bytes.forEach((b) => { bin += String.fromCharCode(b); });
  return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function unb64url(code: string): string {
  const b64 = code.replace(/-/g, "+").replace(/_/g, "/");
  const bin = atob(b64 + "=".repeat((4 - (b64.length % 4)) % 4));
  return new TextDecoder().decode(Uint8Array.from(bin, (c) => c.charCodeAt(0)));
}

export function makeRelayCode(f: RelayFields): string {
  let o: Record<string, string>;
  if (f.relayProvider === "metered") o = { p: "mt", h: f.relayMeteredHost.trim(), k: f.relayMeteredKey.trim() };
  else if (f.relayProvider === "custom") o = { p: "tu", u: f.relayCustomUrl.trim(), n: f.relayCustomUser.trim(), w: f.relayCustomPass };
  else o = { p: "cf", k: f.relayKeyId.trim(), t: f.relayToken.trim() };
  return PREFIX + b64url(JSON.stringify(o));
}

export function parseRelayCode(code: string): Partial<RelayFields> | null {
  const text = code.trim();
  if (!text.startsWith(PREFIX)) return null;
  try {
    const o = JSON.parse(unb64url(text.slice(PREFIX.length))) as Record<string, unknown>;
    const str = (v: unknown) => (typeof v === "string" ? v : "");
    if (o.p === "mt") {
      if (!str(o.h) || !str(o.k)) return null;
      return { relayProvider: "metered", relayMeteredHost: str(o.h), relayMeteredKey: str(o.k) };
    }
    if (o.p === "tu") {
      if (!str(o.u) || !str(o.n) || !str(o.w)) return null;
      return { relayProvider: "custom", relayCustomUrl: str(o.u), relayCustomUser: str(o.n), relayCustomPass: str(o.w) };
    }
    if (!str(o.k) || !str(o.t)) return null;
    return { relayProvider: "cloudflare", relayKeyId: str(o.k), relayToken: str(o.t) };
  } catch {
    return null;
  }
}
