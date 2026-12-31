import { createPortal } from "react-dom";
import type { ReactNode } from "react";

/**
 * Draws overlays at the top level of the page. A panel with a blur or filter effect (Glass style)
 * becomes the reference frame for fixed-position children, which would trap a dialog inside it.
 */
export function Portal({ children }: { children: ReactNode }) {
  return createPortal(children, document.body);
}
