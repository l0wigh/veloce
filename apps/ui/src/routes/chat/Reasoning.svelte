<script lang="ts">
  import type { Appearance as Look } from "../../lib/proto/Appearance";
  import { bots } from "../../lib/stores";
  import { copyOf } from "../../lib/stores/transcript";
  import { Avatar, Markdown } from "../../lib/ui";
  import Cartouche from "./Cartouche.svelte";
  import { t } from "./messages";

  /**
   * The reasoning of a reply, as a cartridge: the bot's avatar on the mini-screen,
   * "Thinking" and its first line, the whole text in the drawer. Neither time nor level.
   */
  let { text, bot, look, live = false }: { text: string; bot: string; look?: Look; live?: boolean } =
    $props();

  const who = $derived(copyOf(bot)?.bot ?? bot);
  /** A bot deleted since is drawn as it was. */
  const known = $derived(bots.names.includes(who));
  const label = $derived(live ? t("thinking_live") : t("thinking"));
  const first = $derived(
    text
      .split("\n")
      .map((l) => l.replace(/^[#>*\-\s]+/, "").trim())
      .find(Boolean) ?? "",
  );
</script>

<Cartouche family="other" {label} summary={first} state={live ? "running" : "done"}>
  {#snippet lcd()}
    <Avatar bot={who} look={known ? undefined : look} size={12} />
  {/snippet}
  <div class="thought">
    <Markdown source={text} />
  </div>
</Cartouche>

<style>
  .thought {
    min-width: 0;
    padding: var(--space-2) 10px 0;
    color: var(--text-2);
    font-size: var(--text-xs);
  }
</style>
