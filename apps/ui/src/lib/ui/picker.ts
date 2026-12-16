// The logic of Picker.svelte, apart from the screen.

export interface PickerGroup {
  /** Heading of the group, also searched. */
  label?: string;
  options: { value: string; label: string }[];
}

/** Case and accents do not count. */
const plain = (text: string) =>
  text
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();

/** The options that hold every word of the query, in their name or their group's. */
export function filterGroups(groups: PickerGroup[], query: string): PickerGroup[] {
  const words = plain(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return groups;
  return groups
    .map((group) => ({
      ...group,
      options: group.options.filter((option) => {
        const text = plain(`${group.label ?? ""} ${option.label}`);
        return words.every((word) => text.includes(word));
      }),
    }))
    .filter((group) => group.options.length > 0);
}

/** Where a key leads in a list; `null` if the key does not move in it. */
export function step(key: string, index: number, count: number): number | null {
  const to = { ArrowDown: index + 1, ArrowUp: index - 1, Home: 0, End: count - 1 }[key];
  return to === undefined || count === 0 ? null : Math.max(0, Math.min(count - 1, to));
}
