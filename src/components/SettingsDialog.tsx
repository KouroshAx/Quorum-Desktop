import { useEffect, useState } from "react";
import { useApp } from "../store";
import type { AccentId, Settings, StyleId, ThemeChoice, VoiceMode } from "../types";
import { acceleratorFromEvent, fileToAvatar, prettyAccelerator } from "../util";
import { Avatar } from "./Avatar";
import { clearSoundCache, isTs3Pack, playSound, SOUND_PACKS } from "../sounds";
import type { SoundPack } from "../sounds";
import { makeRelayCode, parseRelayCode } from "../relayCode";
import { Modal } from "./Modal";
import { APP_AUTHOR, APP_NAME, APP_TAGLINE, APP_VERSION, CREDITS } from "../about";
import { IdentityManager } from "./IdentityManager";
import { Diagnostics } from "./Diagnostics";
import { GlassOptions } from "./GlassOptions";

type Section = "profile" | "audio" | "keys" | "identity" | "look" | "sounds" | "overlay" | "sharing" | "diagnostics" | "about";
type KeyField = "pttKey" | "whisperKey" | "toggleMicKey" | "toggleSpeakersKey";

const STYLES: Array<{ id: StyleId; label: string; hint: string }> = [
  { id: "classic", label: "Classic", hint: "Clean and dark or light" },
  { id: "glass", label: "Glass", hint: "Frosted panels, moving colour" },
  { id: "terminal", label: "Terminal", hint: "Monospace, square, phosphor" },
  { id: "paper", label: "Paper", hint: "Warm, calm, serif headings" },
];

const ACCENTS: Array<{ id: AccentId; label: string; color: string }> = [
  { id: "indigo", label: "Blue", color: "#82acd9" }, { id: "ember", label: "Ember", color: "#ff8a5b" },
  { id: "rose", label: "Rose", color: "#ff7eb6" }, { id: "forest", label: "Forest", color: "#62d394" },
  { id: "ocean", label: "Ocean", color: "#4cc9f0" }, { id: "violet", label: "Violet", color: "#b388ff" },
  { id: "mono", label: "Mono", color: "#d7dde6" },
];

function useMicLevel(active: boolean) {
  const { actions } = useApp();
  const [level, setLevel] = useState(0);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!active) return;
    let stop = false;
    const tick = async () => {
      try {
        const api = await actions.api();
        const [l, o] = await api.getInputLevel();
        if (!stop) { setLevel(l); setOpen(o); }
      } catch { /* ignore */ }
    };
    const id = window.setInterval(tick, 80);
    return () => { stop = true; window.clearInterval(id); };
  }, [active, actions]);
  return { level, open };
}

function SoundsSettings() {
  const { settings, actions } = useApp();
  const [draft, setDraft] = useState(settings.ts3Path);
  const [probe, setProbe] = useState<{ ok: boolean; msg: string } | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => { setDraft(settings.ts3Path); }, [settings.ts3Path]);

  const checkFolder = async (folder: string, playSample?: SoundPack) => {
    setBusy(true);
    setProbe(null);
    try {
      const api = await actions.api();
      const res = await api.ts3SoundProbe(folder);
      if (res.female || res.male) {
        clearSoundCache();
        setDraft(res.path);
        actions.updateSettings({ ts3Path: res.path });
        const found = res.female && res.male ? "Female & Male" : res.female ? "Female" : "Male";
        setProbe({ ok: true, msg: `Found: ${found}` });
        if (playSample) playSound("join", settings.soundVolume, playSample, res.path);
      } else {
        setProbe({
          ok: false,
          msg: folder.trim()
            ? "No TeamSpeak 3 voice packs found in that folder."
            : "TeamSpeak 3 installation not found automatically — enter its folder path above.",
        });
      }
    } catch (e) {
      setProbe({ ok: false, msg: String(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="form">
      <label className="check">
        <input type="checkbox" checked={settings.sounds} onChange={(e) => actions.updateSettings({ sounds: e.target.checked })} />
        Play interface sounds
      </label>
      <label className="check">
        <input type="checkbox" checked={settings.notifications} onChange={(e) => actions.updateSettings({ notifications: e.target.checked })} />
        Show system notifications for pokes and private messages
      </label>
      <label className="slider-row">
        <span>Sound volume <output>{Math.round(settings.soundVolume * 100)}%</output></span>
        <input type="range" min={0} max={1} step={0.05} value={settings.soundVolume} disabled={!settings.sounds}
          onChange={(e) => actions.updateSettings({ soundVolume: Number(e.target.value) })} />
      </label>
      <label>
        Sound pack
        <select value={settings.soundPack} disabled={!settings.sounds}
          onChange={(e) => {
            const pack = e.target.value as SoundPack;
            actions.updateSettings({ soundPack: pack });
            if (isTs3Pack(pack) && !settings.ts3Path.trim()) {
              void checkFolder("", pack);
            } else {
              playSound("join", settings.soundVolume, pack, settings.ts3Path);
            }
          }}>
          {SOUND_PACKS.map((p) => <option key={p.id} value={p.id}>{p.label} — {p.hint}</option>)}
        </select>
      </label>
      {isTs3Pack(settings.soundPack) && (
        <div className="form" style={{ gap: 8 }}>
          <label>
            TeamSpeak 3 installation folder
            <input
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              placeholder="C:\Program Files\TeamSpeak 3 Client"
              disabled={!settings.sounds || busy}
            />
          </label>
          <div className="row" style={{ gap: 8 }}>
            <button type="button" className="btn ghost" disabled={!settings.sounds || busy} onClick={() => void checkFolder(draft, settings.soundPack)}>
              Use folder
            </button>
            <button type="button" className="btn ghost" disabled={!settings.sounds || busy} onClick={() => void checkFolder("", settings.soundPack)}>
              Auto-detect
            </button>
          </div>
          {probe && <p className="hint" style={probe.ok ? { color: "var(--speak)" } : { color: "var(--danger)" }}>{probe.msg}</p>}
        </div>
      )}
      <div className="sound-tests">
        {(["join", "leave", "timeout", "message", "pm", "poke", "mute", "unmute", "deafen", "undeafen", "connect", "disconnect", "switch", "kick", "ban"] as const).map((n) => (
          <button key={n} className="btn ghost" disabled={!settings.sounds} onClick={() => playSound(n, settings.soundVolume, settings.soundPack, settings.ts3Path)}>
            {n === "pm" ? "Private message" : n === "timeout" ? "Timed out" : n[0].toUpperCase() + n.slice(1)}
          </button>
        ))}
      </div>
      <p className="hint">Sounds play when someone joins, leaves or times out of your channel, is kicked or banned, when you get a message or poke, and when you mute, deafen, connect or disconnect.</p>
    </div>
  );
}

function SharingSettings() {
  const { settings, actions } = useApp();
  const [testing, setTesting] = useState(false);
  const [result, setResult] = useState<{ ok: boolean; message: string } | null>(null);
  const [pasted, setPasted] = useState("");
  const [note, setNote] = useState<string | null>(null);
  const p = settings.relayProvider;
  const filled = (v: string) => v.trim() !== "";
  const configured =
    p === "cloudflare" ? filled(settings.relayKeyId) && filled(settings.relayToken)
    : p === "metered" ? filled(settings.relayMeteredHost) && filled(settings.relayMeteredKey)
    : filled(settings.relayCustomUrl) && filled(settings.relayCustomUser) && filled(settings.relayCustomPass);

  const test = async () => {
    setTesting(true);
    setResult(null);
    try {
      const api = await actions.api();
      setResult(await api.relayTest());
    } catch (e) {
      setResult({ ok: false, message: String(e) });
    } finally {
      setTesting(false);
    }
  };
  const copyCode = async () => {
    try {
      await navigator.clipboard.writeText(makeRelayCode(settings));
      setNote("Relay code copied.");
    } catch {
      setNote("Could not copy. Select and copy the fields by hand instead.");
    }
  };
  const applyPasted = (text: string) => {
    setPasted(text);
    const parsed = parseRelayCode(text);
    if (parsed) {
      actions.updateSettings(parsed);
      setPasted("");
      setNote("Relay set up from the code.");
      setResult(null);
    }
  };

  return (
    <div className="form">
      <label>
        Relay service
        <select value={p} onChange={(e) => { actions.updateSettings({ relayProvider: e.target.value as "cloudflare" | "metered" | "custom" }); setResult(null); }}>
          <option value="metered">Metered Open Relay</option>
          <option value="cloudflare">Cloudflare Realtime TURN</option>
          <option value="custom">Another TURN server</option>
        </select>
      </label>

      {p === "metered" && (
        <>
          <label>
            Metered app address
            <input value={settings.relayMeteredHost} onChange={(e) => actions.updateSettings({ relayMeteredHost: e.target.value })} placeholder="myapp.metered.live" spellCheck={false} autoComplete="off" />
          </label>
          <label>
            Metered API key
            <input type="password" value={settings.relayMeteredKey} onChange={(e) => actions.updateSettings({ relayMeteredKey: e.target.value })} spellCheck={false} autoComplete="off" />
          </label>
        </>
      )}
      {p === "cloudflare" && (
        <>
          <label>
            TURN key ID
            <input value={settings.relayKeyId} onChange={(e) => actions.updateSettings({ relayKeyId: e.target.value })} spellCheck={false} autoComplete="off" />
          </label>
          <label>
            TURN key API token
            <input type="password" value={settings.relayToken} onChange={(e) => actions.updateSettings({ relayToken: e.target.value })} spellCheck={false} autoComplete="off" />
          </label>
        </>
      )}
      {p === "custom" && (
        <>
          <label>
            TURN address
            <input value={settings.relayCustomUrl} onChange={(e) => actions.updateSettings({ relayCustomUrl: e.target.value })} placeholder="turn:relay.example.com:3478" spellCheck={false} autoComplete="off" />
          </label>
          <label>
            Username
            <input value={settings.relayCustomUser} onChange={(e) => actions.updateSettings({ relayCustomUser: e.target.value })} spellCheck={false} autoComplete="off" />
          </label>
          <label>
            Password
            <input type="password" value={settings.relayCustomPass} onChange={(e) => actions.updateSettings({ relayCustomPass: e.target.value })} spellCheck={false} autoComplete="off" />
          </label>
        </>
      )}

      <label>
        Use the relay
        <select value={settings.relayMode} onChange={(e) => actions.updateSettings({ relayMode: e.target.value as "off" | "auto" | "always" })}>
          <option value="auto">Only when a direct connection fails</option>
          <option value="always">Always</option>
          <option value="off">Never</option>
        </select>
      </label>

      <label className="check">
        <input type="checkbox" checked={settings.mediaAuto} onChange={(e) => actions.updateSettings({ mediaAuto: e.target.checked })} />
        Download pictures and voice messages automatically
      </label>

      <div className="form-actions">
        <button className="btn" onClick={test} disabled={!configured || testing}>{testing ? "Testing…" : "Test relay"}</button>
        <button className="btn ghost" onClick={copyCode} disabled={!configured}>Copy relay code</button>
      </div>
      {result && <p className={`hint${result.ok ? "" : " error"}`} role="status">{result.message}</p>}

      <label>
        Have a relay code from a friend?
        <input value={pasted} placeholder="Paste it here" onChange={(e) => applyPasted(e.target.value)} spellCheck={false} autoComplete="off" />
      </label>
      {note && <p className="hint" role="status">{note}</p>}
    </div>
  );
}

export function SettingsDialog({ onClose }: { onClose: () => void }) {
  const { settings, devices, state, echo, actions } = useApp();
  const [section, setSection] = useState<Section>("audio");
  const [capturing, setCapturing] = useState<KeyField | null>(null);
  const { level, open } = useMicLevel(section === "audio");

  useEffect(() => {
    if (!capturing) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.code === "Escape") { setCapturing(null); return; }
      if (e.code === "Backspace" || e.code === "Delete") { actions.updateSettings({ [capturing]: "" }); setCapturing(null); return; }
      const acc = acceleratorFromEvent(e);
      if (acc) { actions.updateSettings({ [capturing]: acc }); setCapturing(null); }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [capturing, actions]);

  const modes: Array<{ id: VoiceMode; label: string; hint: string }> = [
    { id: "ptt", label: "Push to talk", hint: "Transmit only while the key is held" },
    { id: "vad", label: "Voice activation", hint: "Transmit when you speak above the threshold" },
    { id: "always", label: "Always on", hint: "Transmit continuously" },
  ];
  const themes: Array<{ id: ThemeChoice; label: string }> = [
    { id: "dark", label: "Dark" }, { id: "light", label: "Light" }, { id: "system", label: "Match system" },
  ];

  return (
    <Modal title="Settings" onClose={onClose} wide>
      <div className="settings">
        <nav className="settings-nav">
          {(["profile", "audio", "keys", "identity", "sounds", "overlay", "sharing", "look", "diagnostics", "about"] as Section[]).map((s) => (
            <button key={s} className={section === s ? "active" : ""} onClick={() => setSection(s)}>
              {({ profile: "Profile", audio: "Audio", keys: "Hotkeys", identity: "Identities", sounds: "Sounds", overlay: "Overlay", sharing: "Screen sharing", look: "Appearance", diagnostics: "Diagnostics", about: "About" } as Record<Section, string>)[s]}
            </button>
          ))}
        </nav>

        {/* Keyed by the tab, so the panel remounts and its entrance animation replays on every switch. */}
        <div className="settings-body" key={section}>
          {section === "profile" && (
            <div className="form">
              <label>
                Nickname
                <input value={settings.nickname} onChange={(e) => actions.updateSettings({ nickname: e.target.value })} placeholder="How others see you" />
              </label>
              <div className="avatar-edit">
                <Avatar name={settings.nickname || "You"} isOwn />
                <div>
                  <label className="btn ghost file-btn">
                    Choose picture
                    <input type="file" accept="image/*" hidden onChange={async (e) => {
                      const f = e.target.files?.[0];
                      e.target.value = "";
                      if (!f) return;
                      try { actions.updateSettings({ avatar: await fileToAvatar(f, 256) }); } catch (err) { actions.toast(String(err)); }
                    }} />
                  </label>
                  {settings.avatar && <button className="btn ghost" onClick={() => actions.updateSettings({ avatar: "" })}>Remove</button>}
                  <p className="hint">Your picture is uploaded to the server as your avatar, so everyone on it sees it, including people using other TeamSpeak clients.</p>
                </div>
              </div>
              <label className="check">
                <input type="checkbox" checked={settings.autoReconnect} onChange={(e) => actions.updateSettings({ autoReconnect: e.target.checked })} />
                Reconnect automatically if the connection drops
              </label>
              <label className="check">
                <input type="checkbox" checked={settings.subscribeAll} onChange={(e) => actions.updateSettings({ subscribeAll: e.target.checked })} />
                See everyone on the server (subscribe to all channels)
              </label>
              <p className="hint">
                Your identity (the key servers use to recognise you) is created on first connect and kept in the app data folder as
                <code> identity.json</code>. Back it up if you want to keep your server groups on another machine.
              </p>
            </div>
          )}

          {section === "audio" && (
            <div className="form">
              {(state.audioErrors.input || state.audioErrors.output) && (
                <div className="notice" role="alert">
                  {state.audioErrors.input && <p>Microphone: {state.audioErrors.input}</p>}
                  {state.audioErrors.output && <p>Speakers: {state.audioErrors.output}</p>}
                </div>
              )}
              <div className="form-row">
                <label>
                  Microphone
                  <select value={settings.inputDevice} onChange={(e) => actions.updateSettings({ inputDevice: e.target.value })}>
                    <option value="">System default</option>
                    {devices.inputs.map((d) => <option key={d} value={d}>{d}</option>)}
                  </select>
                </label>
                <label>
                  Speakers
                  <select value={settings.outputDevice} onChange={(e) => actions.updateSettings({ outputDevice: e.target.value })}>
                    <option value="">System default</option>
                    {devices.outputs.map((d) => <option key={d} value={d}>{d}</option>)}
                  </select>
                </label>
              </div>

              <fieldset className="modes">
                <legend>How your voice is sent</legend>
                {modes.map((m) => (
                  <label key={m.id} className={`mode${settings.voiceMode === m.id ? " active" : ""}`}>
                    <input type="radio" name="mode" checked={settings.voiceMode === m.id} onChange={() => actions.updateSettings({ voiceMode: m.id })} />
                    <span><strong>{m.label}</strong><small>{m.hint}</small></span>
                  </label>
                ))}
              </fieldset>

              {settings.voiceMode === "ptt" && <p className="hint">Set your push-to-talk key under Hotkeys.</p>}

              <div className="meter-block">
                <div className="meter" aria-label="Microphone level">
                  <div className={`meter-fill${open ? " open" : ""}`} style={{ width: `${Math.min(100, level * 300)}%` }} />
                  {settings.voiceMode === "vad" && (
                    <div className="meter-threshold" style={{ left: `${Math.min(100, settings.vadThreshold * 300)}%` }} />
                  )}
                </div>
                {settings.voiceMode === "vad" && (
                  <label className="slider-row">
                    <span>Activation threshold</span>
                    <input type="range" min={0.005} max={0.3} step={0.005} value={settings.vadThreshold}
                      onChange={(e) => actions.updateSettings({ vadThreshold: Number(e.target.value) })} />
                  </label>
                )}
              </div>

              <label className="slider-row">
                <span>Microphone gain <output>{Math.round(settings.inputGain * 100)}%</output></span>
                <input type="range" min={0} max={3} step={0.05} value={settings.inputGain}
                  onChange={(e) => actions.updateSettings({ inputGain: Number(e.target.value) })} />
              </label>
              <label className="slider-row">
                <span>Master volume <output>{Math.round(settings.outputGain * 100)}%</output></span>
                <input type="range" min={0} max={2} step={0.05} value={settings.outputGain}
                  onChange={(e) => actions.updateSettings({ outputGain: Number(e.target.value) })} />
              </label>
              <label className="check">
                <input type="checkbox" checked={settings.noiseSuppression} onChange={(e) => actions.updateSettings({ noiseSuppression: e.target.checked })} />
                Noise suppression (removes keyboard, fan and background noise)
              </label>
              <label className="check">
                <input type="checkbox" checked={settings.echoCancellation} onChange={(e) => actions.updateSettings({ echoCancellation: e.target.checked })} />
                Echo cancellation (stops others hearing your speakers, and your game, through your microphone)
              </label>
              {settings.echoCancellation && (
                <p className="hint">
                  {echo.state === "system" && "Cancelling everything your speakers play: voices and game audio. This follows the output device chosen above."}
                  {echo.state === "voices" && `Cancelling Quorum's voices only. Game audio cannot be cancelled here${echo.message ? ` (${echo.message})` : ""}.`}
                  {echo.state === "off" && "Starting…"}
                  {" "}Headphones avoid echo completely and sound best; use this when you have to use speakers.
                </p>
              )}
              <label className="check">
                <input type="checkbox" checked={settings.autoGain} onChange={(e) => actions.updateSettings({ autoGain: e.target.checked })} />
                Automatic gain control (keeps your volume steady)
              </label>
              <button className="btn ghost" onClick={actions.refreshDevices}>Rescan audio devices</button>
            </div>
          )}

          {section === "keys" && (
            <div className="form">
              <p className="hint"><kbd>Ctrl</kbd> + <kbd>K</kbd> opens the command palette anywhere in the app to jump to a channel or person.</p>
              <p className="hint">Global hotkeys work while Quorum is in the background. Press Esc to cancel or Backspace to clear a key. A key used here is taken from other apps while Quorum runs.</p>
              {([
                ["pttKey", "Push to talk", "Hold to transmit (in push-to-talk mode)"],
                ["whisperKey", "Whisper", "Hold to talk to your whisper targets only. Pick targets by right-clicking a user or channel."],
                ["toggleMicKey", "Toggle microphone", "Mute or unmute your microphone"],
                ["toggleSpeakersKey", "Toggle speakers", "Mute or unmute everything you hear"],
              ] as Array<[KeyField, string, string]>).map(([field, label, hint]) => (
                <div className="ptt-row" key={field}>
                  <span>{label}<small className="hint block">{hint}</small></span>
                  <button className={`keycap${capturing === field ? " capturing" : ""}`} onClick={() => setCapturing(field)}>
                    {capturing === field ? "Press a key…" : prettyAccelerator(settings[field])}
                  </button>
                </div>
              ))}
            </div>
          )}

          {section === "identity" && <IdentityManager />}

          {section === "diagnostics" && <Diagnostics />}

          {section === "about" && (
            <div className="about">
              <div className="about-hero">
                <span className="about-logo" aria-hidden />
                <div>
                  <h3>{APP_NAME}</h3>
                  <p className="about-tagline">{APP_TAGLINE}</p>
                </div>
              </div>
              <dl className="info about-info">
                <div className="info-row"><dt>Version</dt><dd>{APP_VERSION}</dd></div>
                <div className="info-row"><dt>Author</dt><dd>{APP_AUTHOR}</dd></div>
                <div className="info-row"><dt>Protocol</dt><dd>TeamSpeak 3 (unofficial client)</dd></div>
                <div className="info-row"><dt>Built with</dt><dd>Tauri 2, Rust and React</dd></div>
              </dl>
              <h4>Credits</h4>
              <ul className="credits">
                {CREDITS.map((c) => <li key={c.name}><strong>{c.name}</strong><span>{c.role}</span></li>)}
              </ul>
              <p className="hint">
                {APP_NAME} is an independent project for personal use. It is not made by, affiliated with or endorsed by TeamSpeak
                Systems GmbH. “TeamSpeak” is a trademark of its owner.
              </p>
            </div>
          )}

          {section === "overlay" && (
            <div className="form">
              <label className="check">
                <input type="checkbox" checked={settings.overlayEnabled} onChange={(e) => actions.updateSettings({ overlayEnabled: e.target.checked })} />
                Show the voice overlay while connected
              </label>
              <label>
                Position
                <select value={settings.overlayAnchor} onChange={(e) => actions.updateSettings({ overlayAnchor: e.target.value as Settings["overlayAnchor"] })}>
                  <option value="tl">Top left</option>
                  <option value="tr">Top right</option>
                  <option value="bl">Bottom left</option>
                  <option value="br">Bottom right</option>
                </select>
              </label>
              <label className="slider-row">
                <span>Size <output>{Math.round(settings.overlayScale * 100)}%</output></span>
                <input type="range" min={0.8} max={1.6} step={0.1} value={settings.overlayScale}
                  onChange={(e) => actions.updateSettings({ overlayScale: Number(e.target.value) })} />
              </label>
              <label className="slider-row">
                <span>Opacity <output>{Math.round(settings.overlayOpacity * 100)}%</output></span>
                <input type="range" min={0.3} max={1} step={0.05} value={settings.overlayOpacity}
                  onChange={(e) => actions.updateSettings({ overlayOpacity: Number(e.target.value) })} />
              </label>
              <label className="check">
                <input type="checkbox" checked={settings.overlayShowSilent} onChange={(e) => actions.updateSettings({ overlayShowSilent: e.target.checked })} />
                Show people who aren’t talking (dimmed)
              </label>
              <label className="check">
                <input type="checkbox" checked={settings.overlayIcons} onChange={(e) => actions.updateSettings({ overlayIcons: e.target.checked })} />
                Show microphone-muted and deafened icons
              </label>
            </div>
          )}

          {section === "sounds" && <SoundsSettings />}

          {section === "sharing" && <SharingSettings />}

          {section === "look" && (
            <div className="form">
              <fieldset className="modes">
                <legend>Visual style</legend>
                <div className="style-grid">
                  {STYLES.map((st) => (
                    <button key={st.id} className={`style-card${settings.style === st.id ? " active" : ""}`} aria-pressed={settings.style === st.id}
                      onClick={() => actions.updateSettings({ style: st.id })}>
                      <span className={`preview ${st.id}`} aria-hidden />
                      <span><strong>{st.label}</strong><small>{st.hint}</small></span>
                    </button>
                  ))}
                </div>
                {(settings.style === "terminal" || settings.style === "paper") && (
                  <p className="hint">{settings.style === "terminal" ? "Terminal" : "Paper"} uses its own {settings.style === "terminal" ? "dark" : "light"} palette, so the theme choice below is ignored.</p>
                )}
              </fieldset>

              {settings.style === "glass" && <GlassOptions />}

              <label className="check">
                <input type="checkbox" checked={settings.performance} onChange={(e) => actions.updateSettings({ performance: e.target.checked })} />
                <span>
                  <strong>Performance mode</strong>
                  <small className="hint block">Turns off animations, blur, shadows and the moving background, and redraws the channel list less often. Best while gaming on a weaker PC.</small>
                </span>
              </label>

              <label className="slider-row">
                <span>Interface scale <output>{Math.round(settings.uiScale * 100)}%</output></span>
                <input type="range" min={0.75} max={1.75} step={0.05} value={settings.uiScale}
                  onChange={(e) => actions.updateSettings({ uiScale: Number(e.target.value) })} />
              </label>
              <label className="slider-row">
                <span>Text size <output>{Math.round(settings.fontScale * 100)}%</output></span>
                <input type="range" min={0.85} max={1.7} step={0.05} value={settings.fontScale}
                  onChange={(e) => actions.updateSettings({ fontScale: Number(e.target.value) })} />
              </label>
              <div className="scale-actions">
                <button className="btn ghost" onClick={() => actions.updateSettings({ uiScale: 1, fontScale: 1 })}>Reset scaling</button>
                <span className="hint">Ctrl and + or − also change the interface scale, Ctrl 0 resets it.</span>
              </div>

              <fieldset className="modes">
                <legend>Theme</legend>
                <div className="seg">
                  {themes.map((t) => (
                    <button key={t.id} className={settings.theme === t.id ? "active" : ""} onClick={() => actions.updateSettings({ theme: t.id })}>
                      {t.label}
                    </button>
                  ))}
                </div>
              </fieldset>
              <fieldset className="modes">
                <legend>Accent colour</legend>
                <div className="swatches">
                  {ACCENTS.map((a) => (
                    <button
                      key={a.id} className={`swatch${settings.accent === a.id ? " active" : ""}`} title={a.label} aria-label={a.label}
                      aria-pressed={settings.accent === a.id} style={{ ["--c" as string]: a.color }}
                      onClick={() => actions.updateSettings({ accent: a.id })}
                    />
                  ))}
                </div>
              </fieldset>
              <label className="check">
                <input type="checkbox" checked={settings.dimSpacers} onChange={(e) => actions.updateSettings({ dimSpacers: e.target.checked })} />
                Dim spacer decorations
              </label>
              <label className="check">
                <input type="checkbox" checked={settings.imagePreviews} onChange={(e) => actions.updateSettings({ imagePreviews: e.target.checked })} />
                Show image previews in chat (loads images from the linked site)
              </label>
              <label className="check">
                <input type="checkbox" checked={settings.compact} onChange={(e) => actions.updateSettings({ compact: e.target.checked })} />
                Compact channel list
              </label>
            </div>
          )}
        </div>
      </div>
    </Modal>
  );
}
