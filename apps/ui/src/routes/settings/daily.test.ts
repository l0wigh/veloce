import { describe, expect, it } from "vitest";
import { dailyCosts, dayText, peak } from "./daily";

const at = (iso: string) => Date.parse(iso) / 1000;
const group = (day: string, cost_usd: number | null, more = {}) => ({
  day, calls: 1, input: 1, output: 1, cache_read: 0, cache_write: 0, cost_usd,
  unpriced_calls: cost_usd === null ? 1 : 0, partial: false, ...more,
});

describe("the cost of each day", () => {
  it("fills the days without a call with zero, both ends included", () => {
    const days = dailyCosts(
      { since: at("2026-12-29T18:00:00Z"), groups: [group("2026-12-31", 2), group("2026-12-29", 0.5)] },
      at("2027-01-01T00:00:01Z"),
    );
    expect(days).toEqual([
      { day: "2026-12-29", usd: 0.5, partial: false },
      { day: "2026-12-30", usd: 0, partial: false },
      { day: "2026-12-31", usd: 2, partial: false },
      { day: "2027-01-01", usd: 0, partial: false },
    ]);
    expect(peak(days)?.day).toBe("2026-12-31");
  });

  it("tells the days whose cost is not whole", () => {
    const days = dailyCosts(
      { since: at("2026-12-01T00:00:00Z"), groups: [group("2026-12-01", 1, { partial: true }), group("2026-12-02", null)] },
      at("2026-12-02T23:59:59Z"),
    );
    expect(days).toEqual([
      { day: "2026-12-01", usd: 1, partial: true },
      { day: "2026-12-02", usd: 0, partial: true },
    ]);
  });

  it("keeps a day of the server that this device has not reached", () => {
    const days = dailyCosts(
      { since: at("2026-12-01T12:00:00Z"), groups: [group("2026-12-03", 1)] },
      at("2026-12-02T12:00:00Z"),
    );
    expect(days.map((d) => d.day)).toEqual(["2026-12-01", "2026-12-02", "2026-12-03"]);
  });

  it("has no peak when nothing was paid", () => {
    expect(peak(dailyCosts({ since: 0, groups: [] }, 86_400 * 2))).toBeNull();
  });
});

it("writes a day whatever the time zone of the device", () => {
  expect(dayText("2026-12-24", "fr")).toBe("24 déc.");
});
