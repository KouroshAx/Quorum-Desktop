import type { LucideIcon } from "lucide-react";

/** A mic or headset icon with a red slash that draws itself in when muted and undraws when unmuted. */
export function MuteIcon({ icon: Icon, muted, size = 20 }: { icon: LucideIcon; muted: boolean; size?: number }) {
  return (
    <Icon size={size} className={`q-icon${muted ? " muted" : ""}`}>
      <line className="q-slash" x1="4" y1="4" x2="20" y2="20" pathLength={1} />
    </Icon>
  );
}
