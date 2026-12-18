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
    margin-bottom: var(--space-1);
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  /* Nothing is cut or scrolled sideways: long lines and runs of spaces wrap. */
  pre {
    margin: 0;
    padding: var(--space-3);
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--panel-bg);
    font-family: var(--font-mono);
    font-size: var(--text-sm);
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
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .del {
    background: var(--danger-soft);
    color: var(--danger);
  }
</style>
