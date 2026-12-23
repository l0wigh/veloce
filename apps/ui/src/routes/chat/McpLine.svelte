<script lang="ts">
  import { router } from "../../lib/router/router.svelte";
  import { PixelIcon } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import { t } from "./messages";
  import type { McpNotice } from "./mcpNotice";

  /** A server that could not be used for this turn; Settings is where it is mended. */
  let { notice }: { notice: McpNotice } = $props();
  const server = $derived(visible(notice.server, true));
</script>

<p class="line" role="status" data-mcp-notice={notice.kind}>
  <span class="plug"><PixelIcon name="tool-external" /></span>
  <span class="text">
    {#if notice.kind === "login"}
      {t("mcp_login", { server })}
    {:else if notice.kind === "reconnect"}
      {t("mcp_reconnect", { server })}
    {:else}
      {t("mcp_unavailable", { server, reason: visible(notice.reason) })}
    {/if}
    <a href="/settings/mcp" onclick={router.follow}>{t("mcp_open_settings")}</a>
  </span>
</p>

<style>
  .line {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  .plug {
    display: flex;
    flex-shrink: 0;
    padding-top: 1px;
    color: var(--tool-external);
  }
  .text {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  a {
    margin-inline-start: var(--space-1);
    color: var(--accent-text);
    font-weight: 600;
    text-decoration: none;
    white-space: nowrap;
  }
  @media (hover: hover) {
    a:hover {
      text-decoration: underline;
    }
  }
</style>
