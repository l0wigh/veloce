<script lang="ts">
  import { prefs } from "../stores/prefs.svelte";
  import { identity, type AvatarState } from "./identity";
  import { packs } from "./registry";

  let {
    bot,
    state = "idle",
    size = 24,
    pack,
  }: { bot: string; state?: AvatarState; size?: number; pack?: string } = $props();

  const Pack = $derived((packs[pack ?? prefs.avatarPack] ?? packs.mochi).component);
</script>

<!-- Decorative: the bot's name is always written next to it. -->
<span aria-hidden="true"><Pack identity={identity(bot)} {state} {size} /></span>

<style>
  span {
    display: inline-flex;
    flex-shrink: 0;
  }
</style>
