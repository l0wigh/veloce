// Avatar packs: a pack is a component taking `AvatarProps`.
import type { Component } from "svelte";
import type { AvatarProps } from "./identity";
import Mochi from "./Mochi.svelte";

export const packs: Record<string, { label: string; component: Component<AvatarProps> }> = {
  mochi: { label: "Mochi", component: Mochi },
};
