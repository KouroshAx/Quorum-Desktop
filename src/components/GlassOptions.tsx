import { ImagePlus, RotateCcw, Trash2 } from "lucide-react";
import { useApp } from "../store";
import { GLASS_MOTIONS, GLASS_PALETTES, GLASS_SURFACES, defaultGlass } from "../glass";
import type { GlassSettings } from "../glass";
import { fileToWallpaper } from "../util";

/** Everything specific to the Glass style. Changes apply instantly. */
export function GlassOptions() {
  const { settings, wallpaper, actions } = useApp();
  const g: GlassSettings = { ...defaultGlass, ...settings.glass };
  const set = (patch: Partial<GlassSettings>) => actions.updateSettings({ glass: { ...g, ...patch } });

  const pickWallpaper = async (file: File | undefined) => {
    if (!file) return;
    try {
      actions.setWallpaper(await fileToWallpaper(file));
      set({ background: "image" });
    } catch (e) { actions.toast(String(e)); }
  };

  return (
    <fieldset className="modes glass-options">
      <legend>Glass options</legend>

      <div className="glass-group">
        <h4>Colours</h4>
        <div className="palette-grid">
          <button className={`palette${g.palette === "accent" ? " active" : ""}`} onClick={() => set({ palette: "accent" })} aria-pressed={g.palette === "accent"}>
            <span className="palette-bar" style={{ background: "linear-gradient(90deg, var(--accent), var(--speak))" }} />
            <small>Your accent</small>
          </button>
          {GLASS_PALETTES.map((p) => (
            <button key={p.id} className={`palette${g.palette === p.id ? " active" : ""}`} onClick={() => set({ palette: p.id })} aria-pressed={g.palette === p.id}>
              <span className="palette-bar" style={{ background: `linear-gradient(90deg, ${p.colors.join(", ")})` }} />
              <small>{p.label}</small>
            </button>
          ))}
          <button className={`palette${g.palette === "custom" ? " active" : ""}`} onClick={() => set({ palette: "custom" })} aria-pressed={g.palette === "custom"}>
            <span className="palette-bar" style={{ background: `linear-gradient(90deg, ${g.custom.join(", ")})` }} />
            <small>Custom</small>
          </button>
        </div>
        {g.palette === "custom" && (
          <div className="custom-colors">
            {g.custom.map((c, i) => (
              <label key={i} className="color-pick">
                <input type="color" value={c} onChange={(e) => {
                  const next = [...g.custom] as GlassSettings["custom"];
                  next[i] = e.target.value;
                  set({ custom: next });
                }} />
                <span>Colour {i + 1}</span>
              </label>
            ))}
          </div>
        )}
      </div>

      <div className="glass-group">
        <h4>Glass surface</h4>
        <div className="chip-row">
          {GLASS_SURFACES.map((s) => (
            <button key={s.id} className={`chip${g.surface === s.id ? " active" : ""}`} onClick={() => set({ surface: s.id })} aria-pressed={g.surface === s.id}>
              <strong>{s.label}</strong><small>{s.hint}</small>
            </button>
          ))}
        </div>
        <label className="slider-row">
          <span>Blur <output>{g.blur} px</output></span>
          <input type="range" min={0} max={60} step={1} value={g.blur} onChange={(e) => set({ blur: Number(e.target.value) })} />
        </label>
        <label className="slider-row">
          <span>Panel density <output>{Math.round(g.opacity * 100)}%</output></span>
          <input type="range" min={0.3} max={2.2} step={0.05} value={g.opacity} onChange={(e) => set({ opacity: Number(e.target.value) })} />
        </label>
        <label className="slider-row">
          <span>Colour boost <output>{g.saturation}%</output></span>
          <input type="range" min={100} max={260} step={5} value={g.saturation} onChange={(e) => set({ saturation: Number(e.target.value) })} />
        </label>
      </div>

      <div className="glass-group">
        <h4>Background</h4>
        <div className="seg">
          <button className={g.background === "colors" ? "active" : ""} onClick={() => set({ background: "colors" })}>Colours</button>
          <button className={g.background === "image" ? "active" : ""} onClick={() => (wallpaper ? set({ background: "image" }) : undefined)} disabled={!wallpaper}>Picture</button>
        </div>

        {g.background === "colors" ? (
          <>
            <div className="chip-row">
              {GLASS_MOTIONS.map((m) => (
                <button key={m.id} className={`chip${g.motion === m.id ? " active" : ""}`} onClick={() => set({ motion: m.id })} aria-pressed={g.motion === m.id}>
                  <strong>{m.label}</strong><small>{m.hint}</small>
                </button>
              ))}
            </div>
            <label className="slider-row">
              <span>Animation speed <output>{g.speed === 0 ? "paused" : `${Math.round(g.speed * 100)}%`}</output></span>
              <input type="range" min={0} max={3} step={0.05} value={g.speed} onChange={(e) => set({ speed: Number(e.target.value) })} />
            </label>
          </>
        ) : (
          <>
            <label className="slider-row">
              <span>Dim <output>{Math.round(g.wallDim * 100)}%</output></span>
              <input type="range" min={0.2} max={1.2} step={0.05} value={g.wallDim} onChange={(e) => set({ wallDim: Number(e.target.value) })} />
            </label>
            <label className="slider-row">
              <span>Picture blur <output>{g.wallBlur} px</output></span>
              <input type="range" min={0} max={30} step={1} value={g.wallBlur} onChange={(e) => set({ wallBlur: Number(e.target.value) })} />
            </label>
          </>
        )}

        <div className="wall-actions">
          <label className="btn ghost file-btn">
            <ImagePlus size={15} /> {wallpaper ? "Change picture" : "Choose a picture"}
            <input type="file" accept="image/*" hidden onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ""; void pickWallpaper(f); }} />
          </label>
          {wallpaper && (
            <button className="btn ghost" onClick={() => { actions.setWallpaper(""); set({ background: "colors" }); }}><Trash2 size={15} /> Remove</button>
          )}
        </div>
        {wallpaper && <img className="wall-preview" src={wallpaper} alt="Your background picture" />}
      </div>

      <div className="glass-group">
        <h4>Effects</h4>
        <label className="check"><input type="checkbox" checked={g.sheen} onChange={(e) => set({ sheen: e.target.checked })} />
          <span>Light sweep<small className="hint block">A soft shine crossing your channel and whoever is speaking.</small></span></label>
        <label className="check"><input type="checkbox" checked={g.glow} onChange={(e) => set({ glow: e.target.checked })} />
          <span>Speaking glow<small className="hint block">Avatars pulse while their owner talks.</small></span></label>
        <p className="hint">Heavy blur and moving backgrounds use the graphics card. Performance mode switches all of this off.</p>
      </div>

      <button className="btn ghost reset-glass" onClick={() => { set({ ...defaultGlass }); }}><RotateCcw size={14} /> Reset Glass options</button>
    </fieldset>
  );
}
