<script lang="ts">
  import type { McpTestResult } from "../../lib/rpc/mcp";
  import { Chip, Notice, Spinner } from "../../lib/ui";
  import { isOne } from "../../lib/i18n";
  import { t } from "./mcp-messages";

  // What a test found: the tools, what they cost the model, the names that collide.
  let { result, busy }: { result: McpTestResult | null; busy: boolean } = $props();

  const tools = $derived(result?.tools ?? []);
  const summary = $derived(
    isOne(tools.length)
      ? t("tools_one", { tokens: result?.tokens ?? 0 })
      : t("tools_many", { tools: tools.length, tokens: result?.tokens ?? 0 }),
  );
</script>

<div class="test" aria-live="polite">
  {#if busy}
    <p class="row"><Spinner /> <span>{t("testing")}</span></p>
  {:else if result && !result.ok}
    <Notice tone="danger" role="alert">{t("test_failed", { error: result.error ?? "?" })}</Notice>
  {:else if result}
    <Notice tone="ok" role="status">
      {result.server
        ? t("test_ok", { server: `${result.server.name} ${result.server.version}` })
        : t("test_ok_plain")}
    </Notice>
    {#if tools.length}
      <p class="muted">{t("test_tools", { summary })}</p>
      <ul>
        {#each tools as tool (tool.name)}
          <li>
            <span class="head">
              <strong class="mono">{tool.name}</strong>
              {#if tool.read_only}<Chip tone="ok">{t("test_read_only")}</Chip>{/if}
            </span>
            {#if tool.description}<span class="muted description">{tool.description}</span>{/if}
          </li>
        {/each}
      </ul>
    {:else}
      <p class="muted">{t("test_none")}</p>
    {/if}
    {#if result.collisions?.length}
      <Notice tone="danger" role="alert">
        {t("test_collisions")}
        {result.collisions.join(" ; ")}
      </Notice>
    {/if}
  {/if}
</div>

<style>
  .test {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
  .mono,
  .description {
    overflow-wrap: anywhere;
  }
  .description {
    font-size: var(--text-xs);
  }
</style>
