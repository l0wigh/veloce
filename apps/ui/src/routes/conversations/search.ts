// What the search keeps of the list, and under which date each conversation goes.

/** Lower case and without accents, so that "resume" finds "Résumé". */
export function fold(text: string): string {
  return text
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/œ/g, "oe")
    .replace(/æ/g, "ae");
}

/** Every word of the search is somewhere in the texts, in any order. */
export function matches(query: string, texts: (string | null | undefined)[]): boolean {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return true;
  const all = fold(texts.filter(Boolean).join("\n"));
  return words.every((word) => all.includes(word));
}

export type DateGroup = "today" | "yesterday" | "week" | "older";
const ORDER: DateGroup[] = ["today", "yesterday", "week", "older"];

/** By calendar days of this device, today being the first of the seven; `seconds` is a Unix time. */
export function dateGroup(seconds: number | undefined, now: number): DateGroup {
  if (seconds === undefined) return "older";
  const today = new Date(now);
  // Through the calendar and not by 24 hours: a day lasts 23 or 25 when the clocks change.
  const midnight = (daysAgo: number) =>
    new Date(today.getFullYear(), today.getMonth(), today.getDate() - daysAgo).getTime();
  const time = seconds * 1000;
  // Later than now too: the clocks of two machines differ.
  if (time >= midnight(0)) return "today";
  if (time >= midnight(1)) return "yesterday";
  return time >= midnight(6) ? "week" : "older";
}

/** The groups that hold something, the most recent first; the order inside is kept. */
export function byDate<T extends { updated_at?: number }>(
  list: T[],
  now: number,
): { group: DateGroup; items: T[] }[] {
  const groups = new Map<DateGroup, T[]>(ORDER.map((group) => [group, []]));
  for (const item of list) groups.get(dateGroup(item.updated_at, now))!.push(item);
  return [...groups].filter(([, items]) => items.length > 0).map(([group, items]) => ({ group, items }));
}
