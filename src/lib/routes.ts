/** "+15% vs average" / "−8% vs average" from `price / average - 1`. */
export function vsAvg(v: number | null | undefined): string {
  if (v == null) return "";
  const p = Math.round(v * 100);
  return p === 0 ? "at average" : `${p > 0 ? "+" : "−"}${Math.abs(p)}% vs average`;
}

/** Short money for tables: "¤5.57M", "¤14.2K", "¤950", in the player's number format. */
export function shortMoney(v: number | null | undefined, locale?: string): string {
  if (v == null) return "";
  const f = new Intl.NumberFormat(locale, { notation: "compact", maximumSignificantDigits: 3 });
  return `¤${f.format(v)}`;
}

/** The Sell system when a Route needs a jump to reach it, else null (also when one is unknown). */
export function jumpTo(
  buy: string | null | undefined,
  sell: string | null | undefined,
): string | null {
  return buy && sell && buy !== sell ? sell : null;
}
