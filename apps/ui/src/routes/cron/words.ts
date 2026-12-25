// A schedule told in a sentence.
import { prefs } from "../../lib/stores/prefs.svelte";
import { t } from "./messages";
import { clock, dayName, readSchedule } from "./schedule";

/** `Every day at 09:00`; `null` for an expression that has no plain words. */
export function sayable(schedule: string): string | null {
  const plan = readSchedule(schedule);
  if (!plan) return null;
  if (plan.every === "hour") {
    return plan.minute === 0 ? t("say_hour_sharp") : t("say_hour", { minute: plan.minute });
  }
  const time = clock(plan.time, prefs.locale);
  switch (plan.every) {
    case "day":
      return t("say_day", { time });
    case "weekday":
      return t("say_weekday", { time });
    case "week": {
      const names = plan.days.map((day) => dayName(day, prefs.locale));
      const days = new Intl.ListFormat(prefs.locale).format(names);
      return t("say_week", { days, time });
    }
    case "month":
      return t("say_month", { day: plan.day, time });
  }
}
