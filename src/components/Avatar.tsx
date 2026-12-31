import { useApp } from "../store";
import type { StatusId } from "../types";
import { hueOf, initials } from "../util";

export function Avatar({ name, uid, isOwn = false, speaking = false, small = false, status }: {
  name: string; uid?: string | null; isOwn?: boolean; speaking?: boolean; small?: boolean; status?: StatusId;
}) {
  const { avatarOf } = useApp();
  const src = avatarOf(name, isOwn, uid);
  return (
    <span
      className={`avatar${small ? " small" : ""}${speaking ? " speaking" : ""}`}
      style={{ ["--hue" as string]: hueOf(name) }}
      aria-hidden
    >
      {src ? <img src={src} alt="" draggable={false} /> : initials(name)}
      {status && status !== "online" && <i className={`presence ${status}`} />}
    </span>
  );
}
