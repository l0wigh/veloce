// How a line of the thread opens the side view, without knowing which conversation it is in.
import { getContext, setContext } from "svelte";
import type { SideTab } from "../../lib/stores/sidePanel.svelte";

export type OpenSide = (tab: SideTab, target?: string) => void;

const KEY = Symbol("side");

export const provideSide = (open: OpenSide) => void setContext(KEY, open);

/** `undefined` out of the chat screen: nothing to open. */
export const sideLink = () => getContext<OpenSide | undefined>(KEY);
