import { useLayoutEffect, useRef, useState } from "react";
import type { LucideIcon } from "lucide-react";
import { Check, ChevronRight } from "lucide-react";

export type MenuItem =
  | { kind: "sep" }
  | {
      kind?: "item";
      label: string;
      icon?: LucideIcon;
      onClick?: () => void;
      danger?: boolean;
      disabled?: boolean;
      checked?: boolean;
      hint?: string;
      children?: MenuItem[];
    };

function Panel({ items, onClose, className = "" }: { items: MenuItem[]; onClose: () => void; className?: string }) {
  const [open, setOpen] = useState<number | null>(null);
  const [flip, setFlip] = useState(false);
  const ref = useRef<HTMLUListElement>(null);
  useLayoutEffect(() => {
    if (className !== "sub" || !ref.current) return;
    setFlip(ref.current.getBoundingClientRect().right > window.innerWidth - 8);
  }, [className]);
  return (
    <ul ref={ref} className={`ctx ${className}${flip ? " flip" : ""}`} role="menu" onContextMenu={(e) => e.preventDefault()}>
      {items.map((it, i) => {
        if (it.kind === "sep") return <li key={i} className="ctx-sep" role="separator" />;
        const Icon = it.icon;
        const hasKids = !!it.children?.length;
        return (
          <li key={i} onMouseEnter={() => setOpen(hasKids ? i : null)}>
            <button
              role="menuitem"
              className={`ctx-item${it.danger ? " danger" : ""}`}
              disabled={it.disabled}
              aria-haspopup={hasKids || undefined}
              aria-expanded={hasKids ? open === i : undefined}
              onClick={() => {
                if (hasKids) { setOpen(open === i ? null : i); return; }
                onClose();
                it.onClick?.();
              }}
            >
              <span className="ctx-icon">{it.checked ? <Check size={15} /> : Icon ? <Icon size={15} /> : null}</span>
              <span className="ctx-label">{it.label}</span>
              {it.hint && <span className="ctx-hint">{it.hint}</span>}
              {hasKids && <ChevronRight size={14} />}
            </button>
            {hasKids && open === i && <Panel items={it.children!} onClose={onClose} className="sub" />}
          </li>
        );
      })}
    </ul>
  );
}

/** A menu at screen position (x, y), kept inside the window. */
export function ContextMenu({ x, y, items, onClose }: { x: number; y: number; items: MenuItem[]; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: x, top: y });

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    setPos({
      left: Math.max(8, Math.min(x, window.innerWidth - r.width - 8)),
      top: Math.max(8, Math.min(y, window.innerHeight - r.height - 8)),
    });
  }, [x, y, items]);

  return (
    <>
      <div className="menu-scrim" onMouseDown={onClose} onContextMenu={(e) => { e.preventDefault(); onClose(); }} />
      <div ref={ref} className="ctx-wrap" style={pos}>
        <Panel items={items} onClose={onClose} />
      </div>
    </>
  );
}
