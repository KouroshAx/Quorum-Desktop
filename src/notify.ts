import { isTauri } from "./api";

export async function notifyUser(title: string, body: string): Promise<void> {
  if (!document.hidden) return;
  try {
    if (isTauri) {
      const { isPermissionGranted, requestPermission, sendNotification } =
        await import("@tauri-apps/plugin-notification");
      let ok = await isPermissionGranted();
      if (!ok) ok = (await requestPermission()) === "granted";
      if (ok) await sendNotification({ title, body });
    } else if ("Notification" in window) {
      if (Notification.permission === "granted") new Notification(title, { body });
      else if (Notification.permission !== "denied") {
        const p = await Notification.requestPermission();
        if (p === "granted") new Notification(title, { body });
      }
    }
  } catch { /* notifications are best-effort */ }
}
