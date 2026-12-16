// Each screen and component keeps its own messages:
//   export const t = messages({ hello: "Hello {name}" }, { hello: "Bonjour {name}" });
import { prefs } from "../stores/prefs.svelte";

type Params = Record<string, string | number>;

/** French must have exactly the keys of English. */
export function messages<K extends string>(en: Record<K, string>, fr: Record<NoInfer<K>, string>) {
  const tables = { en, fr };
  const t = (key: K, params?: Params): string => {
    const text = tables[prefs.locale][key];
    return params ? text.replace(/\{(\w+)\}/g, (all, name) => String(params[name] ?? all)) : text;
  };
  return t;
}

/** `true` for the singular form, according to the language. */
export function isOne(count: number): boolean {
  return new Intl.PluralRules(prefs.locale).select(count) === "one";
}

/** Date or time in the language of the interface; `seconds` is a Unix time. */
export function formatTime(seconds: number, now = Date.now()): string {
  const date = new Date(seconds * 1000);
  const today = date.toDateString() === new Date(now).toDateString();
  return new Intl.DateTimeFormat(
    prefs.locale,
    today ? { timeStyle: "short" } : { day: "numeric", month: "short" },
  ).format(date);
}
