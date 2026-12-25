<script lang="ts">
  import { Markdown, ScrollX } from "../../../lib/ui";
  import { known } from "../../../lib/ui/highlight";
  import { visible } from "../../permissions/visible";
  import { t } from "./messages";

  /** The text of a file as code, coloured after its extension by the renderer of the thread. */
  let { text, path }: { text: string; path: string } = $props();

  /** Above this, colouring would freeze the page. */
  const PLAIN_FROM = 200_000;
  const source = $derived.by(() => {
    const extension = /\.(\w+)$/.exec(path)?.[1] ?? "";
    // Longer than any fence of the text, which therefore cannot leave the block.
    const longest = (text.match(/`+/g) ?? []).reduce((n, run) => Math.max(n, run.length), 2);
    const fence = "`".repeat(longest + 1);
    return `${fence}${known(extension) ? extension : ""}\n${visible(text)}\n${fence}`;
  });
</script>

{#if text === ""}
  <p>{t("empty_file")}</p>
{:else if text.length > PLAIN_FROM}
  <ScrollX><pre>{visible(text)}</pre></ScrollX>
{:else}
  <Markdown {source} />
{/if}

<style>
  p {
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  pre {
    width: max-content;
    min-width: 100%;
    margin: 0;
    padding: var(--space-3);
    background: var(--recessed);
    font-family: var(--font-mono);
    font-size: var(--text-code);
    line-height: 1.5;
    tab-size: 4;
  }
</style>
