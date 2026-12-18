export type PickItem = { id: number; label: string; hint?: string };

/** Lower is better; null = no match. Every word of the query must match somewhere. */
function rank(item: PickItem, words: string[], whole: string): number | null {
  const label = item.label.toLowerCase();
  const hint = item.hint?.toLowerCase() ?? "";
  const labelWords = label.split(/[\s\-–,()›·]+/);
  let total = 0;
  for (const w of words) {
    let r: number;
    if (hint === w) r = 0;
    else if (label.startsWith(w)) r = 1;
    else if (labelWords.some((lw) => lw.startsWith(w))) r = 2;
    else if (label.includes(w) || hint.includes(w)) r = 3;
    else return null;
    total = Math.max(total, r);
  }
  // A full-query prefix of the label beats scattered word matches.
  return label.startsWith(whole) ? Math.min(total, 1) : total;
}

/** Case-insensitive search over label and hint (code/location). Empty query keeps the order. */
export function searchItems<T extends PickItem>(items: T[], query: string): T[] {
  const whole = query.trim().toLowerCase();
  if (!whole) return items;
  const words = whole.split(/\s+/);
  return items
    .map((item, i) => ({ item, i, r: rank(item, words, whole) }))
    .filter((x): x is { item: T; i: number; r: number } => x.r != null)
    .sort((a, b) => a.r - b.r || a.i - b.i)
    .map((x) => x.item);
}
