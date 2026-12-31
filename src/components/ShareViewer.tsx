import { useEffect, useRef, useState } from "react";
import { Loader2, Maximize2, Volume2, VolumeX, X } from "lucide-react";
import { useApp } from "../store";
import { onShareData } from "../shareBus";

/**
 * Shows the screenshare being watched. The backend delivers H.264 video as binary messages:
 *   byte 0: 3 = decoder setup (the rest is the codec string, e.g. "avc1.640028"),
 *           1 = keyframe, 0 = other frame (then 8 bytes of timestamp in microseconds, then the picture).
 * The browser's own hardware video decoder (WebCodecs) turns that into pictures for a canvas.
 */
export function ShareViewer() {
  const { share } = useApp();
  const w = share.watching;
  if (!w) return null;
  return <Viewer key={`${w.clientId}`} />;
}

function Viewer() {
  const { share, actions } = useApp();
  const w = share.watching!;
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const [volume, setVolume] = useState(1);
  const [muted, setMuted] = useState(false);
  const [info, setInfo] = useState("");
  const [decodeError, setDecodeError] = useState<string | null>(null);
  const live = w.state === "connecting" || w.state === "live";

  useEffect(() => { actions.setShareAudio(volume, muted); }, [volume, muted, actions]);

  useEffect(() => {
    if (typeof VideoDecoder === "undefined") {
      setDecodeError("This version of the app cannot play video.");
      return;
    }
    const canvas = canvasRef.current!;
    const ctx = canvas.getContext("2d");
    let decoder: VideoDecoder | null = null;
    let codec = "";
    let setup = "";
    let needKey = true;
    let latest: VideoFrame | null = null;
    let raf = 0;
    let frames = 0;
    let bytes = 0;
    let lastStats = performance.now();

    const draw = () => {
      raf = 0;
      if (!latest || !ctx) return;
      const f = latest;
      latest = null;
      if (canvas.width !== f.displayWidth || canvas.height !== f.displayHeight) {
        canvas.width = f.displayWidth;
        canvas.height = f.displayHeight;
      }
      ctx.drawImage(f, 0, 0);
      f.close();
    };

    const configure = () => {
      try { decoder?.close(); } catch { /* already closed */ }
      decoder = new VideoDecoder({
        output: (frame) => {
          latest?.close();
          latest = frame;
          frames += 1;
          if (!raf) raf = requestAnimationFrame(draw);
        },
        error: (e) => {
          setDecodeError(`The video could not be decoded (${e.message}). Waiting for the next full picture…`);
          needKey = true;
          if (codec) configure();
        },
      });
      // The stream is H.264 in "Annex B" form; `avc.format` says so. Older typings do not know the field.
      const config = { codec, optimizeForLatency: true, avc: { format: "annexb" } } as VideoDecoderConfig;
      try {
        decoder.configure(config);
      } catch (e) {
        setDecodeError(`This computer cannot play the stream's video (${e instanceof Error ? e.message : e}).`);
        decoder = null;
      }
      needKey = true;
    };

    const off = onShareData((buf) => {
      const v = new Uint8Array(buf);
      if (v.length === 0) return;
      if (v[0] === 3) {
        // "<codec>|<tag>", sent with every keyframe. Set up the decoder only when it is new or has stopped.
        const text = new TextDecoder().decode(v.subarray(1));
        const [name] = text.split("|");
        const changed = text !== setup;
        if (changed || !decoder || decoder.state === "closed") {
          setup = text;
          codec = name;
          setDecodeError(null);
          configure();
        }
        return;
      }
      if (!decoder || decoder.state === "closed" || v.length < 10) return;
      const key = v[0] === 1;
      if (needKey && !key) return;
      // A decoder that falls far behind is better restarted from the next keyframe than allowed to lag.
      if (decoder.decodeQueueSize > 10 && !key) { needKey = true; return; }
      needKey = false;
      const ts = Number(new DataView(buf).getBigUint64(1, true));
      try {
        decoder.decode(new EncodedVideoChunk({ type: key ? "key" : "delta", timestamp: ts, data: v.subarray(9) }));
      } catch (e) {
        needKey = true;
      }
      bytes += v.length;
      const now = performance.now();
      if (now - lastStats > 1000) {
        const secs = (now - lastStats) / 1000;
        setInfo(`${canvas.width}×${canvas.height} · ${Math.round(frames / secs)} fps · ${(bytes * 8 / secs / 1e6).toFixed(1)} Mbps`);
        frames = 0; bytes = 0; lastStats = now;
      }
    });

    return () => {
      off();
      if (raf) cancelAnimationFrame(raf);
      latest?.close();
      try { decoder?.close(); } catch { /* already closed */ }
    };
  }, [actions]);

  return (
    <div className="share-viewer" ref={panelRef} role="dialog" aria-label={`${w.name}'s screen`}>
      <header>
        <strong>{w.name}</strong>
        <span className="share-title">{w.title}</span>
        <span className="share-info">{live && w.state === "live" ? info : ""}</span>
        <button className="icon-btn" onClick={() => panelRef.current?.requestFullscreen?.()} title="Full screen" aria-label="Full screen"><Maximize2 size={16} /></button>
        <button className="icon-btn" onClick={() => (live ? actions.stopWatching() : actions.dismissShare())} title="Stop watching" aria-label="Stop watching"><X size={18} /></button>
      </header>
      <div className="share-stage">
        <canvas ref={canvasRef} width={16} height={9} className={w.state === "live" ? "" : "dim"} />
        {w.state === "connecting" && <div className="share-overlay"><Loader2 size={28} className="spin" /> <span>Connecting to {w.name}…</span></div>}
        {(w.state === "ended" || w.state === "error") && (
          <div className="share-overlay"><span>{w.message ?? "The share ended."}</span><button className="btn ghost" onClick={actions.dismissShare}>Close</button></div>
        )}
        {decodeError && w.state === "live" && <div className="share-note">{decodeError}</div>}
      </div>
      <footer>
        <button className="icon-btn" onClick={() => setMuted((m) => !m)} aria-pressed={muted} title={muted ? "Unmute stream sound" : "Mute stream sound"}>
          {muted ? <VolumeX size={16} /> : <Volume2 size={16} />}
        </button>
        <input type="range" min={0} max={2} step={0.05} value={volume} onChange={(e) => setVolume(Number(e.target.value))} aria-label="Stream volume" />
        <span className="share-vol">{Math.round(volume * 100)}%</span>
      </footer>
    </div>
  );
}
