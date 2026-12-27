<script lang="ts">
  import type { Snippet } from "svelte";
  import { bots } from "../../lib/stores";
  import { copyOf, type ToolBlock, type Turn } from "../../lib/stores/transcript";
  import { Avatar, Button, Icon } from "../../lib/ui";
  import { asks, lastAction } from "./calls";
  import { lasted } from "./format";
  import Cartouche from "./Cartouche.svelte";
  import { t } from "./messages";
  import { sideLink } from "./sideLink";
  import { botLabel, status } from "./tools";

  /**
   * A call to another bot, in the thread: folded on one line (who, its last
   * action cut short, how it stands, a chevron), the whole exchange when opened.
   * `call`: the `ask` that started it; a background one adds its ticket and
   * "In background" while the answer is still to come.
   */
  let { turn, call, children }: { turn: Turn; call?: ToolBlock; children: Snippet } = $props();

  const side = sideLink();
  const ticket = $derived(call?.background?.ticket);
  const away = $derived(call?.background !== undefined && status(call, false) === "background");

  const running = $derived(turn.status === "running");
  /** A bot deleted since is drawn as it was when it was consulted. */
  const known = $derived(bots.names.includes(copyOf(turn.bot)?.bot ?? turn.bot));
  /** How long it took, once over and when known. */
  const took = $derived(
    !running && turn.startedAt !== undefined && turn.endedAt !== undefined
      ? lasted(turn.endedAt - turn.startedAt)
      : "",
  );
  const state = $derived(running || away ? "running" : turn.status === "error" ? "error" : "done");
</script>

<Cartouche
  family="collab"
  label={copyOf(turn.bot) ? botLabel(turn.bot) : t("consulted", { bot: botLabel(turn.bot, turn.thread) })}
  summary={lastAction(turn)}
  {state}
>
  {#snippet lcd()}
    <Avatar bot={copyOf(turn.bot)?.bot ?? turn.bot} look={known ? undefined : turn.look} size={12} />
  {/snippet}
  {#snippet aside()}
    {#if asks(turn)}<span class="dot" aria-hidden="true"></span>{/if}
    {#if ticket !== undefined}<span class="ticket mono">#{ticket}</span>{/if}
    {#if away}
      <span>{t("status_background")}</span>
    {:else if running}
      <span>{t("status_running")}</span>
    {:else if turn.status === "cancelled"}
      <span>{t("status_stopped")}{took ? ` · ${took}` : ""}</span>
    {:else if took}
      <span>{took}</span>
    {/if}
  {/snippet}
  {#if side}
    <div><Button small onclick={() => side("calls", call?.callId)}><Icon name="panel" />{t("side_open")}</Button></div>
  {/if}
  {@render children()}
</Cartouche>

<style>
  .dot {
    flex-shrink: 0;
    width: var(--pill-dot);
    height: var(--pill-dot);
    border-radius: var(--radius-pill);
    background: var(--accent-warn);
  }
  .ticket {
    color: var(--text-2);
  }
</style>
