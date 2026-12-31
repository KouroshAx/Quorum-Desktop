import { useEffect, useRef, useState } from "react";
import { AlertCircle, Download, FileText, Loader2, Pause, Play, RotateCw, X } from "lucide-react";
import { getApi } from "../api";
import { useApp } from "../store";
import type { ChatMessage } from "../types";
import { formatDuration, formatSize, wantsAutoFetch } from "../media";
import type { MediaRef } from "../media";
import { applyMediaEvent, markDone, markLoading, resetMedia, useMedia } from "../mediaStore";
import { Modal } from "./Modal";

export function errText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}

/** A picture, video, sound, voice message or file in the chat. Fetched from the sender when wanted. */
export function MediaCard({ m, media }: { m: ChatMessage; media: MediaRef }) {
  const { state, settings, actions } = useApp();
  const e = useMedia(media.mid);
  const [checked, setChecked] = useState(false);
  const [broken, setBroken] = useState(false);
  const [lightbox, setLightbox] = useState(false);
  const senderHere = !m.own && !m.hist && !!state.snap?.clients.some((c) => c.id === m.fromId);

  const fetchIt = () => {
    markLoading(media.mid, media.size);
    getApi()
      .then((api) => api.mediaFetch(media.mid, m.fromId, media.size, media.name))
      .catch((err) => applyMediaEvent({ mid: media.mid, state: "error", message: errText(err) }));
  };

  // Already on this computer (we sent it, or it was fetched before)? Otherwise fetch it if it is small and wanted.
  useEffect(() => {
    let off = false;
    if (e.state !== "idle") { setChecked(true); return; }
    getApi()
      .then((api) => api.mediaResolve(media.mid))
      .then((path) => {
        if (off) return;
        if (path) { markDone(media.mid, path, media.size); return; }
        setChecked(true);
        if (senderHere && settings.mediaAuto && wantsAutoFetch(media)) fetchIt();
      })
      .catch(() => { if (!off) setChecked(true); });
    return () => { off = true; };
    // Only when the message changes: later changes are handled by the buttons.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [media.mid]);

  const save = async () => {
    try {
      const api = await getApi();
      const path = await api.mediaSave(media.mid, media.name);
      actions.toast(`Saved to ${path}`, "info");
    } catch (err) {
      actions.toast(errText(err));
    }
  };
  const cancel = () => { getApi().then((api) => api.mediaCancel(media.mid)).catch(() => {}); };
  const retry = () => { resetMedia(media.mid); fetchIt(); };

  const head = (
    <div className="media-meta">
      <strong title={media.name}>{media.kind === "voice" ? "Voice message" : media.name}</strong>
      <span>{formatSize(media.size)}</span>
    </div>
  );

  if (e.state === "loading") {
    const pct = e.total > 0 ? Math.min(100, Math.round((e.done / e.total) * 100)) : 0;
    return (
      <div className="media-card">
        <Loader2 size={20} className="spin" />
        <div className="media-info">
          {head}
          <div className="media-bar" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}><i style={{ width: `${pct}%` }} /></div>
        </div>
        <button className="icon-btn" onClick={cancel} aria-label="Cancel" title="Cancel"><X size={16} /></button>
      </div>
    );
  }

  if (e.state === "error") {
    return (
      <div className="media-card error">
        <AlertCircle size={20} />
        <div className="media-info">
          {head}
          <span className="media-note">{e.message}</span>
        </div>
        {senderHere && <button className="icon-btn" onClick={retry} aria-label="Try again" title="Try again"><RotateCw size={16} /></button>}
      </div>
    );
  }

  if (e.state === "idle") {
    if (!checked) return <div className="media-card"><Loader2 size={20} className="spin" /><div className="media-info">{head}</div></div>;
    return (
      <div className="media-card">
        <FileText size={20} />
        <div className="media-info">
          {head}
          {!senderHere && <span className="media-note">Not available. The sender has to be online in Quorum.</span>}
        </div>
        {senderHere && (
          <button className="btn ghost" onClick={fetchIt}><Download size={15} /> Download</button>
        )}
      </div>
    );
  }

  // The file is here.
  const url = e.url!;
  if (media.kind === "image" && !broken) {
    return (
      <div className="media-block">
        <button className="media-image" onClick={() => setLightbox(true)} title={media.name}>
          <img src={url} alt={media.name} loading="lazy" onError={() => setBroken(true)} />
        </button>
        <div className="media-caption"><span>{media.name} · {formatSize(media.size)}</span><button className="link" onClick={save}>Save</button></div>
        {lightbox && (
          <Modal title={media.name} onClose={() => setLightbox(false)} wide>
            <div className="media-lightbox"><img src={url} alt={media.name} /></div>
            <div className="form-actions"><button className="btn ghost" onClick={save}><Download size={15} /> Save</button></div>
          </Modal>
        )}
      </div>
    );
  }
  if (media.kind === "video" && !broken) {
    return (
      <div className="media-block">
        <video className="media-video" src={url} controls preload="metadata" onError={() => setBroken(true)} />
        <div className="media-caption"><span>{media.name} · {formatSize(media.size)}</span><button className="link" onClick={save}>Save</button></div>
      </div>
    );
  }
  if (media.kind === "voice" || (media.kind === "audio" && !broken)) {
    return (
      <div className="media-card voice">
        <Player url={url} durMs={media.durMs} onBroken={() => setBroken(true)} />
        {media.kind === "audio" && <div className="media-info">{head}</div>}
        {media.kind === "audio" && <button className="icon-btn" onClick={save} aria-label="Save" title="Save"><Download size={16} /></button>}
      </div>
    );
  }
  return (
    <div className="media-card">
      <FileText size={20} />
      <div className="media-info">
        {head}
        {broken && <span className="media-note">This computer cannot show this one. Save it to open it elsewhere.</span>}
      </div>
      <button className="btn ghost" onClick={save}><Download size={15} /> Save</button>
    </div>
  );
}

function Player({ url, durMs, onBroken }: { url: string; durMs: number; onBroken: () => void }) {
  const audio = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const [at, setAt] = useState(0);
  const [length, setLength] = useState(durMs / 1000);

  const toggle = () => {
    const a = audio.current;
    if (!a) return;
    if (a.paused) a.play().catch(() => onBroken()); else a.pause();
  };
  return (
    <>
      <audio
        ref={audio} src={url} preload="metadata"
        onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)}
        onEnded={() => { setPlaying(false); setAt(0); }}
        onTimeUpdate={(ev) => setAt(ev.currentTarget.currentTime)}
        onLoadedMetadata={(ev) => { const d = ev.currentTarget.duration; if (Number.isFinite(d) && d > 0) setLength(d); }}
        onError={onBroken}
      />
      <button className="media-play" onClick={toggle} aria-label={playing ? "Pause" : "Play"}>
        {playing ? <Pause size={18} /> : <Play size={18} />}
      </button>
      <input
        className="media-seek" type="range" min={0} max={Math.max(length, 0.1)} step={0.05} value={Math.min(at, length)}
        onChange={(ev) => { const a = audio.current; if (a) { a.currentTime = Number(ev.target.value); setAt(a.currentTime); } }}
        aria-label="Position"
      />
      <span className="media-time">{formatDuration((playing || at > 0 ? at : length) * 1000)}</span>
    </>
  );
}
