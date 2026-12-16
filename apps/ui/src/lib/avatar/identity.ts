// A bot always gets the same look, from its name alone.
export const SHAPES = ["tuft", "pebble", "ears", "pear", "bean"] as const;
export const COLORS = 6;

export type AvatarState = "idle" | "stream" | "tool" | "permission" | "done" | "error";

export interface Identity {
  shape: (typeof SHAPES)[number];
  /** Index of a `--v-avatar-<n>` token, from 1. */
  color: number;
  eyes: "round" | "pill";
}

export interface AvatarProps {
  identity: Identity;
  state: AvatarState;
  size: number;
}

/** FNV-1a. */
function hash(text: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h = Math.imul(h ^ text.charCodeAt(i), 0x01000193);
  }
  return h >>> 0;
}

export function identity(bot: string): Identity {
  const h = hash(bot);
  return {
    shape: SHAPES[h % SHAPES.length],
    color: ((h >>> 8) % COLORS) + 1,
    eyes: (h >>> 16) & 1 ? "pill" : "round",
  };
}
