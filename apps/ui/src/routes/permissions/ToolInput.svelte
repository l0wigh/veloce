<script lang="ts">
  import type { JsonValue } from "../../lib/proto/serde_json/JsonValue";
  import { parts } from "./input";
  import { t } from "./messages";
  import { visible } from "./visible";

  let { name, args }: { name: string; args: JsonValue } = $props();

  const shown = $derived(parts(name, args));
  const labels = ["path", "command", "content", "change", "url", "bot", "question"] as const;
  const label = (key: string) => {
    const known = labels.find((l) => l === key);
    return known ? t(`arg_${known}`) : visible(key, true);
  };
</script>

{#each shown as part, i (i)}
  <div class="part">
    {#if part.label}<div class="label">{label(part.label)}</div>{/if}
    {#if part.kind === "text"}
      <pre class:exact={part.exact}>{visible(part.text, part.exact)}</pre>
    {:else}
      <pre class="diff">{#each part.lines as line, n (n)}<span
            class="line"
            class:add={line.sign === "+"}
            class:del={line.sign === "-"}>{line.sign} {visible(line.text)}</span>{:else}<span
            class="line muted">{t("empty_content")}</span>{/each}</pre>
    {/if}
  </div>
{/each}

<style>
  .label {
    margin-bottom: var(--v-space-1);
    color: var(--v-muted);
    font-size: var(--v-text-xs);
    font-weight: 600;
  }
  /* Nothing is cut or scrolled sideways: long lines and runs of spaces wrap. */
  pre {
    margin: 0;
    padding: var(--v-space-3);
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-sm);
    background: var(--v-bg);
    font-family: var(--v-font-mono);
    font-size: var(--v-text-sm);
    white-space: break-spaces;
    overflow-wrap: anywhere;
    unicode-bidi: plaintext;
  }
  .exact {
    direction: ltr;
    unicode-bidi: bidi-override;
  }
  .line {
    display: block;
  }
  .add {
    background: var(--v-ok-soft);
    color: var(--v-ok);
  }
  .del {
    background: var(--v-danger-soft);
    color: var(--v-danger);
  }
</style>
