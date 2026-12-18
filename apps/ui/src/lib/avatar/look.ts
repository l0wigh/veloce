// Pixel companions: a 12×12 grid and three colors, as the mockup draws them.
// In a row: `.` empty, `1` body, `2` accent, `3` eyes.
import type { Appearance } from "../proto/Appearance";

export const GRID = 12;
export type Cell = "." | "1" | "2" | "3";
export const BRUSHES: readonly Cell[] = ["1", "2", "3", "."];

/** What a companion is doing: rest, at work, waiting for an approval, in error. */
export type AvatarState = "idle" | "stream" | "tool" | "permission" | "done" | "error";
export type Mood = "rest" | "work" | "wait" | "error";

export function moodOf(state: AvatarState): Mood {
  switch (state) {
    case "stream":
    case "tool":
      return "work";
    case "permission":
      return "wait";
    case "error":
      return "error";
    default:
      return "rest";
  }
}

// The four silhouettes of the mockup (`DEFAULT_GRIDS`); its `2` (eyes) is `3`
// here, and a few cells are the accent.
export const SILHOUETTES: readonly { id: string; rows: readonly string[] }[] = [
  {
    id: "velo",
    rows: [
      "............", ".....22.....", "..11111111..", ".1111111111.",
      ".11.3..3.11.", ".11.3..3.11.", ".1111111111.", ".1111111111.",
      "..11111111..", "...11..11...", "...22..22...", "............",
    ],
  },
  {
    id: "sonde",
    rows: [
      "............", "...2....2...", "...1....1...", "..11111111..",
      ".1111111111.", ".11.3333.11.", ".11.3333.11.", ".1111111111.",
      "..11111111..", "....2222....", "...11..11...", "............",
    ],
  },
  {
    id: "koda",
    rows: [
      "............", "........2...", ".1111111111.", ".1111111111.",
      ".11.3..3.11.", ".11.3..3.11.", ".1111111111.", ".1111111111.",
      ".1111111111.", "...11..11...", "...22..22...", "............",
    ],
  },
  {
    id: "plume",
    rows: [
      "............", "....2222....", "..11111111..", ".1111111111.",
      ".1133..3311.", ".1133..3311.", ".1111111111.", "..11111111..",
      "...111111...", "....2..2....", "............", "............",
    ],
  },
];

export const BODY_COLORS = ["#10B981", "#38BDF8", "#F59E0B", "#F43F5E", "#EC4899", "#64748B"] as const;
export const ACCENT_COLORS = ["#FDE68A", "#7DD3FC", "#FB923C", "#FDA4AF", "#F9A8D4", "#CBD5E1"] as const;
export const EYE_COLORS = ["#FFFFFF", "#0B0D12", "#FDE68A", "#7DD3FC", "#6EE7B7", "#FDA4AF"] as const;

/** FNV-1a. */
function hash(text: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193);
  return h >>> 0;
}

/** What a bot looks like until it is drawn: always the same, from its name. */
export function defaultLook(name: string): Appearance {
  const h = hash(name);
  const color = (h >>> 8) % BODY_COLORS.length;
  return {
    body: BODY_COLORS[color],
    accent: ACCENT_COLORS[color],
    eyes: EYE_COLORS[0],
    grid: [...SILHOUETTES[h % SILHOUETTES.length].rows],
  };
}

/** Same drawing and colors. */
export function sameLook(a: Appearance, b: Appearance): boolean {
  return (
    a.body.toLowerCase() === b.body.toLowerCase() &&
    a.accent.toLowerCase() === b.accent.toLowerCase() &&
    a.eyes.toLowerCase() === b.eyes.toLowerCase() &&
    a.grid.join("|") === b.grid.join("|")
  );
}

export const cellAt = (look: Appearance, x: number, y: number): Cell =>
  (look.grid[y]?.charAt(x) || ".") as Cell;

/** One path per color: crisp squares of one unit. */
export function paths(look: Appearance): Record<"1" | "2" | "3", string> {
  const out = { "1": "", "2": "", "3": "" };
  for (let y = 0; y < GRID; y++) {
    for (let x = 0; x < GRID; x++) {
      const c = cellAt(look, x, y);
      if (c !== ".") out[c] += `M${x} ${y}h1v1h-1z`;
    }
  }
  return out;
}

/** The grid with one cell set. */
export function withCell(grid: readonly string[], x: number, y: number, c: Cell): string[] {
  return Array.from({ length: GRID }, (_, j) => {
    const row = (grid[j] ?? "").padEnd(GRID, ".");
    return j === y ? row.slice(0, x) + c + row.slice(x + 1, GRID) : row.slice(0, GRID);
  });
}
