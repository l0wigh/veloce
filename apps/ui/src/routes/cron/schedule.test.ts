import { afterEach, describe, expect, it } from "vitest";
import { prefs } from "../../lib/stores/prefs.svelte";
import { changeEvery, clock, dayName, type Plan, readSchedule, writeSchedule } from "./schedule";
import { sayable } from "./words";

const PLANS: [string, Plan][] = [
  ["0 * * * *", { every: "hour", minute: 0 }],
  ["15 * * * *", { every: "hour", minute: 15 }],
  ["0 9 * * *", { every: "day", time: "09:00" }],
  ["59 23 * * *", { every: "day", time: "23:59" }],
  ["30 7 * * 1-5", { every: "weekday", time: "07:30" }],
  ["0 9 * * 1", { every: "week", days: [1], time: "09:00" }],
  ["0 0 * * 0", { every: "week", days: [0], time: "00:00" }],
  ["0 9 * * 1,3,0", { every: "week", days: [1, 3, 0], time: "09:00" }],
  ["5 4 31 * *", { every: "month", day: 31, time: "04:05" }],
];

describe("a schedule in plain choices", () => {
  it.each(PLANS)("%s goes both ways", (schedule, plan) => {
    expect(readSchedule(schedule)).toEqual(plan);
    expect(writeSchedule(plan)).toBe(schedule);
  });

  it("reads the other ways to write the same thing", () => {
    expect(readSchedule("  00  09 * *  MON-FRI ")).toEqual({ every: "weekday", time: "09:00" });
    expect(readSchedule("0 9 * * 5,4,3,2,1")).toEqual({ every: "weekday", time: "09:00" });
    expect(readSchedule("0 9 * * 7")).toEqual({ every: "week", days: [0], time: "09:00" });
    expect(readSchedule("0 9 * * sat,SUN")).toEqual({ every: "week", days: [6, 0], time: "09:00" });
    expect(readSchedule("0 9 * * 5-7")).toEqual({ every: "week", days: [5, 6, 0], time: "09:00" });
  });

  it.each([
    "", "every morning", "@daily", "*/5 * * * *", "0 */2 * * *", "0 9,17 * * *", "0 9-17 * * *",
    "0 9 1 1 *", "0 9 1 * 1", "0 9 L * *", "0 9 1,15 * *", "0 9 * * 1#2", "0 9 * * 5L",
    "0 9 * * 5-1", "0 9 * * 1-3-5", "0 9 * * */2", "0 9 * * 8", "60 9 * * *", "0 24 * * *",
    "0 9 32 * *", "0 9 0 * *", "* * * * *", "* 9 * * *", "0 9 * *", "0 0 9 * * *", "0 9 ? * *",
  ])("leaves %j to the advanced mode", (schedule) => {
    expect(readSchedule(schedule)).toBeNull();
    expect(sayable(schedule)).toBeNull();
  });

  it("writes nothing while a choice is missing", () => {
    expect(writeSchedule({ every: "day", time: "" })).toBe("");
    expect(writeSchedule({ every: "day", time: "24:00" })).toBe("");
    expect(writeSchedule({ every: "week", days: [], time: "09:00" })).toBe("");
    expect(writeSchedule({ every: "hour", minute: NaN })).toBe("");
    expect(writeSchedule({ every: "hour", minute: 60 })).toBe("");
    expect(writeSchedule({ every: "month", day: 32, time: "09:00" })).toBe("");
  });

  it("keeps the time when the frequency changes", () => {
    const day: Plan = { every: "day", time: "07:30" };
    expect(changeEvery(day, "weekday")).toEqual({ every: "weekday", time: "07:30" });
    expect(changeEvery(day, "hour")).toEqual({ every: "hour", minute: 30 });
    expect(changeEvery({ every: "hour", minute: 5 }, "month")).toEqual({ every: "month", day: 1, time: "09:05" });
    expect(changeEvery({ every: "day", time: "" }, "hour")).toEqual({ every: "hour", minute: 0 });
  });

  it("names the days and the hours in the language", () => {
    expect(dayName(0, "fr")).toBe("dimanche");
    expect(dayName(1, "en")).toBe("Monday");
    expect(clock("09:05", "fr")).toBe("09:05");
    expect(clock("21:05", "en")).toMatch(/^9:05\sPM$/);
  });
});

describe("a schedule in a sentence", () => {
  const before = prefs.locale;
  afterEach(() => (prefs.locale = before));

  it("is told in French", () => {
    prefs.locale = "fr";
    expect(sayable("0 9 * * *")).toBe("Tous les jours à 09:00");
    expect(sayable("0 9 * * MON-FRI")).toBe("Du lundi au vendredi à 09:00");
    expect(sayable("0 9 * * 1")).toBe("Chaque semaine, lundi, à 09:00");
    expect(sayable("0 9 * * 1,3")).toBe("Chaque semaine, lundi et mercredi, à 09:00");
    expect(sayable("0 * * * *")).toBe("Toutes les heures, à l'heure pile");
    expect(sayable("15 * * * *")).toBe("Toutes les heures, à la minute 15");
    expect(sayable("0 9 15 * *")).toBe("Chaque mois, le 15, à 09:00");
  });
});
