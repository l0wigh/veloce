// The cost of each day of a period, for the chart of the usage page.
import type { UsageSummary, UsageTotals } from "../../lib/rpc/methods";

export interface Day {
  /** `YYYY-MM-DD`, in UTC as the server groups them. */
  day: string;
  /** What is known of the cost: 0 without any call. */
  usd: number;
  /** Some calls of the day have no known price: the cost is at least `usd`. */
  partial: boolean;
}

const DAY = 86_400;
const dayOf = (seconds: number) => new Date(seconds * 1000).toISOString().slice(0, 10);

/**
 * Every day from the start of the period to `now` (Unix seconds), those without
 * a call at zero. The clock of this device may be off: no day the server gave is lost.
 */
export function dailyCosts(summary: Pick<UsageSummary, "since" | "groups">, now: number): Day[] {
  const known = new Map<string, UsageTotals>();
  for (const group of summary.groups) if (group.day) known.set(String(group.day), group);
  const last = [dayOf(now), ...known.keys()].reduce((a, b) => (a > b ? a : b));
  const days: Day[] = [];
  // From noon: a day is never skipped nor counted twice.
  let at = Math.floor(summary.since / DAY) * DAY + DAY / 2;
  for (; dayOf(at) <= last; at += DAY) {
    const day = dayOf(at);
    const totals = known.get(day);
    days.push({
      day,
      usd: totals?.cost_usd ?? 0,
      partial: !!totals && totals.calls > 0 && (totals.partial || totals.cost_usd === null),
    });
  }
  return days;
}

/** The most expensive day, the first one if several are; `null` when nothing has a cost. */
export function peak(days: Day[]): Day | null {
  return days.reduce<Day | null>((best, day) => (day.usd > (best?.usd ?? 0) ? day : best), null);
}

/** `2026-12-24` written in a language. */
export function dayText(day: string, locale: string): string {
  return new Intl.DateTimeFormat(locale, { day: "numeric", month: "short", timeZone: "UTC" }).format(
    new Date(`${day}T00:00:00Z`),
  );
}
