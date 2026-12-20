// The images of a conversation, for the viewer: the ones a bot showed and the ones
// the human sent, in the order of the thread.
import { getContext, setContext } from "svelte";
import type { Block, Item } from "../../lib/stores/transcript";
import type { ViewerImage } from "../../lib/ui";
import { shownImage } from "./shown";

function ofBlocks(blocks: Block[], out: ViewerImage[]) {
  for (const block of blocks) {
    if (block.kind === "tool") {
      const shown = shownImage(block);
      if (shown) out.push({ id: shown.id, name: shown.name, caption: shown.caption });
      if (block.delegated) ofBlocks(block.delegated.blocks, out);
    } else if (block.kind === "delegated") {
      ofBlocks(block.turn.blocks, out);
    }
  }
}

/** Each image once, at the place of its first appearance. */
export function galleryOf(items: Item[]): ViewerImage[] {
  const all: ViewerImage[] = [];
  for (const item of items) {
    if (item.kind === "user") {
      for (const file of item.files ?? []) {
        if (file.image && file.id && !file.missing) all.push({ id: file.id, name: file.name });
      }
    } else if (item.kind === "turn") {
      ofBlocks(item.blocks, all);
    }
  }
  const seen = new Set<string>();
  return all.filter((i) => !seen.has(i.id) && seen.add(i.id));
}

/** What the thread offers to the thumbnails: to open the viewer on one of its images. */
export interface Gallery {
  open(id: string, opener: HTMLElement): void;
}
const KEY = Symbol("gallery");
export const provideGallery = (gallery: Gallery) => setContext(KEY, gallery);
/** Absent where a turn is shown outside the thread (the popup of the calls). */
export const useGallery = () => getContext<Gallery | undefined>(KEY);

/** Back on the thumbnail of the image that was on screen, else on the one that opened. */
export function giveFocusBack(id: string, opener?: HTMLElement) {
  const same = opener?.dataset.image === id ? opener : undefined;
  const found = same ?? document.querySelector<HTMLElement>(`[data-image="${CSS.escape(id)}"]`);
  (found ?? opener)?.focus();
}
