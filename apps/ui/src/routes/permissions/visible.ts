// What the user approves must be what runs: characters that hide or reorder
// text are written out as their code.
const HIDDEN =
  /[\u0000-\u0008\u000B-\u001F\u007F-\u009F\u00AD\u034F\u061C\u115F\u1160\u180E\u200B-\u200F\u2028-\u202E\u2060-\u206F\u3164\uFEFF\uFFA0\u{E0000}-\u{E007F}]/gu;

// In a command, a path or an address, a space that is not one joins words that
// look apart: `echo a<U+00A0># ; rm b` runs `rm b`, after what reads as a comment.
const LOOKALIKE = /[\u00A0\u1680\u2000-\u200A\u202F\u205F\u2800\u3000\uFE00-\uFE0F]/g;

const code = (c: string) => `⟨U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}⟩`;

/** `exact`: also write out what only looks like a space; prose may hold some. */
export function visible(text: string, exact = false): string {
  const shown = text.replace(/\r\n/g, "\n").replace(HIDDEN, code);
  return exact ? shown.replace(LOOKALIKE, code) : shown;
}
