import { useEffect, useMemo, useRef, useState } from "react";
import { Eraser, Signal, SignalHigh, SignalLow, SignalMedium, WifiOff } from "lucide-react";
import { useApp } from "../store";
import { qualityOf, recentAverage, clearSamples, setFastSampling, useNetStats } from "../netstats";
import type { NetSample, Quality } from "../netstats";
import { Portal } from "./Portal";

type SeriesKey = "ping" | "lossIn" | "lossOut";

const SERIES: Array<{ key: SeriesKey; label: string; unit: string; color: string; axis: "ms" | "%" }> = [
  { key: "ping", label: "Ping", unit: "ms", color: "var(--accent)", axis: "ms" },
  { key: "lossIn", label: "Packet loss in", unit: "%", color: "var(--speak)", axis: "%" },
  { key: "lossOut", label: "Packet loss out", unit: "%", color: "#f5b942", axis: "%" },
];

const WINDOWS = [
  { label: "1 min", secs: 60 },
  { label: "5 min", secs: 300 },
  { label: "15 min", secs: 900 },
];

const QUALITY_TEXT: Record<Quality, string> = {
  good: "Good connection", ok: "Fair connection", bad: "Poor connection", none: "Measuring…",
};

function fmt(v: number | null, unit: string): string {
  if (v === null) return "—";
  return unit === "ms" ? `${Math.round(v)} ms` : `${v.toFixed(1)} %`;
}

/** Slim bar at the bottom of the chat with a connection indicator. Click it for the live graph. */
export function NetStatus() {
  const { state } = useApp();
  const { samples } = useNetStats();
  const [open, setOpen] = useState(false);
  // Sample quickly only while the graph is on screen (see netstats.ts).
  useEffect(() => { setFastSampling(open); return () => setFastSampling(false); }, [open]);
  const connected = state.conn === "connected";
  const last = samples[samples.length - 1];
  const recent = recentAverage(samples);
  const quality: Quality = connected && last ? qualityOf(recent.ping, recent.lossIn, recent.lossOut) : "none";
  const Icon = !connected ? WifiOff : quality === "good" ? SignalHigh : quality === "ok" ? SignalMedium : quality === "bad" ? SignalLow : Signal;

  return (
    <div className="statusbar">
      <span className="statusbar-info">{connected ? "Connected" : state.conn === "connecting" ? "Connecting…" : "Offline"}</span>
      <button
        className={`net-btn ${quality}`} onClick={() => setOpen((o) => !o)} aria-haspopup="dialog" aria-expanded={open}
        title={connected ? QUALITY_TEXT[quality] : "Not connected"} disabled={!connected}
      >
        <Icon size={16} />
        <span>{connected && last?.ping != null ? `${Math.round(last.ping)} ms` : "—"}</span>
      </button>
      {open && connected && <NetPanel onClose={() => setOpen(false)} />}
    </div>
  );
}

function NetPanel({ onClose }: { onClose: () => void }) {
  const { serverAddress } = useApp();
  const { samples, ip } = useNetStats();
  const [windowSecs, setWindowSecs] = useState(300);
  const [visible, setVisible] = useState<Record<SeriesKey, boolean>>({ ping: true, lossIn: true, lossOut: true });
  const last = samples[samples.length - 1];
  const recent = recentAverage(samples);
  const quality = last ? qualityOf(recent.ping, recent.lossIn, recent.lossOut) : "none";

  const inWindow = useMemo(() => {
    if (!samples.length) return [] as NetSample[];
    const end = samples[samples.length - 1].t;
    return samples.filter((s) => s.t >= end - windowSecs * 1000);
  }, [samples, windowSecs]);

  const stat = (key: SeriesKey) => {
    const vals = inWindow.map((s) => s[key]).filter((v): v is number => v !== null);
    if (!vals.length) return { cur: null, avg: null, max: null };
    // Loss is shown as the last minute's average: the server's own figure is a one-second reading (see recentAverage).
    const cur = key === "ping" ? vals[vals.length - 1] : recent[key] ?? vals[vals.length - 1];
    return { cur, avg: vals.reduce((a, b) => a + b, 0) / vals.length, max: Math.max(...vals) };
  };

  return (
    <Portal>
      <div className="menu-scrim" onMouseDown={onClose} />
      <div className="net-panel" role="dialog" aria-label="Connection quality">
        <header>
          <div>
            <strong>{QUALITY_TEXT[quality]}</strong>
            <span className="muted">Updated every 3 seconds</span>
          </div>
          <div className="seg small">
            {WINDOWS.map((w) => (
              <button key={w.secs} className={windowSecs === w.secs ? "active" : ""} onClick={() => setWindowSecs(w.secs)}>{w.label}</button>
            ))}
          </div>
        </header>

        <dl className="net-addr">
          <div><dt>Your IP</dt><dd>{ip ?? <span className="muted">Hidden by server permissions</span>}</dd></div>
          <div><dt>Server</dt><dd>{serverAddress || "—"}</dd></div>
        </dl>

        <Chart samples={inWindow} windowSecs={windowSecs} visible={visible} />

        <div className="net-series">
          {SERIES.map((s) => {
            const st = stat(s.key);
            return (
              <button key={s.key} className={`net-chip${visible[s.key] ? " on" : ""}`} aria-pressed={visible[s.key]}
                onClick={() => setVisible((v) => ({ ...v, [s.key]: !v[s.key] }))} style={{ ["--c" as string]: s.color }}>
                <span className="swatch-dot" />
                <span className="net-chip-text">
                  <strong>{s.label}</strong>
                  <b>{fmt(st.cur, s.unit)}</b>
                  <small>avg {fmt(st.avg, s.unit)} · max {fmt(st.max, s.unit)}</small>
                </span>
              </button>
            );
          })}
        </div>
        <footer>
          <span className="muted">Packet loss and your IP come from the server. Click a series to show or hide it.</span>
          <button className="btn ghost" onClick={clearSamples}><Eraser size={14} /> Reset history</button>
        </footer>
      </div>
    </Portal>
  );
}

const W = 420;
const H = 190;
const PAD = { l: 42, r: 40, t: 10, b: 22 };

function niceMax(v: number, floor: number): number {
  const m = Math.max(v * 1.15, floor);
  const step = Math.pow(10, Math.floor(Math.log10(m)));
  return Math.ceil(m / step) * step;
}

function Chart({ samples, windowSecs, visible }: { samples: NetSample[]; windowSecs: number; visible: Record<SeriesKey, boolean> }) {
  const ref = useRef<SVGSVGElement>(null);
  const [hover, setHover] = useState<number | null>(null);

  const end = samples.length ? samples[samples.length - 1].t : Date.now();
  const start = end - windowSecs * 1000;
  const maxPing = niceMax(Math.max(0, ...samples.map((s) => s.ping ?? 0)), 100);
  const maxLoss = niceMax(Math.max(0, ...samples.map((s) => Math.max(s.lossIn ?? 0, s.lossOut ?? 0))), 5);

  const x = (t: number) => PAD.l + ((t - start) / (end - start || 1)) * (W - PAD.l - PAD.r);
  const y = (v: number, axis: "ms" | "%") => PAD.t + (1 - v / (axis === "ms" ? maxPing : maxLoss)) * (H - PAD.t - PAD.b);

  const pathFor = (key: SeriesKey, axis: "ms" | "%") => {
    let d = "";
    let pen = false;
    for (const s of samples) {
      const v = s[key];
      if (v === null) { pen = false; continue; }
      d += `${pen ? "L" : "M"}${x(s.t).toFixed(1)} ${y(v, axis).toFixed(1)} `;
      pen = true;
    }
    return d;
  };

  const onMove = (e: React.MouseEvent<SVGSVGElement>) => {
    const box = ref.current?.getBoundingClientRect();
    if (!box || !samples.length) return;
    const px = ((e.clientX - box.left) / box.width) * W;
    let best = 0;
    let bestD = Infinity;
    samples.forEach((s, i) => { const d = Math.abs(x(s.t) - px); if (d < bestD) { bestD = d; best = i; } });
    setHover(best);
  };

  const hs = hover !== null ? samples[hover] : null;
  const ticks = [0, 0.25, 0.5, 0.75, 1];
  const xTicks = [0, 0.5, 1];

  return (
    <div className="net-chart">
      <svg ref={ref} viewBox={`0 0 ${W} ${H}`} role="img" aria-label="Ping and packet loss over time"
        onMouseMove={onMove} onMouseLeave={() => setHover(null)}>
        {ticks.map((f) => {
          const gy = PAD.t + f * (H - PAD.t - PAD.b);
          return (
            <g key={f}>
              <line x1={PAD.l} x2={W - PAD.r} y1={gy} y2={gy} className="grid" />
              <text x={PAD.l - 6} y={gy + 3} textAnchor="end" className="tick">{Math.round(maxPing * (1 - f))}</text>
              <text x={W - PAD.r + 6} y={gy + 3} className="tick">{(maxLoss * (1 - f)).toFixed(maxLoss < 10 ? 1 : 0)}</text>
            </g>
          );
        })}
        <text x={PAD.l - 6} y={8} textAnchor="end" className="axis-label">ms</text>
        <text x={W - PAD.r + 6} y={8} className="axis-label">%</text>
        {xTicks.map((f) => (
          <text key={f} x={PAD.l + f * (W - PAD.l - PAD.r)} y={H - 6} textAnchor={f === 0 ? "start" : f === 1 ? "end" : "middle"} className="tick">
            {f === 1 ? "now" : `−${Math.round(windowSecs * (1 - f))}s`}
          </text>
        ))}
        {samples.length === 0 && <text x={W / 2} y={H / 2} textAnchor="middle" className="tick">Collecting data…</text>}
        {SERIES.filter((s) => visible[s.key]).map((s) => (
          <path key={s.key} d={pathFor(s.key, s.axis)} fill="none" stroke={s.color} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
        ))}
        {hs && (
          <g>
            <line x1={x(hs.t)} x2={x(hs.t)} y1={PAD.t} y2={H - PAD.b} className="cursor" />
            {SERIES.filter((s) => visible[s.key] && hs[s.key] !== null).map((s) => (
              <circle key={s.key} cx={x(hs.t)} cy={y(hs[s.key] as number, s.axis)} r={3.5} fill={s.color} stroke="var(--raised)" strokeWidth={1.5} />
            ))}
          </g>
        )}
      </svg>
      {hs && (
        <div className="net-tip" style={{ left: `${Math.min(70, Math.max(2, (x(hs.t) / W) * 100))}%` }}>
          <strong>{new Date(hs.t).toLocaleTimeString()}</strong>
          {SERIES.filter((s) => visible[s.key]).map((s) => (
            <span key={s.key} style={{ ["--c" as string]: s.color }}><i />{s.label}: {fmt(hs[s.key], s.unit)}</span>
          ))}
        </div>
      )}
    </div>
  );
}
