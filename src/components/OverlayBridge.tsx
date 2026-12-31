// Lives in the main window. Opens/closes the voice overlay and keeps it fed with the people in your channel.
import { useEffect, useMemo, useRef } from "react";
import { isTauri } from "../api";
import { useApp } from "../store";
import { closeOverlay, openOverlay, OVERLAY_AVATARS, OVERLAY_EVENT, OVERLAY_READY } from "../overlayWindow";
import type { OverlayPayload } from "../overlayWindow";

export function OverlayBridge() {
  const { state, settings, avatarOf } = useApp();
  const snap = state.snap;
  const want = isTauri && settings.overlayEnabled && state.conn === "connected" && !!snap;

  const payload = useMemo<OverlayPayload>(() => {
    const members = (snap?.clients ?? [])
      .filter((c) => c.channel === snap?.ownChannel)
      .map((c) => ({
        id: c.id, name: c.name, talking: state.talking.has(c.id),
        mic: c.inputMuted, deaf: c.outputMuted, own: c.id === snap?.ownId,
      }))
      .sort((a, b) => a.name.localeCompare(b.name));
    return {
      cfg: {
        anchor: settings.overlayAnchor, scale: settings.overlayScale, opacity: settings.overlayOpacity,
        showSilent: settings.overlayShowSilent, icons: settings.overlayIcons,
      },
      members,
    };
  }, [snap, state.talking, settings.overlayAnchor, settings.overlayScale, settings.overlayOpacity, settings.overlayShowSilent, settings.overlayIcons]);

  // Profile pictures of the people in the channel, by member id.
  const avatars = useMemo(() => {
    const map: Record<number, string> = {};
    for (const c of snap?.clients ?? []) {
      if (c.channel !== snap?.ownChannel) continue;
      const src = avatarOf(c.name, c.id === snap?.ownId, c.uid);
      if (src) map[c.id] = src;
    }
    return map;
  }, [snap, avatarOf]);

  const latest = useRef(payload);
  latest.current = payload;
  const latestAvatars = useRef(avatars);
  latestAvatars.current = avatars;
  const sentAvatars = useRef<Record<number, string> | null>(null);

  useEffect(() => {
    if (want) void openOverlay(); else void closeOverlay();
  }, [want]);

  // Closing the main window must not leave the overlay behind.
  useEffect(() => () => { void closeOverlay(); }, []);

  // The overlay asks for the current state as soon as it is listening.
  useEffect(() => {
    if (!isTauri) return;
    let off: (() => void) | undefined;
    let dead = false;
    void (async () => {
      const { listen, emit } = await import("@tauri-apps/api/event");
      const un = await listen(OVERLAY_READY, () => {
        void emit(OVERLAY_EVENT, latest.current);
        sentAvatars.current = latestAvatars.current;
        void emit(OVERLAY_AVATARS, latestAvatars.current);
      });
      if (dead) un(); else off = un;
    })();
    return () => { dead = true; off?.(); };
  }, []);

  useEffect(() => {
    if (!want) return;
    void (async () => {
      const { emit } = await import("@tauri-apps/api/event");
      await emit(OVERLAY_EVENT, payload);
    })();
  }, [want, payload]);

  // Send pictures only when they actually changed.
  useEffect(() => {
    if (!want) { sentAvatars.current = null; return; }
    const prev = sentAvatars.current;
    const a = Object.keys(avatars);
    const same = prev && a.length === Object.keys(prev).length && a.every((k) => prev[Number(k)] === avatars[Number(k)]);
    if (same) return;
    sentAvatars.current = avatars;
    void (async () => {
      const { emit } = await import("@tauri-apps/api/event");
      await emit(OVERLAY_AVATARS, avatars);
    })();
  }, [want, avatars]);

  return null;
}
