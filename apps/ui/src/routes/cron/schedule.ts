// A schedule in plain choices, and the cron expression it stands for. The
// expression is what the server keeps: one that these choices cannot say reads
// as `null`, and is then shown and edited as it is.

export type Plan =
  | { every: "hour"; minute: number }
  | { every: "day"; time: string }
  | { every: "weekday"; time: string }
  /** 0 is Sunday, as in cron. */
  | { every: "week"; days: number[]; time: string }
  | { every: "month"; day: number; time: string };
export type Every = Plan["every"];

export const EVERY: Every[] = ["hour", "day", "weekday", "week", "month"];
/** From Monday to Sunday: the order they are shown in. */
export const WEEK = [1, 2, 3, 4, 5, 6, 0];
const NAMES = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
const WORKING = "1,2,3,4,5";

const inWeek = (days: Iterable<number>) => {
  const chosen = new Set(days);
  return WEEK.filter((day) => chosen.has(day));
};

/** A plain number in its limits, or `null`: `*`, a list, a range, a step… */
function number(text: string, min: number, max: number): number | null {
  if (!/^\d{1,2}$/.test(text)) return null;
  const value = Number(text);
  return value >= min && value <= max ? value : null;
}

/** `1`, `1,3`, `1-5`, `MON-FRI`, 7 being Sunday too; `null` for anything else. */
function readDays(text: string): number[] | null {
  const one = (word: string) => {
    const name = NAMES.indexOf(word.toUpperCase());
    return name >= 0 ? name : number(word, 0, 7);
  };
  const days: number[] = [];
  for (const part of text.split(",")) {
    const ends = part.split("-").map(one);
    const [from, to = from] = ends;
    if (ends.length > 2 || from === null || to === null || from > to) return null;
    for (let day = from; day <= to; day++) days.push(day % 7);
  }
  return inWeek(days);
}

const two = (value: number) => String(value).padStart(2, "0");

/** The plain choices that say exactly the same as `schedule`, or `null`. */
export function readSchedule(schedule: string): Plan | null {
  const fields = schedule.trim().split(/\s+/);
  if (fields.length !== 5) return null;
  const [m, h, dayOfMonth, month, dayOfWeek] = fields;
  const minute = number(m, 0, 59);
  if (minute === null || month !== "*") return null;
  if (h === "*") {
    return dayOfMonth === "*" && dayOfWeek === "*" ? { every: "hour", minute } : null;
  }
  const hour = number(h, 0, 23);
  if (hour === null) return null;
  const time = `${two(hour)}:${two(minute)}`;
  if (dayOfWeek === "*") {
    if (dayOfMonth === "*") return { every: "day", time };
    const day = number(dayOfMonth, 1, 31);
    return day === null ? null : { every: "month", day, time };
  }
  // Both days given: cron runs on either, which no plain choice says.
  if (dayOfMonth !== "*") return null;
  const days = readDays(dayOfWeek);
  if (!days) return null;
  return days.join() === WORKING ? { every: "weekday", time } : { every: "week", days, time };
}

/** The expression of a plan; empty while something is missing or out of its limits. */
export function writeSchedule(plan: Plan): string {
  if (plan.every === "hour") {
    return Number.isInteger(plan.minute) && plan.minute >= 0 && plan.minute <= 59
      ? `${plan.minute} * * * *`
      : "";
  }
  const [, h, m] = /^([01]\d|2[0-3]):([0-5]\d)$/.exec(plan.time) ?? [];
  if (h === undefined) return "";
  const at = `${Number(m)} ${Number(h)}`;
  switch (plan.every) {
    case "day":
      return `${at} * * *`;
    case "weekday":
      return `${at} * * 1-5`;
    case "week":
      return plan.days.length ? `${at} * * ${inWeek(plan.days).join(",")}` : "";
    case "month":
      return Number.isInteger(plan.day) && plan.day >= 1 && plan.day <= 31
        ? `${at} ${plan.day} * *`
        : "";
  }
}

/** Another frequency, keeping the time already chosen. */
export function changeEvery(plan: Plan, every: Every): Plan {
  const time = plan.every === "hour" ? `09:${two(plan.minute || 0)}` : plan.time;
  switch (every) {
    case "hour":
      return { every, minute: Number(time.slice(3)) || 0 };
    case "week":
      return { every, days: [1], time };
    case "month":
      return { every, day: 1, time };
    default:
      return { every, time };
  }
}

/** The name of a day of the week in a language. */
export function dayName(day: number, locale: string, style: "long" | "short" = "long"): string {
  // 4 January 2026 is a Sunday.
  return new Intl.DateTimeFormat(locale, { weekday: style, timeZone: "UTC" }).format(
    Date.UTC(2026, 0, 4 + day),
  );
}

/** `09:30` as it is written in a language: `9:30 AM`, `09:30`. */
export function clock(time: string, locale: string): string {
  return new Intl.DateTimeFormat(locale, { timeStyle: "short", timeZone: "UTC" }).format(
    Date.UTC(2026, 0, 4, Number(time.slice(0, 2)), Number(time.slice(3))),
  );
}
