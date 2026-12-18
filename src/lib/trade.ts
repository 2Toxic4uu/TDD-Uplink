/** Total for `scu` at `price` per SCU, whole aUEC. */
export function totalOf(scu: number, price: number): number {
  return Math.round(scu * price);
}

/** Price per SCU for a typed total (2 decimals); null when SCU is 0. */
export function priceOf(scu: number, total: number): number | null {
  return scu > 0 ? Math.round((total / scu) * 100) / 100 : null;
}
