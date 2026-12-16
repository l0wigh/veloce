import { beforeAll, describe, expect, it } from "vitest";
import { prefs } from "../../lib/stores/prefs.svelte";
import { botCounts, folderName, relativeDate } from "./format";

const now = new Date(2026, 5, 15, 12, 0).getTime();
const ago = (seconds: number) => now / 1000 - seconds;

describe("relativeDate", () => {
  beforeAll(() => {
    prefs.locale = "en";
  });

  it("counts minutes, hours and days, then gives the date", () => {
    expect(relativeDate(ago(5), now)).toBe("now");
    expect(relativeDate(ago(120), now)).toBe("2 minutes ago");
    expect(relativeDate(ago(3 * 3600), now)).toBe("3 hours ago");
    expect(relativeDate(ago(13 * 3600), now)).toBe("yesterday");
    expect(relativeDate(ago(3 * 86400), now)).toBe("3 days ago");
    expect(relativeDate(ago(30 * 86400), now)).toBe("May 16");
  });
});

describe("folders and bots", () => {
  it("names a folder by its last part", () => {
    expect(folderName("/home/a/veloce-work/")).toBe("veloce-work");
    expect(folderName("C:\\Users\\a\\docs")).toBe("docs");
    expect(folderName("/")).toBe("/");
  });

  it("counts the conversations of each bot", () => {
    expect(botCounts([{ bot: "b" }, { bot: "a" }, { bot: "b" }])).toEqual([
      ["a", 1],
      ["b", 2],
    ]);
  });
});
