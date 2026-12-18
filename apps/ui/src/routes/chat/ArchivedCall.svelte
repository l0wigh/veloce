<script lang="ts">
  import type { Snippet } from "svelte";
  import { bots } from "../../lib/stores";
  import { copyOf, type ToolBlock, type Turn } from "../../lib/stores/transcript";
  import { Avatar, Spinner } from "../../lib/ui";
  import { asks, lastAction } from "./calls";
  import { lasted } from "./format";
  import Disclosure from "./Disclosure.svelte";
  import { t } from "./messages";
  import { botLabel, status } from "./tools";

  /**
   * A call to another bot, in the thread: folded on one line (who, its last
   * action cut short, how it stands, a chevron), the whole exchange when opened.
   * `call`: the `ask` that started it; a background one adds its ticket and
   * "In background" while the answer is still to come.
   */
  let { turn, call, children }: { turn: Turn; call?: ToolBlock; children: Snippet } = $props();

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
  const state = $derived(
    turn.status === "error" ? "failed" : turn.status === "cancelled" ? "stopped" : "done",
  );
</script>

<Disclosure alert={turn.status === "error"}>
  {#snippet summary()}
    <span class="mini">
      <Avatar bot={copyOf(turn.bot)?.bot ?? turn.bot} look={known ? undefined : turn.look} size={12} />
    </span>
    <strong>{copyOf(turn.bot) ? botLabel(turn.bot) : t("consulted", { bot: turn.bot })}</strong>
    {#if asks(turn)}<span class="dot" aria-hidden="true"></span>{/if}
    <span class="last">{lastAction(turn)}</span>
  {/snippet}
  {#snippet aside()}
    {#if ticket !== undefined}<span class="ticket mono">#{ticket}</span>{/if}
    {#if away}
      <Spinner size={12} />
      <span>{t("status_background")}</span>
    {:else if running}
      <Spinner size={12} />
      <span>{t("status_running")}</span>
    {:else}
      <span class="state {state}">{t(`status_${state}`)}{took ? ` · ${took}` : ""}</span>
    {/if}
  {/snippet}
  {@render children()}
</Disclosure>

<style>
  .mini {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: var(--mini-chip);
    height: var(--mini-chip);
    border: 1px solid var(--line-strong);
    border-radius: 5px;
    background: var(--card);
  }
  strong {
    flex-shrink: 0;
    color: var(--text-1);
    font-weight: 600;
  }
  .dot {
    flex-shrink: 0;
    width: var(--pill-dot);
    height: var(--pill-dot);
    border-radius: var(--radius-pill);
    background: var(--accent-warn);
  }
  .last {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ticket {
    color: var(--text-2);
  }
  .state.done {
    color: var(--accent-text);
  }
  .state.failed {
    color: var(--danger);
  }
</style>
