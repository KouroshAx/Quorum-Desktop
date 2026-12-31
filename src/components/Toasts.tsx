import { useEffect } from "react";
import { X } from "lucide-react";
import { useApp } from "../store";
import type { Toast } from "../store";

function Item({ t }: { t: Toast }) {
  const { actions } = useApp();
  useEffect(() => {
    const id = window.setTimeout(() => actions.dismissToast(t.id), t.tone === "error" ? 9000 : 5000);
    return () => window.clearTimeout(id);
  }, [t.id, t.tone, actions]);
  return (
    <div className={`toast ${t.tone}`} role={t.tone === "error" ? "alert" : "status"}>
      <span>{t.text}</span>
      <button className="icon-btn" aria-label="Dismiss" onClick={() => actions.dismissToast(t.id)}><X size={14} /></button>
    </div>
  );
}

export function Toasts() {
  const { state } = useApp();
  return <div className="toasts">{state.toasts.slice(-4).map((t) => <Item key={t.id} t={t} />)}</div>;
}
