// The figures at the end of a turn.
import type { Usage } from "../../lib/proto/Usage";
import { prefs } from "../../lib/stores/prefs.svelte";

export function count(n: number): string {
  return new Intl.NumberFormat(prefs.locale).format(n);
}

/** US dollars; small amounts keep enough digits not to read as zero. */
export function cost(usd: number): string {
  const format = (value: number, digits: number) =>
    new Intl.NumberFormat(prefs.locale, {
      style: "currency",
      currency: "USD",
      currencyDisplay: "narrowSymbol",
      minimumFractionDigits: 2,
      maximumFractionDigits: digits,
    }).format(value);
  return usd > 0 && usd < 0.0001 ? `< ${format(0.0001, 4)}` : format(usd, usd < 0.1 ? 4 : 2);
}

/** A duration to the nearest second: `12 s`, `1 min 5 s`. */
export function lasted(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  const [min, sec] = [Math.floor(total / 60), total % 60];
  return min ? (sec ? `${min} min ${sec} s` : `${min} min`) : `${sec} s`;
}

/** `input_tokens` already counts the cached ones. */
export const tokens = (usage: Usage) => ({
  total: count(usage.input_tokens + usage.output_tokens),
  input: count(usage.input_tokens),
  output: count(usage.output_tokens),
});

/** The reply was cut off by the model's length limit. */
export const truncated = (stopReason?: string) =>
  ["max_tokens", "length", "MAX_TOKENS", "max_output_tokens"].includes(stopReason ?? "");

/** In the decimal units of file managers. */
export function fileSize(bytes: number): string {
  const step = bytes < 1000 ? 0 : bytes < 999_500 ? 1 : 2;
  return new Intl.NumberFormat(prefs.locale, {
    style: "unit",
    unit: ["byte", "kilobyte", "megabyte"][step],
    unitDisplay: "short",
    maximumFractionDigits: step === 2 ? 1 : 0,
  }).format(bytes / 1000 ** step);
}

