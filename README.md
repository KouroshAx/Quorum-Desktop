<div align="center">
  <img src="src-tauri/icons/128x128.png" width="76" height="76" alt="Quorum icon">
  <h1>Quorum</h1>
  <p>A modern, unofficial TeamSpeak 3 desktop client built to replace bad UI.</p>
  <p>
    <a href="https://github.com/KouroshAx/Quorum-Desktop/releases/latest"><strong>Download latest release (Windows)</strong></a>
  </p>
  <p>
    <img src="https://img.shields.io/badge/version-0.1.21%20Alpha-82acd9?style=flat-square" alt="Version 0.1.21 Alpha">
    <img src="https://img.shields.io/badge/platform-Windows%2010%2F11-334155?style=flat-square" alt="Platform Windows 10/11">
    <img src="https://img.shields.io/badge/built%20with-Tauri%202%20%C2%B7%20Rust%20%C2%B7%20React-4fc08d?style=flat-square" alt="Built with Tauri 2, Rust, and React">
  </p>
</div>

<img src="docs/screenshots/main.png" alt="Quorum desktop client: channel tree with avatars, chat with replies, code blocks, spoilers, jumbo emojis, and persistent poke pill">

---

## What is Quorum?

Quorum is a lightweight TeamSpeak 3 client built with **Tauri 2 (Rust)** and **React/TypeScript**. No account, no ads, no tracking — your identities, settings, bookmarks, friends, and chat history stay entirely on your machine.

**Status:** `0.1.21 Alpha` — actively developed personal project. See [CHANGELOG.md](CHANGELOG.md) for the full version history. For troubleshooting, check the in-app log under **Settings › Diagnostics**.

## Highlights

| | |
| :--- | :--- |
| **Voice** | VAD, push-to-talk, always-on, whispering, global hotkeys, RNNoise suppression, AGC, WebRTC AEC3 echo cancellation, and two-track WAV recording. |
| **Screen sharing** | Peer-to-peer H.264 screen & window sharing (Windows hosts, hardware encoder first) with system audio and TURN relay fallback (UDP, TCP, or TLS). |
| **Chat & media** | Replies, pins, search (`Ctrl+F`), Markdown/BBCode, spoilers, code blocks, `@mention` & `:emoji:` autocomplete, full emoji picker, persistent poke pill, P2P file attachments, and voice messages. |
| **Channels & files** | Channel search, spacer handling, drag-and-drop user moving, server avatars, channel file browser, and a server history tab. |
| **Overlay & themes** | Click-through always-on-top voice overlay (hidden from Alt+Tab and Windows docks), custom title bar, four styles (Classic, Glass, Terminal, Paper), and Classic/Arcade + optional local TS3 voice packs (from your own TS3 install). |
| **Connecting & friends** | Saved servers with icons, multiple identities (import/export/upgrade), auto-reconnect & channel rejoin, connection graph, and a local friends list with offline unfriending. |

## Settings & Themes

<table>
  <tr>
    <td><img src="docs/screenshots/settings-audio.png" alt="Quorum Audio settings: push-to-talk, voice activation, noise suppression, echo cancellation, and AGC"></td>
    <td><img src="docs/screenshots/settings-appearance.png" alt="Quorum Appearance settings: Classic, Glass, Terminal, and Paper styles with Glass colour palettes and surface options"></td>
  </tr>
</table>

## Known limitations

- **Screen sharing host is Windows-only.** Watching works across platforms, and viewers must be in the same channel (up to 4 viewers).
- **Peer-to-peer attachments and voice messages.** Files go directly between clients (or via the configured TURN relay), never through the TeamSpeak server, so a file can only be fetched while its sender is online in Quorum.
- **Overlay** works over windowed and borderless games, not exclusive fullscreen.
- **No myTeamSpeak features** and **no auto-updater**. Updates are installed by running a newer installer over the old one (keep the same app identifier so local data persists).
- **Hotkeys** are keyboard-only (no mouse buttons). Audio devices must support **48 kHz**.
- **No license-verification handling:** unlicensed self-hosted servers use TeamSpeak's default license, which the handshake accepts as is.
- **Relay credentials** are stored in plain text in local storage.

## Building from source

For ready-to-use Windows installers, grab the latest `.exe` (NSIS) or `.msi` from [GitHub Releases](https://github.com/KouroshAx/Quorum-Desktop/releases/latest). Quorum targets **Windows 10/11** (WebView2 is preinstalled).

```bash
npm install
npm run tauri dev        # full desktop app
npm run dev              # UI only in a browser, with a demo mock server
npm run build            # type-check and bundle frontend
npm run tauri build      # release installer
```

The first Rust build downloads `tsclientlib` from git and takes several minutes.

<details>
<summary>Platform prerequisites & vendored crate notes</summary>

- **All platforms:** Node 18+ and a recent stable Rust toolchain ([rustup.rs](https://rustup.rs))
- **Windows:** WebView2 (preinstalled on Win 10/11), MSVC Build Tools, CMake (for `libopus`)
- **Linux:** `libasound2-dev libopus-dev libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev pkg-config build-essential libssl-dev`
- **macOS:** Xcode command line tools, CMake

> Keep `src-tauri/vendor/` intact — it holds patched copies of `ts-bookkeeping` and `tsclientlib` (millisecond chat timestamps, poke handling, file-transfer `0.0.0.0` fallback, and raw kick/ban messages). See [src-tauri/vendor/README.md](src-tauri/vendor/README.md).

</details>

## Credits

Built with **tsclientlib / tsproto** (ReSpeak), **Tauri**, **React & Vite**, **Opus**, **RNNoise (`nnnoiseless`)**, **WebRTC AEC3 (`aec3`)**, **str0m**, **cpal**, **Lucide**, and **Figtree**.

## License

[GNU General Public License v3.0](LICENSE). You're welcome to fork Quorum, modify it, and share your version, as long as you share its source code under the same license.

The **Quorum** name and icon are mine — if you publish a modified version, please give it a different name and icon so nobody mistakes it for Quorum.

Quorum isn't affiliated with or endorsed by TeamSpeak Systems GmbH. TeamSpeak is their trademark.
