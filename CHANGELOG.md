# Changelog

All notable changes to **Quorum Desktop** are documented here.

## [0.1.21] — 2026-12-27
- Hide the `Quorum overlay` window from third-party Windows docks (e.g. RustyFiles Dock) and Alt+Tab using `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`.

## [0.1.20] — 2026-12-12
- Added a dedicated **Friends** manager modal with search, online filtering, and offline unfriending.
- Deafening now also mutes the microphone (and unmuting the mic while deafened undeafens).
- Upgraded chat with replies, pinned messages, in-chat search (`Ctrl+F`), Markdown & BBCode formatting, spoilers, code blocks with Copy, `@mention` and `:emoji:` autocomplete, enlarged & jumbo emojis, and a full base Unicode emoji catalog.
- Fixed the connect sound being interrupted by initial channel-member join sounds.

## [0.1.19] — 2026-12-12
- Fixed server avatar uploads by trying `/avatar` first and falling back to `/avatar_<uid>` with clear timeouts and error toasts.

## [0.1.18] — 2026-12-10
- Mapped TeamSpeak 3 voice soundpack events accurately to channel-member actions (connect/disconnect/move/kick/ban vs. own events).
- Silenced all non-deafen sounds while deafened.
- Fixed Chat always opening scrolled to the latest messages without fighting manual scroll-up.

## [0.1.17] — 2026-12-09
- Made the in-app poke popup pill persistent until clicked or dismissed, with unread count badge and avatar.
- Added a distinct poke sound across all packs.
- Bundled TeamSpeak 3 **Female** and **Male** voice soundpacks.

## [0.1.16] — 2026-12-06
- Added **TCP and TLS** support for TURN relays when UDP is blocked, remembering the last working transport.

## [0.1.15] — 2026-12-05
- Surface sender-side attachment transfer failure reasons directly on the chat card.

## [0.1.14] — 2026-12-05
- Added peer-to-peer **chat attachments** (images, video, audio, files up to 512 MB via button, paste, or drag-and-drop) and **voice messages** (up to 5 minutes).
- Screenshare latency refinements and cleaner screen-sharing settings UI.

## [0.1.13] — 2026-12-01
- Made TURN relay provider-neutral: **Metered Open Relay**, **Cloudflare Realtime TURN**, and **custom TURN servers**.
- Increased local ICE candidate limit to 12 for virtual LAN adapters.

## [0.1.12] — 2026-11-30
- Added TURN relay fallback for screensharing (Cloudflare TURN) with **Settings › Screen sharing**, relay test, and shareable relay codes.

## [0.1.11] — 2026-11-29
- Added native peer-to-peer **screensharing** (Windows hosts, hardware H.264 first, system audio exclusion, up to 4 viewers per channel, WebCodecs viewer).

## [0.1.10] — 2026-11-28
- Added **Echo cancellation** powered by WebRTC AEC3 (`aec3`) with WASAPI loopback system-audio reference.

## [0.1.9] — 2026-11-18
- Fixed clipped speaking ring and glow in Glass mode when sheen is enabled.

## [0.1.8] — 2026-11-17
- Fixed clipped selection outline and rough image corners on the server rail.

## [0.1.7] — 2026-11-16
- Added **Subscribe to all channels** setting, rolling 1-minute connection quality/loss averages, and ignored unsubscribe removals in server history.

## [0.1.6] — 2026-11-15
- Reduced idle connection-info polling from 3 s to 20 s (3 s only when the graph panel is open) and stopped sending unused `servernotifyregister` commands.

## [0.1.5] — 2026-11-15
- Added engine stall watchdog logging to Diagnostics.

## [0.1.4] — 2026-11-14
- Visual cleanup pass: flatter list-style channel tree, unified design tokens, dock strip, history tabs and time column fix, steel-blue accent, hover scrollbars, clearer record icon, and **Dim spacer decorations** setting.

## [0.1.3] — 2026-11-14
- Moved the voice overlay toggle to the custom title bar with a picture-in-picture icon.

## [0.1.2] — 2026-11-13
- Improved drag-and-drop target outlines across all channel types (including spacers) and themes.

## [0.1.1] — 2026-11-13
- Fixed chat message overlap/gap issue, softened Classic PM/poke sound, and removed the "Kicks & bans" history filter chip.

## [0.1.0] — 2026-11-13
- Initial milestone: voice, chat, channel tree, drag-and-drop moving, custom title bar, click-through voice overlay, file browser, friends list, notifications, auto-reconnect, Classic/Arcade soundpacks, server history, four visual styles (Classic, Glass, Terminal, Paper), and command palette (`Ctrl+K`).
