export type Params = Record<string, string>;

/** `/c/:id` against `/c/4`; `null` if it does not match. */
export function match(pattern: string, path: string): Params | null {
  const expected = pattern.split("/").filter(Boolean);
  const given = path.split("/").filter(Boolean);
  if (expected.length !== given.length) return null;
  const params: Params = {};
  for (let i = 0; i < expected.length; i++) {
    if (expected[i].startsWith(":")) {
      try {
        params[expected[i].slice(1)] = decodeURIComponent(given[i]);
      } catch {
        return null;
      }
    } else if (expected[i] !== given[i]) return null;
  }
  return params;
}
