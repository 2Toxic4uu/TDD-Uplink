/**
 * UI memory: per session by default (survives a webview reload, not an app restart);
 * pass `localStorage` to survive restarts too.
 */
export function readSession<T>(
  key: string,
  valid: (v: unknown) => v is T,
  fallback: T,
  store: Storage = sessionStorage,
): T {
  try {
    const v: unknown = JSON.parse(store.getItem(key) ?? "null");
    return valid(v) ? v : fallback;
  } catch {
    return fallback;
  }
}

export function writeSession(key: string, value: unknown, store: Storage = sessionStorage): void {
  try {
    store.setItem(key, JSON.stringify(value));
  } catch {
    // storage unavailable: forget silently
  }
}
