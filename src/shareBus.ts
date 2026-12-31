// Video messages for a watched screenshare arrive from the backend as binary data. This hands them from the
// API layer to the viewer panel without going through React state (there can be 60 of them a second).

type Listener = (data: ArrayBuffer) => void;

const listeners = new Set<Listener>();

export function onShareData(cb: Listener): () => void {
  listeners.add(cb);
  return () => { listeners.delete(cb); };
}

export function emitShareData(data: ArrayBuffer): void {
  listeners.forEach((l) => l(data));
}
