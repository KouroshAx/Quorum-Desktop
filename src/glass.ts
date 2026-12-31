// Options for the Glass style. They are turned into CSS variables and data attributes on <html>,
// so the stylesheet does the actual drawing.

export type GlassSurface = "frosted" | "crystal" | "smoke" | "milk";
export type GlassMotion = "drift" | "waves" | "orbs" | "conic" | "still";
export type GlassBackground = "colors" | "image";

export interface GlassSettings {
  palette: string;
  custom: [string, string, string, string];
  surface: GlassSurface;
  motion: GlassMotion;
  /** Animation speed multiplier. 0 pauses everything. */
  speed: number;
  /** Backdrop blur in pixels. */
  blur: number;
  /** How see-through the panels are. Higher means more solid. */
  opacity: number;
  saturation: number;
  sheen: boolean;
  glow: boolean;
  background: GlassBackground;
  wallDim: number;
  wallBlur: number;
}

export const defaultGlass: GlassSettings = {
  palette: "accent",
  custom: ["#7c5cff", "#2de2e6", "#ff5fa2", "#ffd166"],
  surface: "frosted",
  motion: "drift",
  speed: 1,
  blur: 24,
  opacity: 1,
  saturation: 175,
  sheen: true,
  glow: true,
  background: "colors",
  wallDim: 0.7,
  wallBlur: 6,
};

export interface GlassPalette {
  id: string;
  label: string;
  colors: [string, string, string, string];
}

export const GLASS_PALETTES: GlassPalette[] = [
  { id: "aurora", label: "Aurora", colors: ["#38f9d7", "#43e97b", "#7b61ff", "#00c6ff"] },
  { id: "sunset", label: "Sunset", colors: ["#ff6a88", "#ff9966", "#ffd36e", "#8e54e9"] },
  { id: "ocean", label: "Ocean", colors: ["#00c6ff", "#0072ff", "#00f2c3", "#7b2ff7"] },
  { id: "candy", label: "Candy", colors: ["#ff7eb3", "#ff758c", "#b388ff", "#7afcff"] },
  { id: "lava", label: "Lava", colors: ["#ff4e50", "#f9d423", "#ff0844", "#7a1fa2"] },
  { id: "forest", label: "Forest", colors: ["#11998e", "#38ef7d", "#b8f27c", "#0f4c75"] },
  { id: "dusk", label: "Dusk", colors: ["#667eea", "#764ba2", "#f093fb", "#4facfe"] },
  { id: "ice", label: "Ice", colors: ["#e0f7ff", "#8fd3f4", "#84fab0", "#a6c1ee"] },
  { id: "mono", label: "Mono", colors: ["#ffffff", "#9aa4b2", "#5b6575", "#cfd6e0"] },
];

export const GLASS_SURFACES: Array<{ id: GlassSurface; label: string; hint: string }> = [
  { id: "frosted", label: "Frosted", hint: "Balanced, soft blur" },
  { id: "crystal", label: "Crystal", hint: "Clear, bright edges" },
  { id: "smoke", label: "Smoke", hint: "Dark tinted glass" },
  { id: "milk", label: "Milk", hint: "Pale and dense" },
];

export const GLASS_MOTIONS: Array<{ id: GlassMotion; label: string; hint: string }> = [
  { id: "drift", label: "Drift", hint: "Slow floating glow" },
  { id: "waves", label: "Waves", hint: "Colour flowing sideways" },
  { id: "orbs", label: "Orbs", hint: "Soft blobs that wander" },
  { id: "conic", label: "Swirl", hint: "A slowly turning wheel" },
  { id: "still", label: "Still", hint: "No movement" },
];

/** The four background colours for a palette. "accent" follows the accent colour you picked. */
export function paletteColors(g: GlassSettings): [string, string, string, string] {
  if (g.palette === "custom") return g.custom;
  const p = GLASS_PALETTES.find((x) => x.id === g.palette);
  if (p) return p.colors;
  return [
    "var(--accent)",
    "var(--speak)",
    "color-mix(in srgb, var(--accent) 50%, #9b4dff)",
    "color-mix(in srgb, var(--speak) 40%, #ff6ec7)",
  ];
}

export function applyGlass(root: HTMLElement, g: GlassSettings, wallpaper: string) {
  const [c1, c2, c3, c4] = paletteColors(g);
  const s = root.style;
  s.setProperty("--g-c1", c1);
  s.setProperty("--g-c2", c2);
  s.setProperty("--g-c3", c3);
  s.setProperty("--g-c4", c4);
  s.setProperty("--g-blur", `${g.blur}px`);
  s.setProperty("--g-sat", `${g.saturation}%`);
  s.setProperty("--g-alpha", String(g.opacity));
  s.setProperty("--g-speed", String(Math.max(g.speed, 0.05)));
  s.setProperty("--g-dim", String(g.wallDim));
  s.setProperty("--g-wall-blur", `${g.wallBlur}px`);
  if (wallpaper) s.setProperty("--g-wall", `url("${wallpaper}")`);
  else s.removeProperty("--g-wall");
  root.dataset.gsurface = g.surface;
  root.dataset.gmotion = g.motion;
  root.dataset.gpaused = g.speed === 0 ? "on" : "off";
  root.dataset.gbg = g.background === "image" && wallpaper ? "image" : "colors";
  root.dataset.gsheen = g.sheen ? "on" : "off";
  root.dataset.gglow = g.glow ? "on" : "off";
}
