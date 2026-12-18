export interface SendProgress {
  total: number;
  /** No longer queued: sent or failed. */
  done: number;
  failed: number;
}

type ScanState = { id: number; sendState: string | null };

/**
 * The running batch after `added` were sent off: ids the store didn't queue (still unsent)
 * are dropped, and the batch is forgotten once none of it is queued.
 */
export function trackSent(
  prev: readonly number[],
  added: readonly number[],
  scans: readonly ScanState[],
): { ids: number[]; progress: SendProgress | null } {
  const state = new Map(scans.map((s) => [s.id, s.sendState]));
  const ids = [...prev, ...added.filter((i) => !prev.includes(i) && state.get(i) != null)];
  const progress = sendProgress(ids, scans);
  return progress.done >= progress.total ? { ids: [], progress: null } : { ids, progress };
}

/** Progress of the remembered send ids; ids no longer in `scans` (discarded) are ignored. */
export function sendProgress(
  ids: readonly number[],
  scans: readonly { id: number; sendState: string | null }[],
): SendProgress {
  const want = new Set(ids);
  const mine = scans.filter((s) => want.has(s.id));
  return {
    total: mine.length,
    done: mine.filter((s) => s.sendState !== "queued").length,
    failed: mine.filter((s) => s.sendState === "failed").length,
  };
}
