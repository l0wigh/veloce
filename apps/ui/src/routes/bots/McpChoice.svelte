<script lang="ts">
  import type { McpStateName } from "../../lib/rpc/mcp";
  import { router } from "../../lib/router/router.svelte";
  import { client, session } from "../../lib/stores";
  import { Checkbox, Chip, errorText, Loading } from "../../lib/ui";
  import { stateTone } from "../settings/mcp";
  import { t as states } from "../settings/mcp-messages";
  import { t } from "./messages";
  import { mcpChoices, toggleServer, withState } from "./mcp";

  /** The servers the bot may use; `disabled` for a bot that is only read. */
  let { chosen = $bindable(), disabled = false }: { chosen: string[]; disabled?: boolean } = $props();

  let servers = $state.raw<{ name: string; state: McpStateName }[] | null>(null);
  let failure = $state("");

  async function load() {
    failure = "";
    try {
      servers = (await client.call("mcp.list")).servers.map((s) => ({ name: s.name, state: s.state }));
    } catch (e) {
      failure = errorText(e);
    }
  }

  $effect(() => {
    if (!session.can("mcp.list")) {
      servers = [];
      return;
    }
    void load();
    const stop = client.onNotification((n) => {
      if (n.method !== "mcp.state" || !servers) return;
      const known = servers.some((s) => s.name === n.params.name);
      // Added or removed from another window: read the list again.
      if (!known && n.params.state !== "deleted") void load();
      else servers = withState(servers, n.params);
    });
    const ready = client.onReady(() => void load());
    return () => {
      stop();
      ready();
    };
  });

  const choices = $derived(mcpChoices(servers ?? [], chosen));
</script>

<fieldset class="mcp" {disabled} data-mcp-choice>
  <legend>{t("mcp")}</legend>
  <p class="muted hint">{t("mcp_hint")}</p>
  {#if failure}
    <p class="muted">{t("mcp_failed", { error: failure })}</p>
  {:else if !servers}
    <Loading />
  {:else if choices.length === 0}
    <p class="muted">{t("mcp_none")}</p>
  {:else}
    <ul>
      {#each choices as choice (choice.name)}
        <li data-server={choice.name}>
          <Checkbox
            label={choice.name}
            bind:checked={() => chosen.includes(choice.name), (on) => (chosen = toggleServer(chosen, choice.name, on))}
          />
          {#if choice.state}
            <Chip tone={stateTone(choice.state)}>{states(`state_${choice.state === "deleted" ? "idle" : choice.state}`)}</Chip>
          {:else}
            <Chip tone="danger">{t("mcp_unknown")}</Chip>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  {#if session.can("mcp.list")}
    <a class="manage" href="/settings/mcp" onclick={router.follow}>{t("mcp_manage")}</a>
  {/if}
</fieldset>

<style>
  fieldset {
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    margin-bottom: var(--space-2);
    padding: 0;
    font-size: var(--text-md);
    font-weight: 600;
  }
  .hint {
    margin: 0 0 var(--space-2);
  }
  ul {
    display: flex;
    flex-direction: column;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    min-width: 0;
    border-bottom: var(--hairline) solid var(--border);
  }
  .manage {
    display: inline-flex;
    align-items: center;
    min-height: var(--touch-target);
    color: var(--accent-text);
    font-weight: 500;
    text-decoration: none;
  }
  @media (hover: hover) {
    .manage:hover {
      text-decoration: underline;
    }
  }
</style>
