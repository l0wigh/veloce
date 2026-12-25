// What the list and the folder picker show of dates and folders.
import { formatTime } from "../../lib/i18n";
import { prefs } from "../../lib/stores/prefs.svelte";

/** "5 minutes ago", "yesterday", then the date; `seconds` is a Unix time. */
export function relativeDate(seconds: number, now = Date.now()): string {
  const elapsed = Math.max(0, now / 1000 - seconds);
  const relative = new Intl.RelativeTimeFormat(prefs.locale, { numeric: "auto" });
  if (elapsed < 60) return relative.format(0, "second");
  if (elapsed < 3600) return relative.format(-Math.floor(elapsed / 60), "minute");
  // Calendar days, so that "yesterday" means what it says.
  const day = (ms: number) => new Date(ms).setHours(0, 0, 0, 0);
  const days = Math.round((day(now) - day(seconds * 1000)) / 86_400_000);
  if (days === 0) return relative.format(-Math.floor(elapsed / 3600), "hour");
  if (days < 7) return relative.format(-days, "day");
  return formatTime(seconds, now);
}

/** Last part of a path, for Unix and Windows servers. */
export function folderName(path: string): string {
  return path.split(/[/\\]/).filter(Boolean).pop() ?? path;
}

/** The folder of a conversation; `undefined` for the default one, which goes by that name. */
export function placeOf(folder: string | null, fallback?: string): string | undefined {
  return folder && folder !== fallback ? folder : undefined;
}

/** The bots that have conversations, with how many each has, by name. */
export function botCounts(list: { bot: string }[]): [string, number][] {
  const counts = new Map<string, number>();
  for (const { bot } of list) counts.set(bot, (counts.get(bot) ?? 0) + 1);
  return [...counts].sort(([a], [b]) => a.localeCompare(b));
}
