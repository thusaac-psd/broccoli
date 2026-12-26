// How a new alert reaches an admin who is not looking at the operations
// page: a short tone (no audio file, so nothing to fetch on a closed
// network) and, where the browser allows it, a desktop notification.

let audio: AudioContext | null = null;

/** Plays the alert tone: three beeps for a critical alert, two otherwise. */
export function playAlertTone(critical: boolean): void {
  try {
    audio ??= new AudioContext();
    const ctx = audio;
    void ctx.resume();
    const beeps = critical ? 3 : 2;
    for (let i = 0; i < beeps; i++) {
      const start = ctx.currentTime + i * 0.22;
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'sine';
      osc.frequency.value = critical ? 880 : 660;
      gain.gain.setValueAtTime(0.0001, start);
      gain.gain.exponentialRampToValueAtTime(0.25, start + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.0001, start + 0.18);
      osc.connect(gain).connect(ctx.destination);
      osc.start(start);
      osc.stop(start + 0.2);
    }
  } catch {
    // No audio here: the other channels still tell the admin.
  }
}

export type DesktopSupport = 'available' | 'blocked' | 'unavailable';

/** Whether this page may show desktop notifications. They need a secure
 * context, which a contest LAN served over plain HTTP is not. */
export function desktopSupport(): DesktopSupport {
  if (typeof window === 'undefined' || !('Notification' in window)) {
    return 'unavailable';
  }
  if (!window.isSecureContext) return 'unavailable';
  return Notification.permission === 'denied' ? 'blocked' : 'available';
}

/** Asks for permission; resolves to whether notifications may be shown. */
export async function requestDesktopPermission(): Promise<boolean> {
  if (desktopSupport() !== 'available') return false;
  if (Notification.permission === 'granted') return true;
  return (await Notification.requestPermission()) === 'granted';
}

/** Shows a desktop notification. One of the same `kind` is replaced and
 * announced again; one of another kind stays beside it. */
export function showDesktopNotification(
  kind: string,
  title: string,
  body: string,
  onClick: () => void,
): void {
  if (
    desktopSupport() !== 'available' ||
    Notification.permission !== 'granted'
  ) {
    return;
  }
  try {
    const n = new Notification(title, {
      body,
      tag: `broccoli-ops-${kind}`,
      renotify: true,
    } as NotificationOptions);
    n.onclick = () => {
      window.focus();
      onClick();
      n.close();
    };
  } catch {
    // Some browsers allow notifications only from a service worker.
  }
}
