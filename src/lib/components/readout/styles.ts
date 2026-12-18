/** Small mono labels: panel titles, column heads, field names. */
export const MICRO = "font-mono text-[10px] uppercase tracking-[0.18em] text-muted-foreground";

/** A selected row or item: a white bar, neither amber (fresh) nor cyan (readout). */
export const SELECTED = "bg-white/[0.05] shadow-[inset_3px_0_0_var(--foreground)]";

/** Red risk tag (illegal, volatile) on top of the destructive Badge. */
export const RISK_TAG = "rounded-sm px-1.5 py-0 font-mono text-[10px] tracking-wider uppercase";

/** The framed bar of filters above a view's panels. */
export const FILTER_BAR =
  "flex flex-wrap items-end gap-x-6 gap-y-3 rounded-md border bg-card/50 px-4 py-3";

/** Row highlight in VisitTable: keep red (duplicate) and amber (flagged) tints when selected. */
export function visitRowClass(
  row: { duplicate: boolean; flagged: boolean },
  selected: boolean,
): string {
  if (row.duplicate) {
    return selected
      ? "bg-destructive/20 shadow-[inset_3px_0_0_var(--foreground)]"
      : "bg-destructive/10";
  }
  if (row.flagged) {
    return selected ? "bg-primary/20 shadow-[inset_3px_0_0_var(--foreground)]" : "bg-primary/10";
  }
  return selected ? SELECTED : "";
}
