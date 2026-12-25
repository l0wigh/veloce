import { untrack } from "svelte";

/** How long what was asked for stays lit. */
const LIT = 2000;

/**
 * Brings the row a reference of the thread points to into view, and lights it for
 * a moment. Only the panel scrolls: `scrollIntoView` would move the page too.
 */
export function revealer(target: () => unknown, row: () => string | undefined) {
  let lit = $state<string>();
  $effect(() => {
    // Asked for again: the store gives a new object, even for the same target.
    if (!target()) return;
    const key = untrack(row);
    if (key === undefined) return;
    lit = key;
    const element = document.getElementById(rowId(key));
    const box = element?.closest("[data-scroll]");
    if (element && box) box.scrollTop += element.getBoundingClientRect().top - box.getBoundingClientRect().top - 12;
    const timer = setTimeout(() => (lit = undefined), LIT);
    return () => clearTimeout(timer);
  });
  return { is: (key: string) => lit === key };
}

/** One panel at a time is on screen: the ids are unique. */
export const rowId = (key: string) => `side-${key}`;
