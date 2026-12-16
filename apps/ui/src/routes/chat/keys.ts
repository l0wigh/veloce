/**
 * Enter sends, Shift+Enter starts a line. On a touch keyboard, which has no
 * Shift+Enter, Enter starts a line and the button sends.
 */
export function sends(
  e: Pick<KeyboardEvent, "key" | "shiftKey" | "ctrlKey" | "metaKey" | "isComposing" | "keyCode">,
  touch: boolean,
): boolean {
  // 229: a key still being composed (accents, Asian input).
  if (e.key !== "Enter" || e.isComposing || e.keyCode === 229 || e.shiftKey) return false;
  return e.ctrlKey || e.metaKey || !touch;
}
