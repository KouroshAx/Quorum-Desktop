import { useEffect, useRef, useState } from "react";
import { Send, Trash2 } from "lucide-react";
import { getApi } from "../api";
import { useApp } from "../store";
import type { ChatTarget } from "../types";
import { formatDuration, makeMediaText } from "../media";
import { markDone } from "../mediaStore";
import { errText } from "./MediaCard";

/** Replaces the message box while a voice message is being recorded. */
export function VoiceBar({ target, onDone }: { target: ChatTarget; onDone: () => void }) {
  const { actions } = useApp();
  const [ms, setMs] = useState(0);
  const [level, setLevel] = useState(0);
  const busy = useRef(false);

  const finish = async (send: boolean) => {
    if (busy.current) return;
    busy.current = true;
    try {
      const api = await getApi();
      const p = await api.voiceStop(send);
      if (send && p) {
        markDone(p.mid, p.path, p.size);
        actions.send(target, makeMediaText(p));
      }
    } catch (err) {
      actions.toast(errText(err));
    }
    onDone();
  };
  const finishRef = useRef(finish);
  finishRef.current = finish;

  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    getApi()
      .then(async (api) => {
        const un = await api.on("voice", (p) => {
          if (p.state === "level") { setMs(p.ms ?? 0); setLevel(p.level ?? 0); }
          else if (p.state === "limit") void finishRef.current(true);
        });
        if (gone) { un(); return; }
        off = un;
        await api.voiceStart();
      })
      .catch((err) => { actions.toast(errText(err)); busy.current = true; onDone(); });
    return () => {
      gone = true;
      off?.();
      // Closed without sending: throw the recording away.
      getApi().then((api) => api.voiceStop(false)).catch(() => {});
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <div className="composer voice-bar" role="group" aria-label="Recording a voice message">
      <button type="button" className="icon-btn" onClick={() => void finish(false)} aria-label="Discard" title="Discard"><Trash2 size={18} /></button>
      <div className="voice-live">
        <span className="rec-dot" aria-hidden="true" />
        <span className="voice-time">{formatDuration(ms)}</span>
        <div className="voice-level" aria-hidden="true"><i style={{ width: `${Math.round(level * 100)}%` }} /></div>
      </div>
      <button type="button" className="icon-btn send" onClick={() => void finish(true)} aria-label="Send voice message" title="Send"><Send size={18} /></button>
    </div>
  );
}
