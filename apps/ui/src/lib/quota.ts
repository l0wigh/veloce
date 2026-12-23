// Shared quota presentation rules. Missing and non-finite readings stay
// unavailable: they are never presented as a zero percent reading.

export type QuotaTone = "ok" | "warn" | "danger" | "unavailable";

export function finitePercent(value: number | null | undefined): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/** Green below 70, amber from 70 to 89, red from 90, gray when unknown. */
export function quotaTone(value: number | null | undefined): QuotaTone {
  const used = finitePercent(value);
  if (used === null) return "unavailable";
  if (used >= 90) return "danger";
  if (used >= 70) return "warn";
  return "ok";
}

/** Filled cells, or null when there is no finite reading to display. */
export function quotaCells(value: number | null | undefined, cells = 20): number | null {
  const used = finitePercent(value);
  if (used === null || cells <= 0) return null;
  return Math.max(0, Math.min(cells, Math.ceil((used / 100) * cells)));
}
