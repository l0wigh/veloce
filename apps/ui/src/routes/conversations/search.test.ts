import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { byDate, dateGroup, fold, matches } from "./search";

/** Local time, in Unix seconds. */
const at = (...parts: [number, number, number, number?, number?, number?]) =>
  new Date(...(parts as [number, number, number])).getTime() / 1000;

describe("fold", () => {
  it("drops case and accents, composed or not", () => {
    expect(fold("RÉSUMÉ Été")).toBe("resume ete");
    expect(fold("e\u0301")).toBe("e");
    expect(fold("Cœur")).toBe("coeur");
  });
});

describe("matches", () => {
  const texts = ["Réunion d'été", "atlas", "/srv/Projets/site", "On en était là"];

  it("looks in every text, whatever the case and the accents", () => {
    for (const query of ["reunion", "ÉTÉ", "Atlas", "projets", "etait"]) {
      expect(matches(query, texts), query).toBe(true);
    }
    expect(matches("hiver", texts)).toBe(false);
  });

  it("wants every word, in any order and in any text", () => {
    expect(matches("site  réunion", texts)).toBe(true);
    expect(matches("site hiver", texts)).toBe(false);
  });

  it("keeps everything without a search, and reads its characters as they are", () => {
    expect(matches("   ", texts)).toBe(true);
    expect(matches(".*", texts)).toBe(false);
    expect(matches("null", [null, undefined, "a"])).toBe(false);
  });

  it("does not join the end of a text to the start of the next", () => {
    expect(matches("ab", ["a", "b"])).toBe(false);
  });
});

describe("dateGroup", () => {
  const now = new Date(2026, 5, 15, 12, 0).getTime();

  it("changes at midnight, local time", () => {
    expect(dateGroup(at(2026, 5, 15), now)).toBe("today");
    expect(dateGroup(at(2026, 5, 15) - 1, now)).toBe("yesterday");
    expect(dateGroup(at(2026, 5, 14), now)).toBe("yesterday");
    expect(dateGroup(at(2026, 5, 14) - 1, now)).toBe("week");
    expect(dateGroup(at(2026, 5, 9), now)).toBe("week");
    expect(dateGroup(at(2026, 5, 9) - 1, now)).toBe("older");
  });

  it("goes by the day, not by the hours gone by", () => {
    const late = at(2026, 5, 14, 23, 59, 59);
    expect(dateGroup(late, new Date(2026, 5, 14, 23, 59, 59).getTime())).toBe("today");
    expect(dateGroup(late, new Date(2026, 5, 15, 0, 0, 0).getTime())).toBe("yesterday");
  });

  it("crosses months and years", () => {
    const newYear = new Date(2026, 0, 1, 0, 5).getTime();
    expect(dateGroup(at(2025, 11, 31, 23, 50), newYear)).toBe("yesterday");
    expect(dateGroup(at(2025, 11, 26), newYear)).toBe("week");
    expect(dateGroup(at(2025, 11, 26) - 1, newYear)).toBe("older");
  });

  it("takes a time ahead of this clock as today, and none as old", () => {
    expect(dateGroup(now / 1000 + 90_000, now)).toBe("today");
    expect(dateGroup(undefined, now)).toBe("older");
  });

  describe("when the clocks change", () => {
    beforeEach(() => void vi.stubEnv("TZ", "Europe/Paris"));
    afterEach(() => void vi.unstubAllEnvs());

    it("keeps to midnight on days of 23 and 25 hours", () => {
      // The zone is really applied: March 29 has 23 hours, October 25 has 25.
      expect(at(2026, 2, 30) - at(2026, 2, 29)).toBe(23 * 3600);
      expect(at(2026, 9, 26) - at(2026, 9, 25)).toBe(25 * 3600);
      for (const [month, day] of [[2, 29], [9, 25]] as const) {
        const next = new Date(2026, month, day + 1, 0, 30).getTime();
        expect(dateGroup(at(2026, month, day), next)).toBe("yesterday");
        expect(dateGroup(at(2026, month, day) - 1, next)).toBe("week");
        expect(dateGroup(at(2026, month, day - 5), next)).toBe("week");
        expect(dateGroup(at(2026, month, day - 5) - 1, next)).toBe("older");
      }
    });
  });
});

describe("byDate", () => {
  it("gives the groups that hold something, and keeps the order inside", () => {
    const now = new Date(2026, 5, 15, 12, 0).getTime();
    const list = [
      { id: 1, updated_at: at(2026, 5, 15, 11) },
      { id: 2, updated_at: at(2026, 5, 15, 9) },
      { id: 3, updated_at: at(2026, 5, 12) },
      { id: 4, updated_at: at(2026, 0, 1) },
      { id: 5 },
    ];
    expect(byDate(list, now).map(({ group, items }) => [group, items.map((c) => c.id)])).toEqual([
      ["today", [1, 2]],
      ["week", [3]],
      ["older", [4, 5]],
    ]);
    expect(byDate([], now)).toEqual([]);
  });
});
