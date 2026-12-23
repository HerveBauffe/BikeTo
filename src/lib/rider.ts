// Startup reconciliation of the rider settings between the database (source of truth)
// and the localStorage copy used before storage existed (pure, tested).

export interface RiderValues { ftpW: number; weightKg: number }

const valid = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v) && v > 0;

/**
 * - DB has settings → use them (`apply`).
 * - DB is empty → send the local values once so they get stored (`push`): the legacy
 *   localStorage values when present, else the defaults.
 */
export function reconcileRider(
  db: RiderValues | null,
  local: Partial<RiderValues> | null,
  defaults: RiderValues,
): { apply: RiderValues | null; push: RiderValues | null } {
  if (db && valid(db.ftpW) && valid(db.weightKg)) return { apply: { ftpW: db.ftpW, weightKg: db.weightKg }, push: null };
  const ftpW = valid(local?.ftpW) ? local.ftpW : defaults.ftpW;
  const weightKg = valid(local?.weightKg) ? local.weightKg : defaults.weightKg;
  return { apply: null, push: { ftpW, weightKg } };
}

/**
 * Value to commit for a number field: the typed value when it is a complete number inside
 * `[lo, hi]`, else the stored one. A partial entry ("2" on the way to "290") must never be
 * clamped up to `lo` and stored.
 */
export function commitNumber(typed: unknown, stored: number, lo: number, hi: number): number {
  return typeof typed === "number" && Number.isFinite(typed) && typed >= lo && typed <= hi ? typed : stored;
}
